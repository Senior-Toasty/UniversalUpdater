package io.universalupdater.config

import io.universalupdater.model.ReleaseChannel
import kotlinx.serialization.Serializable

/**
 * Trusted Ed25519 verifying key pinned by the host Android application.
 */
@Serializable
data class TrustedKey(
    val keyId: String,
    val publicKeyHex: String,
)

/**
 * GitHub Releases provider configuration passed directly to the Rust core.
 */
data class GitHubProviderConfig(
    val owner: String,
    val repo: String,
    val id: String = "github",
    val apiBaseUrl: String? = null,
    val accessToken: String? = null,
)

/**
 * Network constraint for WorkManager background update checks.
 */
enum class UpdateNetworkType {
    CONNECTED,
    UNMETERED,
    NOT_ROAMING,
}

/**
 * Policy for duplicate periodic work scheduling.
 */
enum class DuplicateWorkPolicy {
    /** Keep the existing scheduled worker unchanged if already queued. */
    KEEP,

    /** Replace the existing schedule with the new configuration. */
    UPDATE,
}

/**
 * Background scheduling options enforced through Android WorkManager.
 * Android controls exact execution timing; intervals below 15 minutes are clamped.
 */
data class CheckScheduleConfig(
    val intervalMinutes: Long = 360L,
    val networkType: UpdateNetworkType = UpdateNetworkType.CONNECTED,
    val requiresBatteryNotLow: Boolean = true,
    val requiresStorageNotLow: Boolean = true,
    val requiresCharging: Boolean = false,
    val duplicatePolicy: DuplicateWorkPolicy = DuplicateWorkPolicy.KEEP,
    val initialBackoffSeconds: Long = 60L,
) {
    /** Effective interval clamped to WorkManager's 15-minute minimum. */
    val effectiveIntervalMinutes: Long
        get() = intervalMinutes.coerceAtLeast(MIN_WORK_INTERVAL_MINUTES)

    companion object {
        const val MIN_WORK_INTERVAL_MINUTES: Long = 15L
    }
}

/**
 * User-controlled notification configuration.
 * The SDK continues to operate identically when notifications are disabled or denied.
 */
data class NotificationConfig(
    val enabled: Boolean = true,
    val showAvailable: Boolean = true,
    val showProgress: Boolean = true,
    val showCompleted: Boolean = true,
    val showReady: Boolean = true,
    val showFailure: Boolean = true,
    val progressThrottleMillis: Long = 750L,
    val smallIconResId: Int? = null,
)

/**
 * Top-level configuration used to initialize [io.universalupdater.UniversalUpdater].
 */
data class UpdaterConfig(
    val appId: String,
    val installedVersion: String,
    val githubProvider: GitHubProviderConfig? = null,
    val channel: ReleaseChannel = ReleaseChannel.STABLE,
    val minSupportedVersion: String? = null,
    val allowDowngrade: Boolean = false,
    val requireSignedManifest: Boolean = true,
    val trustedKeys: List<TrustedKey> = emptyList(),
    val maxConcurrentDownloads: Int = 2,
    val maxAssetSizeBytes: Long? = null,
    val sessionTtlSeconds: Long = 7L * 24L * 60L * 60L,
    val eventQueueCapacity: Int = 256,
    val notifications: NotificationConfig = NotificationConfig(),
    val autoRecoverOnInit: Boolean = true,
    val verifyPackageCertificate: Boolean = true,
)
