package io.universalupdater

import android.content.Context
import io.universalupdater.bridge.JniRustBridge
import io.universalupdater.bridge.NativeBridge
import io.universalupdater.config.CheckScheduleConfig
import io.universalupdater.config.UpdaterConfig
import io.universalupdater.install.ApkInstaller
import io.universalupdater.model.AvailableUpdate
import io.universalupdater.model.CheckResult
import io.universalupdater.model.CleanupReport
import io.universalupdater.model.DownloadProgress
import io.universalupdater.model.InstallOutcome
import io.universalupdater.model.RecoveryOutcome
import io.universalupdater.model.ReleaseChannel
import io.universalupdater.model.UpdateState
import io.universalupdater.model.UpdaterErrorKind
import io.universalupdater.model.UpdaterEvent
import io.universalupdater.model.UpdaterException
import io.universalupdater.model.VerifiedArtifact
import io.universalupdater.notification.UpdateNotificationManager
import io.universalupdater.orchestration.AndroidUpdateAdapter
import io.universalupdater.scheduling.UpdateScheduler
import io.universalupdater.storage.AndroidStorage
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import java.io.Closeable

/**
 * Public entry point for the UniversalUpdater native Android SDK.
 *
 * All update intelligence (SemVer comparison, Ed25519 manifest verification,
 * streaming/resumable downloads, SHA-256 verification, 14-state machine, and
 * durable session recovery) lives in the shared Rust core.
 *
 * Android provides lifecycle integration, WorkManager scheduling, `StatFs`
 * storage checks, optional notifications, and official `PackageInstaller` handoff.
 */
class UniversalUpdater private constructor(
    private val appContext: Context,
    private val adapter: AndroidUpdateAdapter,
    private val installer: ApkInstaller,
    private val notifications: UpdateNotificationManager,
) : Closeable {

    /** Checks the configured provider for updates using current policy. */
    suspend fun checkForUpdates(): CheckResult = adapter.checkForUpdates()

    /** Verifies and evaluates a raw signed manifest JSON document directly. */
    suspend fun checkWithManifest(rawManifestJson: String): CheckResult =
        adapter.checkWithManifest(rawManifestJson)

    /** Downloads, verifies, and stages the available update for authorized installation. */
    suspend fun startDownload(): VerifiedArtifact = adapter.startDownload()

    /** Pauses the active download while preserving partial data for resume. */
    suspend fun pauseDownload() = adapter.pauseDownload()

    /** Resumes a paused or interrupted verified download. */
    suspend fun resumeDownload(): VerifiedArtifact = adapter.resumeDownload()

    /** Cancels the active operation or non-terminal update session. */
    suspend fun cancelUpdate(reason: String = "cancelled by user"): Boolean =
        adapter.cancelUpdate(reason)

    /** Switches the active release channel (`STABLE` or `PRERELEASE`). */
    suspend fun setChannel(channel: ReleaseChannel) = adapter.setChannel(channel)

    /** Reactive stream of the current update lifecycle state. */
    fun observeUpdateState(): StateFlow<UpdateState> = adapter.state

    /** Reactive stream of throttled download progress snapshots. */
    fun observeDownloadProgress(): StateFlow<DownloadProgress?> = adapter.progress

    /** Reactive stream of structured, ordered lifecycle events. */
    fun observeEvents(): SharedFlow<UpdaterEvent> = adapter.events

    /** Reactive stream of the latest classified error, if any. */
    fun observeLastError(): StateFlow<UpdaterException?> = adapter.lastError

    /** Returns the most recently detected eligible update metadata, if any. */
    suspend fun getAvailableUpdate(): AvailableUpdate? = adapter.getAvailableUpdate()

    /** Returns the verified update artifact ready for installation handoff, if any. */
    suspend fun getVerifiedArtifact(): VerifiedArtifact? = adapter.getVerifiedArtifact()

    /** Recovers persisted update sessions after process death or restart. */
    suspend fun recoverSessions(): List<RecoveryOutcome> = adapter.recoverSessions()

    /** Removes expired, abandoned, or corrupt persisted session entries. */
    suspend fun cleanupExpiredSessions(): CleanupReport = adapter.cleanupExpiredSessions()

    /** Schedules persistent periodic background update checks via WorkManager. */
    fun scheduleAutomaticChecks(config: CheckScheduleConfig = CheckScheduleConfig()) {
        UpdateScheduler.schedule(appContext, config)
    }

    /** Cancels any scheduled periodic background update checks. */
    fun cancelAutomaticChecks() {
        UpdateScheduler.cancel(appContext)
    }

    /** Returns `true` if the host app can request package installations from Android. */
    fun canRequestPackageInstalls(): Boolean = installer.canRequestPackageInstalls()

    /** Opens the system settings screen for granting "Install unknown apps" permission. */
    fun openUnknownSourcesSettings() {
        appContext.startActivity(installer.createUnknownSourcesSettingsIntent())
    }

    /**
     * Validates [artifact] (or the current verified artifact) and hands it off to
     * Android's authorized [android.content.pm.PackageInstaller] session API.
     *
     * Never silently installs APKs.
     */
    suspend fun beginInstallation(artifact: VerifiedArtifact? = null): InstallOutcome {
        val target = artifact ?: getVerifiedArtifact()
            ?: throw UpdaterException(
                kind = UpdaterErrorKind.VALIDATION,
                message = "no verified update artifact available for installation",
            )
        val outcome = installer.beginInstallation(target)
        adapter.reportInstallOutcomeAsync(outcome)
        return outcome
    }

    /** Receives asynchronous [InstallOutcome] callbacks from `InstallResultReceiver`. */
    internal fun reportInstallOutcome(outcome: InstallOutcome) {
        adapter.reportInstallOutcomeAsync(outcome)
    }

    override fun close() {
        adapter.close()
        synchronized(Companion) {
            if (instance === this) {
                instance = null
            }
        }
    }

    companion object {
        @Volatile
        private var instance: UniversalUpdater? = null

        /**
         * Initializes the global [UniversalUpdater] SDK instance using the production
         * Rust JNI bridge. Safe to call from `Application.onCreate`.
         */
        fun initialize(
            context: Context,
            config: UpdaterConfig,
        ): UniversalUpdater = initializeInternal(context, config, JniRustBridge)

        /** Returns the initialized instance, throwing [UpdaterException] if uninitialized. */
        fun getInstance(): UniversalUpdater =
            instance ?: throw UpdaterException(
                kind = UpdaterErrorKind.NATIVE_INIT,
                message = "UniversalUpdater.initialize(context, config) must be called first",
            )

        /** Returns the initialized instance, or `null` if not yet initialized. */
        internal fun getInitializedOrNull(): UniversalUpdater? = instance

        /** Internal initialization seam allowing JVM tests to inject a fake [NativeBridge]. */
        internal fun initializeInternal(
            context: Context,
            config: UpdaterConfig,
            bridge: NativeBridge,
        ): UniversalUpdater {
            synchronized(this) {
                val appContext = context.applicationContext
                instance?.close()

                val storage = AndroidStorage(appContext)
                val notifications = UpdateNotificationManager(appContext, config.notifications).apply {
                    ensureChannels()
                }
                val installer = ApkInstaller(
                    context = appContext,
                    storage = storage,
                    verifyCertificateMatch = config.verifyPackageCertificate,
                )
                val adapter = AndroidUpdateAdapter(
                    bridge = bridge,
                    config = config,
                    architecture = storage.primaryArchitecture(),
                    downloadDir = storage.downloadsDir.absolutePath,
                    readAntiReplayJson = storage::readAntiReplayJson,
                    saveAntiReplayJson = storage::saveAntiReplayJson,
                    readAvailableStorageBytes = storage::availableStorageBytes,
                    readIsOffline = storage::isOffline,
                    onEventCallback = notifications::onEvent,
                )

                val created = UniversalUpdater(appContext, adapter, installer, notifications)
                instance = created
                return created
            }
        }
    }
}
