import Foundation

/// Explicit 14-state update lifecycle mirrored 1:1 from Rust `UpdateState`.
public enum UpdateState: String, Codable, Sendable, CaseIterable {
    case idle = "idle"
    case checking = "checking"
    case updateAvailable = "update_available"
    case upToDate = "up_to_date"
    case downloading = "downloading"
    case downloadPaused = "download_paused"
    case downloaded = "downloaded"
    case verifying = "verifying"
    case verified = "verified"
    case readyForInstallation = "ready_for_installation"
    case installationPending = "installation_pending"
    case completed = "completed"
    case failed = "failed"
    case cancelled = "cancelled"

    public var isBusy: Bool {
        self == .checking || self == .downloading || self == .verifying
    }

    public var isTerminal: Bool {
        self == .upToDate || self == .completed || self == .failed || self == .cancelled
    }

    public static func fromWire(_ raw: String?) -> UpdateState {
        guard let raw else { return .idle }
        return UpdateState(rawValue: raw.lowercased()) ?? .idle
    }
}

/// Download status mirrored 1:1 from the Rust Phase 2 download engine.
public enum DownloadStatus: String, Codable, Sendable, CaseIterable {
    case queued = "queued"
    case downloading = "downloading"
    case paused = "paused"
    case retrying = "retrying"
    case verifying = "verifying"
    case verified = "verified"
    case failed = "failed"
    case cancelled = "cancelled"

    public static func fromWire(_ raw: String?) -> DownloadStatus {
        guard let raw else { return .queued }
        return DownloadStatus(rawValue: raw.lowercased()) ?? .queued
    }
}

/// Release channel supported by UniversalUpdater.
public enum ReleaseChannel: String, Codable, Sendable, CaseIterable {
    case stable = "stable"
    case prerelease = "prerelease"
}

/// Supported Apple platforms (explicitly distinguishing iOS, iPadOS, and macOS).
public enum UpdaterPlatform: String, Codable, Sendable, CaseIterable {
    case ios = "ios"
    case ipados = "ipados"
    case macos = "macos"

    /// Wire platform identifier forwarded to `universal-updater-core`
    /// (`ipados` shares iOS asset/distribution semantics).
    public var rustWireName: String {
        switch self {
        case .ios, .ipados: return "ios"
        case .macos: return "macos"
        }
    }
}

/// Supported Apple CPU architectures.
public enum UpdaterArchitecture: String, Codable, Sendable, CaseIterable {
    case arm64 = "arm64"
    case x86_64 = "x86_64"
    case universal = "universal"
}

/// Distribution mechanism controlling legal update handoff behavior on Apple platforms.
public enum AppleDistributionChannel: String, Codable, Sendable, CaseIterable {
    case appStore = "app_store"
    case testFlight = "test_flight"
    case enterprise = "enterprise"
    case directMacOS = "direct_macos"
}

/// Structured error classifications mapped 1:1 from Rust `ErrorKind` plus
/// Apple platform / FFI boundary conditions.
public enum UpdaterErrorKind: String, Codable, Sendable, CaseIterable {
    case validation = "validation"
    case security = "security"
    case network = "network"
    case timeout = "timeout"
    case rateLimit = "rate_limit"
    case server = "server"
    case client = "client"
    case notFound = "not_found"
    case unexpectedContent = "unexpected_content"
    case integrity = "integrity"
    case insufficientStorage = "insufficient_storage"
    case storage = "storage"
    case persistence = "persistence"
    case recovery = "recovery"
    case concurrency = "concurrency"
    case paused = "paused"
    case cancelled = "cancelled"
    case stateTransition = "state_transition"
    case noCompatibleAsset = "no_compatible_asset"
    case nativeInit = "native_init"
    case handoffRejected = "handoff_rejected"
    case platformUnsupported = "platform_unsupported"
    case malformedResponse = "malformed_response"
    case unknown = "unknown"

    public static func fromWire(_ raw: String?) -> UpdaterErrorKind {
        guard let raw else { return .unknown }
        return UpdaterErrorKind(rawValue: raw.lowercased()) ?? .unknown
    }
}

/// Typed Swift error surfaced across the UniversalUpdater Apple SDK.
public struct UpdaterError: Error, LocalizedError, Equatable, Sendable {
    public let kind: UpdaterErrorKind
    public let message: String
    public let isRetryable: Bool

    public init(kind: UpdaterErrorKind, message: String, isRetryable: Bool = false) {
        self.kind = kind
        self.message = message
        self.isRetryable = isRetryable
    }

    public var errorDescription: String? {
        message
    }
}

/// Throttled download progress snapshot.
/// `percentage` stays strictly below `100.0` until `status == .verified`.
public struct DownloadProgress: Codable, Equatable, Sendable {
    public let downloadId: String
    public let bytesDownloaded: UInt64
    public let totalBytes: UInt64?
    public let percentage: Double?
    public let speedBytesPerSec: UInt64?
    public let etaSeconds: UInt64?
    public let status: DownloadStatus
    public let resumed: Bool
    public let attempt: UInt32

    public init(
        downloadId: String,
        bytesDownloaded: UInt64,
        totalBytes: UInt64? = nil,
        percentage: Double? = nil,
        speedBytesPerSec: UInt64? = nil,
        etaSeconds: UInt64? = nil,
        status: DownloadStatus,
        resumed: Bool = false,
        attempt: UInt32 = 1
    ) {
        self.downloadId = downloadId
        self.bytesDownloaded = bytesDownloaded
        self.totalBytes = totalBytes
        self.percentage = percentage
        self.speedBytesPerSec = speedBytesPerSec
        self.etaSeconds = etaSeconds
        self.status = status
        self.resumed = resumed
        self.attempt = attempt
    }
}

/// Eligible update candidate metadata reported by Rust.
public struct AvailableUpdate: Codable, Equatable, Sendable {
    public let sessionId: String
    public let version: String
    public let channel: ReleaseChannel
    public let mandatory: Bool
    public let manifestVerified: Bool
    public let releaseNotes: String?
    public let assetFilename: String?
    public let assetSize: UInt64?
    public let fromCache: Bool
    public let state: UpdateState

    enum CodingKeys: String, CodingKey {
        case sessionId = "session_id"
        case version
        case channel
        case mandatory
        case manifestVerified = "manifest_verified"
        case releaseNotes = "release_notes"
        case assetFilename = "asset_filename"
        case assetSize = "asset_size"
        case fromCache = "from_cache"
        case state
    }
}

/// Result returned from update checks.
public struct CheckResult: Codable, Equatable, Sendable {
    public let sessionId: String
    public let state: UpdateState
    public let updateAvailable: Bool
    public let fromCache: Bool
    public let availableUpdate: AvailableUpdate?

    enum CodingKeys: String, CodingKey {
        case sessionId = "session_id"
        case state
        case updateAvailable = "update_available"
        case fromCache = "from_cache"
        case availableUpdate = "available_update"
    }
}

/// Verified update artifact exposed strictly after SHA-256 and manifest verification pass.
public struct VerifiedArtifact: Codable, Equatable, Sendable {
    public let sessionId: String
    public let appId: String
    public let version: String
    public let channel: ReleaseChannel
    public let filename: String
    public let path: String
    public let size: UInt64
    public let sha256: String
    public let manifestSequence: UInt64
    public let mandatory: Bool
    public let releaseNotes: String?
    public let verifiedAt: String

    enum CodingKeys: String, CodingKey {
        case sessionId = "session_id"
        case appId = "app_id"
        case version
        case channel
        case filename
        case path
        case size
        case sha256
        case manifestSequence = "manifest_sequence"
        case mandatory
        case releaseNotes = "release_notes"
        case verifiedAt = "verified_at"
    }
}

/// Recovery result for a persisted session loaded on startup.
public struct RecoveryOutcome: Codable, Equatable, Sendable {
    public let sessionId: String
    public let restoredState: UpdateState
    public let verifiedArtifact: VerifiedArtifact?
    public let discarded: Bool
    public let reason: String

    enum CodingKeys: String, CodingKey {
        case sessionId = "session_id"
        case restoredState = "restored_state"
        case verifiedArtifact = "verified_artifact"
        case discarded
        case reason
    }
}

/// Summary of expired and corrupt persisted sessions removed.
public struct CleanupReport: Codable, Equatable, Sendable {
    public let expiredRemoved: Int
    public let corruptRemoved: Int

    enum CodingKeys: String, CodingKey {
        case expiredRemoved = "expired_removed"
        case corruptRemoved = "corrupt_removed"
    }
}

/// Batch of polled ordered events strictly newer than the requested cursor.
public struct PolledEventsBatch: Sendable {
    public let nextSequence: UInt64
    public let droppedCount: UInt64
    public let events: [UpdaterEvent]

    public init(nextSequence: UInt64, droppedCount: UInt64, events: [UpdaterEvent]) {
        self.nextSequence = nextSequence
        self.droppedCount = droppedCount
        self.events = events
    }
}

/// Honest per-platform capability description.
public struct PlatformCapabilities: Equatable, Sendable {
    public let platform: UpdaterPlatform
    public let distributionChannel: AppleDistributionChannel
    public let supportsDownloadToAppStorage: Bool
    public let supportsDirectSelfInstall: Bool
    public let supportsStoreRedirect: Bool
    public let supportsVerifiedArtifactReveal: Bool
    public let requiresUserAuthorization: Bool
    public let enforcesGatekeeperAndNotarization: Bool
    public let notes: String

    public init(
        platform: UpdaterPlatform,
        distributionChannel: AppleDistributionChannel,
        supportsDownloadToAppStorage: Bool,
        supportsDirectSelfInstall: Bool,
        supportsStoreRedirect: Bool,
        supportsVerifiedArtifactReveal: Bool,
        requiresUserAuthorization: Bool,
        enforcesGatekeeperAndNotarization: Bool,
        notes: String
    ) {
        self.platform = platform
        self.distributionChannel = distributionChannel
        self.supportsDownloadToAppStorage = supportsDownloadToAppStorage
        self.supportsDirectSelfInstall = supportsDirectSelfInstall
        self.supportsStoreRedirect = supportsStoreRedirect
        self.supportsVerifiedArtifactReveal = supportsVerifiedArtifactReveal
        self.requiresUserAuthorization = requiresUserAuthorization
        self.enforcesGatekeeperAndNotarization = enforcesGatekeeperAndNotarization
        self.notes = notes
    }
}

/// Outcome returned from platform-specific installation/distribution handoff.
public enum InstallOutcome: Equatable, Sendable {
    case openedStore(sessionId: String, url: URL)
    case revealedInFinder(sessionId: String, path: String)
    case openedWithUserConsent(sessionId: String, path: String)
    case pendingUserAction(sessionId: String, details: String)
    case success(sessionId: String)
    case cancelled(sessionId: String, reason: String)
    case failure(sessionId: String, reason: String)
    case unsupported(sessionId: String, reason: String, storeURL: URL?)
}

/// Ordered event envelope carrying one of all 15 Rust `OrchestratorEvent` cases.
public struct UpdaterEvent: Equatable, Sendable {
    public let sequence: UInt64
    public let sessionId: String?
    public let timestamp: String
    public let state: UpdateState
    public let kind: UpdaterEventKind

    public init(
        sequence: UInt64,
        sessionId: String?,
        timestamp: String,
        state: UpdateState,
        kind: UpdaterEventKind
    ) {
        self.sequence = sequence
        self.sessionId = sessionId
        self.timestamp = timestamp
        self.state = state
        self.kind = kind
    }
}

/// All 15 lifecycle event payloads mirrored 1:1 from Rust `OrchestratorEvent`.
public enum UpdaterEventKind: Equatable, Sendable {
    case updateCheckStarted(providerId: String, channel: ReleaseChannel)
    case updateCheckCompleted(providerId: String, updateAvailable: Bool, fromCache: Bool)
    case updateAvailable(
        version: String,
        channel: ReleaseChannel,
        mandatory: Bool,
        manifestVerified: Bool,
        releaseNotes: String?
    )
    case noUpdateAvailable(installedVersion: String, checkedVersion: String?, reason: String)
    case manifestVerified(
        version: String,
        channel: ReleaseChannel,
        manifestSequence: UInt64,
        keyId: String,
        assetFilename: String,
        assetSize: UInt64
    )
    case downloadStarted(
        downloadId: String,
        assetFilename: String,
        expectedSize: UInt64?,
        resumed: Bool
    )
    case downloadProgress(DownloadProgress)
    case downloadPaused(downloadId: String?, bytesDownloaded: UInt64?)
    case downloadResumed(downloadId: String, resumedFromBytes: UInt64)
    case downloadCompleted(downloadId: String, size: UInt64, resumed: Bool)
    case verificationStarted(version: String, assetFilename: String)
    case verificationCompleted(version: String, assetFilename: String, size: UInt64, sha256: String)
    case updateReady(
        version: String,
        channel: ReleaseChannel,
        assetFilename: String,
        size: UInt64,
        sha256: String,
        mandatory: Bool
    )
    case updateFailed(kind: UpdaterErrorKind, message: String, isRetryable: Bool, stage: UpdateState)
    case updateCancelled(stage: UpdateState, reason: String?)
}
