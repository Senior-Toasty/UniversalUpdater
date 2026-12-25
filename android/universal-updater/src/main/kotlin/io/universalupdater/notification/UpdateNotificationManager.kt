package io.universalupdater.notification

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import io.universalupdater.config.NotificationConfig
import io.universalupdater.model.DownloadProgress
import io.universalupdater.model.UpdaterEvent

/**
 * Optional, permission-aware Android notification handler driven by [UpdaterEvent].
 *
 * Always degrades cleanly to a no-op when disabled or when `POST_NOTIFICATIONS`
 * has not been granted on Android 13+ (API 33+).
 * Never includes credentials, tokens, or local directory paths in notification text.
 */
class UpdateNotificationManager(
    private val context: Context,
    private val config: NotificationConfig,
) {
    @Volatile
    private var lastProgressNotifyAtMs: Long = 0L

    /** Creates notification channels idempotently on Android 8.0+. */
    fun ensureChannels() {
        if (!config.enabled || Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
            ?: return

        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL_UPDATES,
                "App updates",
                NotificationManager.IMPORTANCE_DEFAULT,
            ).apply {
                description = "Notifies when a new verified update is available or ready to install."
            },
        )
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL_PROGRESS,
                "Update downloads",
                NotificationManager.IMPORTANCE_LOW,
            ).apply {
                description = "Shows background update download progress."
                setSound(null, null)
            },
        )
    }

    /** Returns `true` when notifications are both enabled in config and allowed by the OS. */
    fun canPostNotifications(): Boolean =
        canPost(config.enabled, Build.VERSION.SDK_INT, hasPostPermission())

    private fun hasPostPermission(): Boolean =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.POST_NOTIFICATIONS,
            ) == PackageManager.PERMISSION_GRANTED
        } else {
            true
        }

    /** Handles a single mapped [UpdaterEvent] without blocking orchestration. */
    fun onEvent(event: UpdaterEvent) {
        if (!canPostNotifications()) return
        ensureChannels()

        when (event) {
            is UpdaterEvent.UpdateAvailable -> {
                if (config.showAvailable) {
                    notifyStatus(
                        id = NOTIF_ID_AVAILABLE,
                        channelId = CHANNEL_UPDATES,
                        title = "Update available",
                        text = if (event.mandatory) {
                            "Required version ${event.version} is available."
                        } else {
                            "Version ${event.version} is available."
                        },
                        priority = NotificationCompat.PRIORITY_DEFAULT,
                        autoCancel = true,
                    )
                }
            }

            is UpdaterEvent.DownloadProgressUpdated -> {
                if (config.showProgress) {
                    notifyProgress(event.progress)
                }
            }

            is UpdaterEvent.DownloadCompleted -> {
                if (config.showCompleted) {
                    NotificationManagerCompat.from(context).cancel(NOTIF_ID_PROGRESS)
                    notifyStatus(
                        id = NOTIF_ID_STATUS,
                        channelId = CHANNEL_PROGRESS,
                        title = "Download completed",
                        text = "Verifying update integrity.",
                        priority = NotificationCompat.PRIORITY_LOW,
                        autoCancel = true,
                    )
                }
            }

            is UpdaterEvent.UpdateReady -> {
                if (config.showReady) {
                    NotificationManagerCompat.from(context).cancel(NOTIF_ID_PROGRESS)
                    notifyStatus(
                        id = NOTIF_ID_READY,
                        channelId = CHANNEL_UPDATES,
                        title = "Update ready to install",
                        text = "Version ${event.version} passed verification and is ready.",
                        priority = NotificationCompat.PRIORITY_DEFAULT,
                        autoCancel = true,
                    )
                }
            }

            is UpdaterEvent.UpdateFailed -> {
                if (config.showFailure) {
                    NotificationManagerCompat.from(context).cancel(NOTIF_ID_PROGRESS)
                    notifyStatus(
                        id = NOTIF_ID_STATUS,
                        channelId = CHANNEL_UPDATES,
                        title = "Update failed",
                        text = "Unable to complete update. Open the app to retry.",
                        priority = NotificationCompat.PRIORITY_DEFAULT,
                        autoCancel = true,
                    )
                }
            }

            is UpdaterEvent.UpdateCancelled -> {
                NotificationManagerCompat.from(context).cancel(NOTIF_ID_PROGRESS)
            }

            else -> Unit
        }
    }

    private fun notifyProgress(progress: DownloadProgress) {
        val nowMs = System.currentTimeMillis()
        if (!shouldEmitProgress(nowMs, lastProgressNotifyAtMs, config.progressThrottleMillis)) {
            return
        }
        lastProgressNotifyAtMs = nowMs

        val total = progress.totalBytes
        val pct = progress.percentage?.toInt()
        val indeterminate = total == null || pct == null
        val builder = NotificationCompat.Builder(context, CHANNEL_PROGRESS)
            .setSmallIcon(iconResId())
            .setContentTitle("Downloading update")
            .setContentText(
                if (pct != null) "$pct% downloaded" else "Downloading…",
            )
            .setOnlyAlertOnce(true)
            .setOngoing(true)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .setProgress(100, (pct ?: 0).coerceIn(0, 99), indeterminate)
            .setContentIntent(launchPendingIntent())

        postSafely(NOTIF_ID_PROGRESS, builder.build())
    }

    private fun notifyStatus(
        id: Int,
        channelId: String,
        title: String,
        text: String,
        priority: Int,
        autoCancel: Boolean,
    ) {
        val notification = NotificationCompat.Builder(context, channelId)
            .setSmallIcon(iconResId())
            .setContentTitle(title)
            .setContentText(text)
            .setPriority(priority)
            .setAutoCancel(autoCancel)
            .setContentIntent(launchPendingIntent())
            .build()
        postSafely(id, notification)
    }

    private fun launchPendingIntent(): PendingIntent? {
        val launchIntent = context.packageManager.getLaunchIntentForPackage(context.packageName)
            ?: return null
        launchIntent.flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        return PendingIntent.getActivity(context, 0, launchIntent, flags)
    }

    private fun iconResId(): Int =
        config.smallIconResId ?: context.applicationInfo.icon.takeIf { it != 0 }
            ?: android.R.drawable.stat_sys_download

    private fun postSafely(id: Int, notification: android.app.Notification) {
        if (!canPostNotifications()) return
        runCatching {
            NotificationManagerCompat.from(context).notify(id, notification)
        }
    }

    companion object {
        const val CHANNEL_UPDATES = "universal_updater_status"
        const val CHANNEL_PROGRESS = "universal_updater_progress"

        private const val NOTIF_ID_AVAILABLE = 41001
        private const val NOTIF_ID_PROGRESS = 41002
        private const val NOTIF_ID_READY = 41003
        private const val NOTIF_ID_STATUS = 41004

        /** Pure permission gate helper (exposed for JVM unit tests). */
        fun canPost(enabled: Boolean, sdkInt: Int, permissionGranted: Boolean): Boolean {
            if (!enabled) return false
            return if (sdkInt >= Build.VERSION_CODES.TIRAMISU) permissionGranted else true
        }

        /** Pure progress throttling helper (exposed for JVM unit tests). */
        fun shouldEmitProgress(nowMs: Long, lastEmitMs: Long, throttleMs: Long): Boolean =
            throttleMs <= 0L || (nowMs - lastEmitMs) >= throttleMs
    }
}
