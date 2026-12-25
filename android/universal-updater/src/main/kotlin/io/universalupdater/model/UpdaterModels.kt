package io.universalupdater.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/**
 * Explicit lifecycle states mirrored from the shared Rust `universal-updater-core` engine.
 */
@Serializable
enum class UpdateState {
    @SerialName("idle") IDLE,
    @SerialName("checking") CHECKING,
    @SerialName("update_available") UPDATE_AVAILABLE,
    @SerialName("up_to_date") UP_TO_DATE,
    @SerialName("downloading") DOWNLOADING,
    @SerialName("download_paused") DOWNLOAD_PAUSED,
    @SerialName("downloaded") DOWNLOADED,
    @SerialName("verifying") VERIFYING,
    @SerialName("verified") VERIFIED,
    @SerialName("ready_for_installation") READY_FOR_INSTALLATION,
    @SerialName("installation_pending") INSTALLATION_PENDING,
    @SerialName("completed") COMPLETED,
    @SerialName("failed") FAILED,
    @SerialName("cancelled") CANCELLED;

    val isBusy: Boolean
        get() = this == CHECKING || this == DOWNLOADING || this == VERIFYING

    val isTerminal: Boolean
        get() = this == UP_TO_DATE || this == COMPLETED || this == FAILED || this == CANCELLED

    companion object {
        fun fromWire(value: String): UpdateState =
            when (value.lowercase()) {
                "idle" -> IDLE
                "checking" -> CHECKING
                "update_available" -> UPDATE_AVAILABLE
                "up_to_date" -> UP_TO_DATE
                "downloading" -> DOWNLOADING
                "download_paused" -> DOWNLOAD_PAUSED
                "downloaded" -> DOWNLOADED
                "verifying" -> VERIFYING
                "verified" -> VERIFIED
                "ready_for_installation" -> READY_FOR_INSTALLATION
                "installation_pending" -> INSTALLATION_PENDING
                "completed" -> COMPLETED
                "failed" -> FAILED
                "cancelled" -> CANCELLED
                else -> IDLE
            }
    }
}

/**
 * Individual download status reported by the Phase 2 Rust download engine.
 */
@Serializable
enum class DownloadStatus {
    @SerialName("queued") QUEUED,
    @SerialName("downloading") DOWNLOADING,
    @SerialName("paused") PAUSED,
    @SerialName("retrying") RETRYING,
    @SerialName("verifying") VERIFYING,
    @SerialName("verified") VERIFIED,
    @SerialName("failed") FAILED,
    @SerialName("cancelled") CANCELLED;

    companion object {
        fun fromWire(value: String): DownloadStatus =
            when (value.lowercase()) {
                "queued" -> QUEUED
                "downloading" -> DOWNLOADING
                "paused" -> PAUSED
                "retrying" -> RETRYING
                "verifying" -> VERIFYING
                "verified" -> VERIFIED
                "failed" -> FAILED
                "cancelled" -> CANCELLED
                else -> QUEUED
            }
    }
}

/**
 * Release channel supported by UniversalUpdater.
 */
@Serializable
enum class ReleaseChannel(val wireName: String) {
    @SerialName("stable") STABLE("stable"),
    @SerialName("prerelease") PRERELEASE("prerelease"),
}

/**
 * Structured error classifications mapped 1:1 from Rust `ErrorKind`.
 */
enum class UpdaterErrorKind {
    VALIDATION,
    SECURITY,
    NETWORK,
    TIMEOUT,
    RATE_LIMIT,
    SERVER,
    CLIENT,
    NOT_FOUND,
    UNEXPECTED_CONTENT,
    INTEGRITY,
    INSUFFICIENT_STORAGE,
    STORAGE,
    PERSISTENCE,
    RECOVERY,
    CONCURRENCY,
    PAUSED,
    CANCELLED,
    STATE_TRANSITION,
    NO_COMPATIBLE_ASSET,
    NATIVE_INIT,
    INSTALL_PERMISSION_REQUIRED,
    INSTALL_REJECTED,
    UNKNOWN;

    companion object {
        fun fromWire(value: String): UpdaterErrorKind =
            when (value.lowercase()) {
                "validation" -> VALIDATION
                "security" -> SECURITY
                "network" -> NETWORK
                "timeout" -> TIMEOUT
                "rate_limit" -> RATE_LIMIT
                "server" -> SERVER
                "client" -> CLIENT
                "not_found" -> NOT_FOUND
                "unexpected_content" -> UNEXPECTED_CONTENT
                "integrity" -> INTEGRITY
                "insufficient_storage" -> INSUFFICIENT_STORAGE
                "storage" -> STORAGE
                "persistence" -> PERSISTENCE
                "recovery" -> RECOVERY
                "concurrency" -> CONCURRENCY
                "paused" -> PAUSED
                "cancelled" -> CANCELLED
                "state_transition" -> STATE_TRANSITION
                "no_compatible_asset" -> NO_COMPATIBLE_ASSET
                else -> UNKNOWN
            }
    }
}

/**
 * Typed exception surfaced by the Android SDK for Rust, JNI, storage, or install errors.
 */
class UpdaterException(
    val kind: UpdaterErrorKind,
    override val message: String,
    val retryable: Boolean = false,
    cause: Throwable? = null,
) : Exception(message, cause)

/**
 * Throttled download progress snapshot.
 * Percentage is guaranteed strictly below 100.0 until [status] is [DownloadStatus.VERIFIED].
 */
data class DownloadProgress(
    val downloadId: String,
    val bytesDownloaded: Long,
    val totalBytes: Long?,
    val percentage: Double?,
    val speedBytesPerSec: Long?,
    val etaSeconds: Long?,
    val status: DownloadStatus,
    val resumed: Boolean,
    val attempt: Int,
)

/**
 * Metadata for an eligible update candidate detected by the Rust core.
 */
data class AvailableUpdate(
    val sessionId: String,
    val version: String,
    val channel: ReleaseChannel,
    val mandatory: Boolean,
    val manifestVerified: Boolean,
    val releaseNotes: String?,
    val assetFilename: String?,
    val assetSize: Long?,
    val fromCache: Boolean,
    val state: UpdateState,
)

/**
 * Verified update artifact ready for authorized Android `PackageInstaller` handoff.
 */
data class VerifiedArtifact(
    val sessionId: String,
    val appId: String,
    val version: String,
    val channel: ReleaseChannel,
    val filename: String,
    val path: String,
    val size: Long,
    val sha256: String,
    val manifestSequence: Long,
    val mandatory: Boolean,
    val releaseNotes: String?,
    val verifiedAtIso: String,
)

/**
 * Result of recovering persisted sessions on app startup / after process death.
 */
data class RecoveryOutcome(
    val sessionId: String,
    val restoredState: UpdateState,
    val verifiedArtifact: VerifiedArtifact?,
    val discarded: Boolean,
    val reason: String,
)

/**
 * Summary of expired, abandoned, or corrupt persisted sessions removed.
 */
data class CleanupReport(
    val expiredRemoved: Int,
    val corruptRemoved: Int,
)

/**
 * Result returned by [io.universalupdater.UniversalUpdater.checkForUpdates].
 */
data class CheckResult(
    val sessionId: String,
    val state: UpdateState,
    val updateAvailable: Boolean,
    val fromCache: Boolean,
    val availableUpdate: AvailableUpdate?,
)

/**
 * Outcome reported by Android's `PackageInstaller` session flow.
 */
sealed interface InstallOutcome {
    data class PendingUserAction(val sessionId: String, val androidSessionId: Int) : InstallOutcome
    data class Success(val sessionId: String) : InstallOutcome
    data class Cancelled(val sessionId: String, val reason: String) : InstallOutcome
    data class Failure(val sessionId: String, val reason: String, val statusCode: Int) : InstallOutcome
}

/**
 * Ordered structured lifecycle events mapped 1:1 from Rust `OrchestratorEvent`.
 */
sealed interface UpdaterEvent {
    val sequence: Long
    val sessionId: String?
    val timestampIso: String
    val state: UpdateState

    data class UpdateCheckStarted(
        override val sequence: Long,
        override val sessionId: String?,
        override val timestampIso: String,
        override val state: UpdateState,
        val providerId: String,
        val channel: ReleaseChannel,
    ) : UpdaterEvent

    data class UpdateCheckCompleted(
        override val sequence: Long,
        override val sessionId: String?,
        override val timestampIso: String,
        override val state: UpdateState,
        val providerId: String,
        val updateAvailable: Boolean,
        val fromCache: Boolean,
    ) : UpdaterEvent

    data class UpdateAvailable(
        override val sequence: Long,
        override val sessionId: String?,
        override val timestampIso: String,
        override val state: UpdateState,
        val version: String,
        val channel: ReleaseChannel,
        val mandatory: Boolean,
        val releaseNotes: String?,
        val manifestVerified: Boolean,
    ) : UpdaterEvent

    data class NoUpdateAvailable(
        override val sequence: Long,
        override val sessionId: String?,
        override val timestampIso: String,
        override val state: UpdateState,
        val installedVersion: String,
        val checkedVersion: String?,
        val reason: String,
    ) : UpdaterEvent

    data class ManifestVerified(
        override val sequence: Long,
        override val sessionId: String?,
        override val timestampIso: String,
        override val state: UpdateState,
        val version: String,
        val channel: ReleaseChannel,
        val manifestSequence: Long,
        val keyId: String,
        val assetFilename: String,
        val assetSize: Long,
    ) : UpdaterEvent

    data class DownloadStarted(
        override val sequence: Long,
        override val sessionId: String?,
        override val timestampIso: String,
        override val state: UpdateState,
        val downloadId: String,
        val assetFilename: String,
        val expectedSize: Long?,
        val resumed: Boolean,
    ) : UpdaterEvent

    data class DownloadProgressUpdated(
        override val sequence: Long,
        override val sessionId: String?,
        override val timestampIso: String,
        override val state: UpdateState,
        val progress: DownloadProgress,
    ) : UpdaterEvent

    data class DownloadPaused(
        override val sequence: Long,
        override val sessionId: String?,
        override val timestampIso: String,
        override val state: UpdateState,
        val downloadId: String?,
        val bytesDownloaded: Long?,
    ) : UpdaterEvent

    data class DownloadResumed(
        override val sequence: Long,
        override val sessionId: String?,
        override val timestampIso: String,
        override val state: UpdateState,
        val downloadId: String,
        val resumedFromBytes: Long,
    ) : UpdaterEvent

    data class DownloadCompleted(
        override val sequence: Long,
        override val sessionId: String?,
        override val timestampIso: String,
        override val state: UpdateState,
        val downloadId: String,
        val size: Long,
        val resumed: Boolean,
    ) : UpdaterEvent

    data class VerificationStarted(
        override val sequence: Long,
        override val sessionId: String?,
        override val timestampIso: String,
        override val state: UpdateState,
        val version: String,
        val assetFilename: String,
    ) : UpdaterEvent

    data class VerificationCompleted(
        override val sequence: Long,
        override val sessionId: String?,
        override val timestampIso: String,
        override val state: UpdateState,
        val version: String,
        val assetFilename: String,
        val size: Long,
        val sha256: String,
    ) : UpdaterEvent

    data class UpdateReady(
        override val sequence: Long,
        override val sessionId: String?,
        override val timestampIso: String,
        override val state: UpdateState,
        val version: String,
        val channel: ReleaseChannel,
        val assetFilename: String,
        val size: Long,
        val sha256: String,
        val mandatory: Boolean,
    ) : UpdaterEvent

    data class UpdateFailed(
        override val sequence: Long,
        override val sessionId: String?,
        override val timestampIso: String,
        override val state: UpdateState,
        val kind: UpdaterErrorKind,
        val message: String,
        val retryable: Boolean,
        val stage: UpdateState,
    ) : UpdaterEvent

    data class UpdateCancelled(
        override val sequence: Long,
        override val sessionId: String?,
        override val timestampIso: String,
        override val state: UpdateState,
        val stage: UpdateState,
        val reason: String?,
    ) : UpdaterEvent
}
