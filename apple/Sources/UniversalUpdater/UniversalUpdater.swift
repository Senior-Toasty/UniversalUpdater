import Foundation

/// Thread-safe public entry point for the UniversalUpdater Apple SDK
/// (iOS, iPadOS, macOS).
///
/// Implemented as a Swift `actor` so state transitions, handle ownership, and
/// `AsyncStream` event fan-out remain completely data-race free.
/// All update intelligence stays inside the shared Rust core.
public actor UniversalUpdater {
    public let config: UpdaterConfig
    public nonisolated let capabilities: PlatformCapabilities

    private let bridge: RustUpdaterBridge
    private let storage: AppleStorage
    private let antiReplayStore: AntiReplayStore
    private let platformAdapter: ApplePlatformAdapter
    private let handle: Int64

    private var eventCursor: UInt64 = 0
    private var isClosed: Bool = false
    private var resetPollBackoff: Bool = false
    private var pollTask: Task<Void, Never>?

    private var _currentState: UpdateState = .idle
    private var _currentProgress: DownloadProgress?
    private var _lastError: UpdaterError?

    private var stateContinuations: [UUID: AsyncStream<UpdateState>.Continuation] = [:]
    private var progressContinuations: [UUID: AsyncStream<DownloadProgress>.Continuation] = [:]
    private var eventContinuations: [UUID: AsyncStream<UpdaterEvent>.Continuation] = [:]
    private var errorContinuations: [UUID: AsyncStream<UpdaterError?>.Continuation] = [:]

    /// Initializes the SDK using the production UniFFI XCFramework bridge,
    /// app-private storage, and Keychain anti-replay store.
    public init(
        config: UpdaterConfig,
        bridge: RustUpdaterBridge = UniffiRustUpdaterBridge(),
        storageBaseDirectory: URL? = nil,
        antiReplayStore: AntiReplayStore? = nil
    ) throws {
        try config.validate()
        let resolvedStorage = try AppleStorage(
            appId: config.appId,
            baseDirectory: storageBaseDirectory
        )
        let resolvedReplayStore = antiReplayStore ?? KeychainAntiReplayStore(service: config.appId)
        let resolvedAdapter = ApplePlatformAdapter(
            platform: config.platform,
            distributionChannel: config.distributionChannel,
            storeURL: config.storeURL,
            verifyMacOSCodeSignature: config.verifyMacOSCodeSignature
        )

        let initJSON = try config.encodeRustInitJSON(
            downloadDir: resolvedStorage.downloadsURL.path,
            antiReplayJSON: resolvedReplayStore.read(),
            availableStorageBytes: resolvedStorage.availableStorageBytes(),
            isOffline: false
        )
        let createdHandle: Int64 = try BridgeCodec.unwrap(bridge.create(configJSON: initJSON))

        self.config = config
        self.capabilities = resolvedAdapter.capabilities
        self.bridge = bridge
        self.storage = resolvedStorage
        self.antiReplayStore = resolvedReplayStore
        self.platformAdapter = resolvedAdapter
        self.handle = createdHandle

        self.pollTask = Task { [weak self] in
            let baseInterval = max(config.eventPollIntervalNanoseconds, 1_000_000)
            let maxIdleInterval = max(baseInterval, 1_000_000_000)
            var currentInterval = baseInterval
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: currentInterval)
                guard let self else { break }
                let (drained, shouldReset) = await self.drainEventsWithActivity()
                if drained > 0 || shouldReset {
                    currentInterval = baseInterval
                } else {
                    currentInterval = min(currentInterval.saturatingMultiplyByTwo(), maxIdleInterval)
                }
            }
        }
    }

    deinit {
        pollTask?.cancel()
        if !isClosed {
            _ = bridge.dispose(handle: handle)
        }
    }

    // MARK: - Reactive State & Event Streams

    public var currentState: UpdateState { _currentState }
    public var currentProgress: DownloadProgress? { _currentProgress }
    public var lastError: UpdaterError? { _lastError }

    public func stateStream() -> AsyncStream<UpdateState> {
        let id = UUID()
        return AsyncStream { continuation in
            continuation.yield(_currentState)
            stateContinuations[id] = continuation
            continuation.onTermination = { [weak self] _ in
                Task { await self?.removeStateContinuation(id) }
            }
        }
    }

    public func progressStream() -> AsyncStream<DownloadProgress> {
        let id = UUID()
        return AsyncStream { continuation in
            if let _currentProgress {
                continuation.yield(_currentProgress)
            }
            progressContinuations[id] = continuation
            continuation.onTermination = { [weak self] _ in
                Task { await self?.removeProgressContinuation(id) }
            }
        }
    }

    public func eventStream() -> AsyncStream<UpdaterEvent> {
        let id = UUID()
        return AsyncStream { continuation in
            eventContinuations[id] = continuation
            continuation.onTermination = { [weak self] _ in
                Task { await self?.removeEventContinuation(id) }
            }
        }
    }

    public func errorStream() -> AsyncStream<UpdaterError?> {
        let id = UUID()
        return AsyncStream { continuation in
            continuation.yield(_lastError)
            errorContinuations[id] = continuation
            continuation.onTermination = { [weak self] _ in
                Task { await self?.removeErrorContinuation(id) }
            }
        }
    }

    // MARK: - Update Workflow

    /// Checks the configured update provider through the Rust core.
    public func checkForUpdates() async throws -> CheckResult {
        try ensureOpen()
        syncEnvironment()
        return try await withTaskCancellationHandler {
            do {
                let raw = bridge.checkForUpdates(handle: handle)
                let result: CheckResult = try BridgeCodec.unwrap(raw)
                updateState(result.state)
                persistAntiReplay()
                drainEvents()
                return result
            } catch let err as UpdaterError {
                recordError(err)
                drainEvents()
                throw err
            }
        } onCancel: {
            _ = self.bridge.cancelUpdate(handle: self.handle, reason: "swift task cancelled")
        }
    }

    /// Evaluates and cryptographically verifies a raw signed manifest JSON document.
    public func checkWithManifest(_ rawManifestJSON: String) async throws -> CheckResult {
        try ensureOpen()
        do {
            let raw = bridge.checkWithManifest(handle: handle, manifestJSON: rawManifestJSON)
            let result: CheckResult = try BridgeCodec.unwrap(raw)
            updateState(result.state)
            persistAntiReplay()
            drainEvents()
            return result
        } catch let err as UpdaterError {
            recordError(err)
            drainEvents()
            throw err
        }
    }

    /// Switches the active release channel (`stable` or `prerelease`).
    public func setChannel(_ channel: ReleaseChannel) throws {
        try ensureOpen()
        let _: Bool = try BridgeCodec.unwrap(
            bridge.setChannel(handle: handle, channelWire: channel.rawValue)
        )
    }

    /// Downloads, verifies SHA-256 integrity, and stages the update artifact.
    ///
    /// On iOS/iPadOS App Store distribution, throws `UpdaterError.platformUnsupported`
    /// instead of attempting disallowed binary downloads.
    public func startDownload() async throws -> VerifiedArtifact {
        try ensureOpen()
        if !capabilities.supportsDownloadToAppStorage {
            let err = UpdaterError(
                kind: .platformUnsupported,
                message: "direct binary downloads are disabled for \(config.platform.rawValue) (\(config.distributionChannel.rawValue)); use beginInstallation() for App Store/TestFlight handoff"
            )
            recordError(err)
            throw err
        }
        syncEnvironment()
        return try await withTaskCancellationHandler {
            do {
                let artifact: VerifiedArtifact = try BridgeCodec.unwrap(
                    bridge.startDownload(handle: handle)
                )
                updateState(.readyForInstallation)
                recordError(nil)
                drainEvents()
                return artifact
            } catch let err as UpdaterError {
                recordError(err)
                drainEvents()
                throw err
            }
        } onCancel: {
            _ = self.bridge.cancelUpdate(handle: self.handle, reason: "swift task cancelled")
        }
    }

    /// Pauses an active download while preserving partial data for resume.
    public func pauseDownload() throws {
        try ensureOpen()
        let _: Bool = try BridgeCodec.unwrap(bridge.pauseDownload(handle: handle))
        updateState(.downloadPaused)
        drainEvents()
    }

    /// Resumes a paused or interrupted verified update download.
    public func resumeDownload() async throws -> VerifiedArtifact {
        try ensureOpen()
        syncEnvironment()
        return try await withTaskCancellationHandler {
            do {
                let artifact: VerifiedArtifact = try BridgeCodec.unwrap(
                    bridge.resumeDownload(handle: handle)
                )
                updateState(.readyForInstallation)
                recordError(nil)
                drainEvents()
                return artifact
            } catch let err as UpdaterError {
                recordError(err)
                drainEvents()
                throw err
            }
        } onCancel: {
            _ = self.bridge.cancelUpdate(handle: self.handle, reason: "swift task cancelled")
        }
    }

    /// Cancels the active operation or current non-terminal update session.
    @discardableResult
    public func cancelUpdate(reason: String = "cancelled by user") throws -> Bool {
        try ensureOpen()
        let signalled: Bool = try BridgeCodec.unwrap(
            bridge.cancelUpdate(handle: handle, reason: reason)
        )
        refreshState()
        drainEvents()
        return signalled
    }

    public func getAvailableUpdate() throws -> AvailableUpdate? {
        try ensureOpen()
        return try BridgeCodec.unwrapOptional(bridge.getAvailableUpdate(handle: handle))
    }

    public func getVerifiedArtifact() throws -> VerifiedArtifact? {
        try ensureOpen()
        return try BridgeCodec.unwrapOptional(bridge.getVerifiedArtifact(handle: handle))
    }

    public func recoverSessions() throws -> [RecoveryOutcome] {
        try ensureOpen()
        let outcomes: [RecoveryOutcome] = try BridgeCodec.unwrap(
            bridge.recoverSessions(handle: handle)
        )
        refreshState()
        persistAntiReplay()
        drainEvents()
        return outcomes
    }

    public func cleanupExpiredSessions() throws -> CleanupReport {
        try ensureOpen()
        return try BridgeCodec.unwrap(bridge.cleanupExpiredSessions(handle: handle))
    }

    /// Performs the legal platform-specific distribution or installation handoff.
    public func beginInstallation(artifact: VerifiedArtifact? = nil) async throws -> InstallOutcome {
        try ensureOpen()
        let resolvedArtifact = try artifact ?? getVerifiedArtifact()
        let sessionId = resolvedArtifact?.sessionId
            ?? (try getAvailableUpdate()?.sessionId)
            ?? "no-session"
        let outcome = try await platformAdapter.handoff(
            sessionId: sessionId,
            artifact: resolvedArtifact,
            storage: storage
        )
        switch outcome {
        case .pendingUserAction(let sid, _),
             .revealedInFinder(let sid, _),
             .openedWithUserConsent(let sid, _),
             .openedStore(let sid, _):
            _ = try? BridgeCodec.unwrap(
                bridge.markInstallationPending(handle: handle, sessionId: sid),
                as: Bool.self
            )
        case .success(let sid):
            _ = try? BridgeCodec.unwrap(
                bridge.markInstallationCompleted(handle: handle, sessionId: sid),
                as: Bool.self
            )
        case .cancelled(let sid, let reason), .failure(let sid, let reason):
            _ = try? BridgeCodec.unwrap(
                bridge.markInstallationFailed(handle: handle, sessionId: sid, reason: reason),
                as: Bool.self
            )
        case .unsupported:
            break
        }
        refreshState()
        drainEvents()
        return outcome
    }

    /// Releases the native Rust handle and terminates event streams cleanly.
    public func close() {
        guard !isClosed else { return }
        isClosed = true
        pollTask?.cancel()
        pollTask = nil
        _ = bridge.dispose(handle: handle)

        stateContinuations.values.forEach { $0.finish() }
        stateContinuations.removeAll()
        progressContinuations.values.forEach { $0.finish() }
        progressContinuations.removeAll()
        eventContinuations.values.forEach { $0.finish() }
        eventContinuations.removeAll()
        errorContinuations.values.forEach { $0.finish() }
        errorContinuations.removeAll()
    }

    // MARK: - Internal Helpers

    func drainEvents() {
        _ = drainEventsCount()
    }

    private func drainEventsWithActivity() -> (Int, Bool) {
        let shouldReset = resetPollBackoff
        resetPollBackoff = false
        return (drainEventsCount(), shouldReset)
    }

    private func drainEventsCount() -> Int {
        guard !isClosed else { return 0 }
        let raw = bridge.pollEvents(handle: handle, afterSequence: eventCursor, maxEvents: 64)
        guard let batch = try? BridgeCodec.decodePolledEvents(raw) else { return 0 }
        eventCursor = batch.nextSequence
        guard !batch.events.isEmpty else { return 0 }
        resetPollBackoff = true
        for event in batch.events {
            updateState(event.state)
            switch event.kind {
            case .downloadProgress(let progress):
                _currentProgress = progress
                progressContinuations.values.forEach { $0.yield(progress) }
            case .updateFailed(let kind, let message, let retryable, _):
                recordError(UpdaterError(kind: kind, message: message, isRetryable: retryable))
            case .updateReady:
                recordError(nil)
            default:
                break
            }
            eventContinuations.values.forEach { $0.yield(event) }
        }
        return batch.events.count
    }

    private func ensureOpen() throws {
        if isClosed {
            throw UpdaterError(
                kind: .stateTransition,
                message: "UniversalUpdater instance has been closed"
            )
        }
    }

    private func syncEnvironment() {
        if let freeBytes = storage.availableStorageBytes() {
            _ = bridge.updateAvailableStorage(handle: handle, availableBytes: freeBytes)
        }
    }

    private func refreshState() {
        if let raw: String = try? BridgeCodec.unwrap(bridge.getState(handle: handle)) {
            updateState(UpdateState.fromWire(raw))
        }
    }

    private func persistAntiReplay() {
        if let json = try? BridgeCodec.unwrapRawDataString(
            bridge.exportAntiReplayState(handle: handle)
        ) {
            antiReplayStore.save(json)
        }
    }

    private func updateState(_ next: UpdateState) {
        guard _currentState != next else { return }
        _currentState = next
        stateContinuations.values.forEach { $0.yield(next) }
    }

    private func recordError(_ error: UpdaterError?) {
        _lastError = error
        errorContinuations.values.forEach { $0.yield(error) }
    }

    private func removeStateContinuation(_ id: UUID) { stateContinuations.removeValue(forKey: id) }
    private func removeProgressContinuation(_ id: UUID) { progressContinuations.removeValue(forKey: id) }
    private func removeEventContinuation(_ id: UUID) { eventContinuations.removeValue(forKey: id) }
    private func removeErrorContinuation(_ id: UUID) { errorContinuations.removeValue(forKey: id) }
}

private extension UInt64 {
    func saturatingMultiplyByTwo() -> UInt64 {
        let (result, overflow) = self.multipliedReportingOverflow(by: 2)
        return overflow ? UInt64.max : result
    }
}
