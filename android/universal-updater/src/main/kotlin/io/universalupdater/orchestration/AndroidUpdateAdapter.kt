package io.universalupdater.orchestration

import io.universalupdater.bridge.JsonCodec
import io.universalupdater.bridge.NativeBridge
import io.universalupdater.config.UpdaterConfig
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
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.Closeable
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

/**
 * Coroutine-safe adapter coordinating calls to [NativeBridge], polling ordered
 * events from the Rust core, and exposing reactive [StateFlow] and [SharedFlow] streams.
 */
class AndroidUpdateAdapter(
    private val bridge: NativeBridge,
    private val config: UpdaterConfig,
    private val architecture: String,
    private val downloadDir: String,
    private val readAntiReplayJson: () -> String?,
    private val saveAntiReplayJson: (String) -> Unit,
    private val readAvailableStorageBytes: () -> Long?,
    private val readIsOffline: () -> Boolean,
    private val onEventCallback: ((UpdaterEvent) -> Unit)? = null,
    private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
    private val eventPollIntervalMs: Long = 100L,
) : Closeable {

    private val scope = CoroutineScope(SupervisorJob() + ioDispatcher)
    private val closed = AtomicBoolean(false)
    private val eventCursor = AtomicLong(0L)
    private val resetPollBackoff = AtomicBoolean(false)
    private val handle: Long

    private val _state = MutableStateFlow(UpdateState.IDLE)
    val state: StateFlow<UpdateState> = _state.asStateFlow()

    private val _progress = MutableStateFlow<DownloadProgress?>(null)
    val progress: StateFlow<DownloadProgress?> = _progress.asStateFlow()

    private val _lastError = MutableStateFlow<UpdaterException?>(null)
    val lastError: StateFlow<UpdaterException?> = _lastError.asStateFlow()

    private val _events = MutableSharedFlow<UpdaterEvent>(
        replay = 0,
        extraBufferCapacity = 64,
    )
    val events: SharedFlow<UpdaterEvent> = _events.asSharedFlow()

    private val pollJob: Job

    init {
        val initJson = JsonCodec.encodeInitConfig(
            config = config,
            architecture = architecture,
            downloadDir = downloadDir,
            antiReplayJson = readAntiReplayJson(),
            availableStorageBytes = readAvailableStorageBytes(),
            isOffline = readIsOffline(),
        )
        handle = JsonCodec.unwrap(bridge.create(initJson))
        pollJob = scope.launch {
            val baseIntervalMs = eventPollIntervalMs.coerceAtLeast(1L)
            val maxIdleIntervalMs = maxOf(baseIntervalMs, 1_000L)
            var currentIntervalMs = baseIntervalMs
            while (isActive && !closed.get()) {
                val drained = drainEventsCount()
                currentIntervalMs = if (drained > 0 || resetPollBackoff.getAndSet(false)) {
                    baseIntervalMs
                } else if (currentIntervalMs >= maxIdleIntervalMs / 2L) {
                    maxIdleIntervalMs
                } else {
                    currentIntervalMs * 2L
                }
                delay(currentIntervalMs)
            }
        }
    }

    suspend fun checkForUpdates(): CheckResult = runBridgeCall {
        syncEnvironment()
        val result = JsonCodec.decodeCheckResult(bridge.checkForUpdates(handle))
        _state.value = result.state
        persistAntiReplay()
        result
    }

    suspend fun checkWithManifest(rawManifestJson: String): CheckResult = runBridgeCall {
        val result = JsonCodec.decodeCheckResult(bridge.checkWithManifest(handle, rawManifestJson))
        _state.value = result.state
        persistAntiReplay()
        result
    }

    suspend fun startDownload(): VerifiedArtifact = runBridgeCall {
        syncEnvironment()
        val artifact = JsonCodec.decodeArtifact(bridge.startUpdate(handle))
        _state.value = UpdateState.READY_FOR_INSTALLATION
        artifact
    }

    suspend fun pauseDownload() = runBridgeCall {
        JsonCodec.unwrap<Boolean>(bridge.pauseDownload(handle))
        _state.value = UpdateState.DOWNLOAD_PAUSED
    }

    suspend fun resumeDownload(): VerifiedArtifact = runBridgeCall {
        syncEnvironment()
        val artifact = JsonCodec.decodeArtifact(bridge.resumeDownload(handle))
        _state.value = UpdateState.READY_FOR_INSTALLATION
        artifact
    }

    suspend fun cancelUpdate(reason: String = "cancelled by user"): Boolean = runBridgeCall {
        val signalled = JsonCodec.unwrap<Boolean>(bridge.cancelSession(handle, reason))
        refreshState()
        signalled
    }

    suspend fun setChannel(channel: ReleaseChannel) = runBridgeCall {
        JsonCodec.unwrap<Boolean>(bridge.setChannel(handle, channel.wireName))
    }

    suspend fun recoverSessions(): List<RecoveryOutcome> = runBridgeCall {
        val outcomes = JsonCodec.decodeRecoveryOutcomes(bridge.recoverSessions(handle))
        refreshState()
        persistAntiReplay()
        outcomes
    }

    suspend fun cleanupExpiredSessions(): CleanupReport = runBridgeCall {
        JsonCodec.decodeCleanupReport(bridge.cleanupExpiredSessions(handle))
    }

    suspend fun getAvailableUpdate(): AvailableUpdate? = runBridgeCall {
        JsonCodec.unwrapNullableAvailable(bridge.getAvailableUpdate(handle))
    }

    suspend fun getVerifiedArtifact(): VerifiedArtifact? = runBridgeCall {
        JsonCodec.unwrapNullableArtifact(bridge.getVerifiedArtifact(handle))
    }

    suspend fun markInstallationPending(sessionId: String) = runBridgeCall {
        JsonCodec.unwrap<Boolean>(bridge.markInstallationPending(handle, sessionId))
        _state.value = UpdateState.INSTALLATION_PENDING
    }

    suspend fun markInstallationCompleted(sessionId: String) = runBridgeCall {
        JsonCodec.unwrap<Boolean>(bridge.markInstallationCompleted(handle, sessionId))
        _state.value = UpdateState.COMPLETED
    }

    suspend fun markInstallationFailed(sessionId: String, reason: String) = runBridgeCall {
        JsonCodec.unwrap<Boolean>(bridge.markInstallationFailed(handle, sessionId, reason))
        _state.value = UpdateState.FAILED
    }

    fun reportInstallOutcomeAsync(outcome: InstallOutcome) {
        scope.launch {
            runCatching {
                when (outcome) {
                    is InstallOutcome.PendingUserAction ->
                        markInstallationPending(outcome.sessionId)

                    is InstallOutcome.Success ->
                        markInstallationCompleted(outcome.sessionId)

                    is InstallOutcome.Cancelled ->
                        markInstallationFailed(outcome.sessionId, outcome.reason)

                    is InstallOutcome.Failure ->
                        markInstallationFailed(outcome.sessionId, outcome.reason)
                }
            }
        }
    }

    internal fun drainEvents() {
        drainEventsCount()
    }

    private fun drainEventsCount(): Int {
        if (closed.get()) return 0
        var drained = 0
        runCatching {
            val raw = bridge.pollEvents(handle, eventCursor.get(), 64)
            val batch = JsonCodec.decodePolledEvents(raw)
            eventCursor.set(batch.nextSequence)
            drained = batch.events.size
            for (event in batch.events) {
                _state.value = event.state
                if (event is UpdaterEvent.DownloadProgressUpdated) {
                    _progress.value = event.progress
                } else if (event is UpdaterEvent.UpdateFailed) {
                    _lastError.value = UpdaterException(
                        kind = event.kind,
                        message = event.message,
                        retryable = event.retryable,
                    )
                } else if (event is UpdaterEvent.UpdateReady) {
                    _lastError.value = null
                }
                _events.tryEmit(event)
                onEventCallback?.invoke(event)
            }
        }
        return drained
    }

    private fun syncEnvironment() {
        readAvailableStorageBytes()?.let { bytes ->
            runCatching { bridge.updateAvailableStorage(handle, bytes) }
        }
        runCatching { bridge.setOffline(handle, readIsOffline()) }
    }

    private fun refreshState() {
        runCatching {
            val stateStr = JsonCodec.unwrap<String>(bridge.getState(handle))
            _state.value = UpdateState.fromWire(stateStr)
        }
    }

    private fun persistAntiReplay() {
        runCatching {
            val raw = bridge.exportAntiReplayState(handle)
            val env = JsonCodec.json.decodeFromString(
                io.universalupdater.bridge.EnvelopeDto.serializer(),
                raw,
            )
            if (env.ok && env.data != null) {
                saveAntiReplayJson(env.data.toString())
            }
        }
    }

    private suspend fun <T> runBridgeCall(block: () -> T): T {
        ensureOpen()
        return try {
            withContext(ioDispatcher) {
                resetPollBackoff.set(true)
                val result = block()
                drainEvents()
                result
            }
        } catch (ce: CancellationException) {
            runCatching { bridge.cancelSession(handle, "coroutine cancelled") }
            refreshState()
            throw ce
        } catch (ue: UpdaterException) {
            _lastError.value = ue
            drainEvents()
            throw ue
        } catch (t: Throwable) {
            val wrapped = UpdaterException(
                kind = UpdaterErrorKind.UNKNOWN,
                message = t.message ?: "unexpected bridge failure",
                cause = t,
            )
            _lastError.value = wrapped
            throw wrapped
        }
    }

    private fun ensureOpen() {
        if (closed.get()) {
            throw UpdaterException(
                kind = UpdaterErrorKind.STATE_TRANSITION,
                message = "UniversalUpdater instance has been closed",
            )
        }
    }

    override fun close() {
        if (!closed.compareAndSet(false, true)) return
        pollJob.cancel()
        runCatching { bridge.destroy(handle) }
        scope.cancel()
    }
}
