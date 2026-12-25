package io.universalupdater.scheduling

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequest
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import io.universalupdater.UniversalUpdater
import io.universalupdater.config.CheckScheduleConfig
import io.universalupdater.config.DuplicateWorkPolicy
import io.universalupdater.config.UpdateNetworkType
import io.universalupdater.model.UpdaterException
import java.util.concurrent.TimeUnit

/**
 * Translates [CheckScheduleConfig] into persistent Android WorkManager requests.
 * Android owns exact execution timing; this scheduler enforces the 15-minute minimum
 * and prevents duplicate periodic background jobs.
 */
object UpdateScheduler {
    const val PERIODIC_CHECK_WORK_NAME: String = "io.universalupdater.periodic_update_check"

    /** Builds a [PeriodicWorkRequest] from [config] (exposed for JVM unit tests). */
    fun buildPeriodicRequest(config: CheckScheduleConfig): PeriodicWorkRequest {
        val networkType = when (config.networkType) {
            UpdateNetworkType.CONNECTED -> NetworkType.CONNECTED
            UpdateNetworkType.UNMETERED -> NetworkType.UNMETERED
            UpdateNetworkType.NOT_ROAMING -> NetworkType.NOT_ROAMING
        }
        val constraints = Constraints.Builder()
            .setRequiredNetworkType(networkType)
            .setRequiresBatteryNotLow(config.requiresBatteryNotLow)
            .setRequiresStorageNotLow(config.requiresStorageNotLow)
            .setRequiresCharging(config.requiresCharging)
            .build()

        return PeriodicWorkRequestBuilder<UpdateCheckWorker>(
            config.effectiveIntervalMinutes,
            TimeUnit.MINUTES,
        )
            .setConstraints(constraints)
            .setBackoffCriteria(
                BackoffPolicy.EXPONENTIAL,
                config.initialBackoffSeconds.coerceAtLeast(10L),
                TimeUnit.SECONDS,
            )
            .addTag(PERIODIC_CHECK_WORK_NAME)
            .build()
    }

    /** Maps [DuplicateWorkPolicy] to WorkManager's [ExistingPeriodicWorkPolicy]. */
    fun toWorkPolicy(policy: DuplicateWorkPolicy): ExistingPeriodicWorkPolicy =
        when (policy) {
            DuplicateWorkPolicy.KEEP -> ExistingPeriodicWorkPolicy.KEEP
            DuplicateWorkPolicy.UPDATE -> ExistingPeriodicWorkPolicy.UPDATE
        }

    /** Schedules persistent periodic update checks via WorkManager. */
    fun schedule(context: Context, config: CheckScheduleConfig) {
        val request = buildPeriodicRequest(config)
        WorkManager.getInstance(context.applicationContext).enqueueUniquePeriodicWork(
            PERIODIC_CHECK_WORK_NAME,
            toWorkPolicy(config.duplicatePolicy),
            request,
        )
    }

    /** Cancels any scheduled periodic background update checks. */
    fun cancel(context: Context) {
        WorkManager.getInstance(context.applicationContext)
            .cancelUniqueWork(PERIODIC_CHECK_WORK_NAME)
    }
}

/**
 * WorkManager worker invoking [UniversalUpdater.checkForUpdates] on a background thread.
 *
 * Returns [Result.retry] only for transient errors flagged retryable by the Rust core.
 * Never attempts silent APK installation.
 */
class UpdateCheckWorker(
    appContext: Context,
    params: WorkerParameters,
) : CoroutineWorker(appContext, params) {
    override suspend fun doWork(): Result {
        val updater = UniversalUpdater.getInitializedOrNull() ?: return Result.success()
        return try {
            updater.recoverSessions()
            updater.checkForUpdates()
            Result.success()
        } catch (err: UpdaterException) {
            if (err.retryable) Result.retry() else Result.failure()
        } catch (_: Throwable) {
            Result.retry()
        }
    }
}
