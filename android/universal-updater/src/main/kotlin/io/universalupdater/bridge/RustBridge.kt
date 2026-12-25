package io.universalupdater.bridge

import io.universalupdater.model.UpdaterErrorKind
import io.universalupdater.model.UpdaterException

/**
 * Internal bridge abstraction isolating JNI calls behind a testable boundary.
 * Consumers of the Android SDK never interact with this interface directly.
 */
interface NativeBridge {
    fun create(configJson: String): String
    fun destroy(handle: Long): String
    fun updateAvailableStorage(handle: Long, availableBytes: Long): String
    fun setOffline(handle: Long, offline: Boolean): String
    fun setChannel(handle: Long, channel: String): String
    fun checkForUpdates(handle: Long): String
    fun checkWithManifest(handle: Long, manifestJson: String): String
    fun startUpdate(handle: Long): String
    fun pauseDownload(handle: Long): String
    fun resumeDownload(handle: Long): String
    fun cancelSession(handle: Long, reason: String): String
    fun markInstallationPending(handle: Long, sessionId: String): String
    fun markInstallationCompleted(handle: Long, sessionId: String): String
    fun markInstallationFailed(handle: Long, sessionId: String, reason: String): String
    fun recoverSessions(handle: Long): String
    fun cleanupExpiredSessions(handle: Long): String
    fun getState(handle: Long): String
    fun getAvailableUpdate(handle: Long): String
    fun getVerifiedArtifact(handle: Long): String
    fun exportAntiReplayState(handle: Long): String
    fun pollEvents(handle: Long, afterSequence: Long, maxEvents: Int): String
}

/**
 * Production JNI binding to `libuniversal_updater_jni.so`.
 *
 * Class name and external method names are preserved by `consumer-rules.pro`
 * and match the exported C symbols in `crates/universal-updater-jni/src/jni_exports.rs`.
 */
internal object JniRustBridge : NativeBridge {
    private const val LIBRARY_NAME = "universal_updater_jni"

    @Volatile
    private var loaded: Boolean = false

    @Volatile
    private var loadError: Throwable? = null

    fun ensureLoaded() {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            val existingError = loadError
            if (existingError != null) {
                throw UpdaterException(
                    kind = UpdaterErrorKind.NATIVE_INIT,
                    message = "failed to load native library '$LIBRARY_NAME': ${existingError.message}",
                    cause = existingError,
                )
            }
            try {
                System.loadLibrary(LIBRARY_NAME)
                loaded = true
            } catch (t: Throwable) {
                loadError = t
                throw UpdaterException(
                    kind = UpdaterErrorKind.NATIVE_INIT,
                    message = "failed to load native library '$LIBRARY_NAME': ${t.message}",
                    cause = t,
                )
            }
        }
    }

    override fun create(configJson: String): String {
        ensureLoaded()
        return nativeCreate(configJson)
    }

    override fun destroy(handle: Long): String = nativeDestroy(handle)
    override fun updateAvailableStorage(handle: Long, availableBytes: Long): String =
        nativeUpdateAvailableStorage(handle, availableBytes)

    override fun setOffline(handle: Long, offline: Boolean): String = nativeSetOffline(handle, offline)
    override fun setChannel(handle: Long, channel: String): String = nativeSetChannel(handle, channel)
    override fun checkForUpdates(handle: Long): String = nativeCheckForUpdates(handle)
    override fun checkWithManifest(handle: Long, manifestJson: String): String =
        nativeCheckWithManifest(handle, manifestJson)

    override fun startUpdate(handle: Long): String = nativeStartUpdate(handle)
    override fun pauseDownload(handle: Long): String = nativePauseDownload(handle)
    override fun resumeDownload(handle: Long): String = nativeResumeDownload(handle)
    override fun cancelSession(handle: Long, reason: String): String =
        nativeCancelSession(handle, reason)

    override fun markInstallationPending(handle: Long, sessionId: String): String =
        nativeMarkInstallationPending(handle, sessionId)

    override fun markInstallationCompleted(handle: Long, sessionId: String): String =
        nativeMarkInstallationCompleted(handle, sessionId)

    override fun markInstallationFailed(handle: Long, sessionId: String, reason: String): String =
        nativeMarkInstallationFailed(handle, sessionId, reason)

    override fun recoverSessions(handle: Long): String = nativeRecoverSessions(handle)
    override fun cleanupExpiredSessions(handle: Long): String = nativeCleanupExpiredSessions(handle)
    override fun getState(handle: Long): String = nativeGetState(handle)
    override fun getAvailableUpdate(handle: Long): String = nativeGetAvailableUpdate(handle)
    override fun getVerifiedArtifact(handle: Long): String = nativeGetVerifiedArtifact(handle)
    override fun exportAntiReplayState(handle: Long): String = nativeExportAntiReplayState(handle)
    override fun pollEvents(handle: Long, afterSequence: Long, maxEvents: Int): String =
        nativePollEvents(handle, afterSequence, maxEvents)

    @JvmStatic
    private external fun nativeCreate(configJson: String): String

    @JvmStatic
    private external fun nativeDestroy(handle: Long): String

    @JvmStatic
    private external fun nativeUpdateAvailableStorage(handle: Long, availableBytes: Long): String

    @JvmStatic
    private external fun nativeSetOffline(handle: Long, offline: Boolean): String

    @JvmStatic
    private external fun nativeSetChannel(handle: Long, channel: String): String

    @JvmStatic
    private external fun nativeCheckForUpdates(handle: Long): String

    @JvmStatic
    private external fun nativeCheckWithManifest(handle: Long, manifestJson: String): String

    @JvmStatic
    private external fun nativeStartUpdate(handle: Long): String

    @JvmStatic
    private external fun nativePauseDownload(handle: Long): String

    @JvmStatic
    private external fun nativeResumeDownload(handle: Long): String

    @JvmStatic
    private external fun nativeCancelSession(handle: Long, reason: String): String

    @JvmStatic
    private external fun nativeMarkInstallationPending(handle: Long, sessionId: String): String

    @JvmStatic
    private external fun nativeMarkInstallationCompleted(handle: Long, sessionId: String): String

    @JvmStatic
    private external fun nativeMarkInstallationFailed(
        handle: Long,
        sessionId: String,
        reason: String,
    ): String

    @JvmStatic
    private external fun nativeRecoverSessions(handle: Long): String

    @JvmStatic
    private external fun nativeCleanupExpiredSessions(handle: Long): String

    @JvmStatic
    private external fun nativeGetState(handle: Long): String

    @JvmStatic
    private external fun nativeGetAvailableUpdate(handle: Long): String

    @JvmStatic
    private external fun nativeGetVerifiedArtifact(handle: Long): String

    @JvmStatic
    private external fun nativeExportAntiReplayState(handle: Long): String

    @JvmStatic
    private external fun nativePollEvents(
        handle: Long,
        afterSequence: Long,
        maxEvents: Int,
    ): String
}
