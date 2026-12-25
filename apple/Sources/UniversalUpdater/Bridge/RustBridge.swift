import Foundation

/// Protocol isolating raw Rust UniFFI JSON-envelope calls for safe unit testing.
public protocol RustUpdaterBridge: Sendable {
    func create(configJSON: String) -> String
    func dispose(handle: Int64) -> String
    func updateAvailableStorage(handle: Int64, availableBytes: UInt64) -> String
    func setOffline(handle: Int64, offline: Bool) -> String
    func setChannel(handle: Int64, channelWire: String) -> String
    func checkForUpdates(handle: Int64) -> String
    func checkWithManifest(handle: Int64, manifestJSON: String) -> String
    func startDownload(handle: Int64) -> String
    func pauseDownload(handle: Int64) -> String
    func resumeDownload(handle: Int64) -> String
    func cancelUpdate(handle: Int64, reason: String?) -> String
    func markInstallationPending(handle: Int64, sessionId: String) -> String
    func markInstallationCompleted(handle: Int64, sessionId: String) -> String
    func markInstallationFailed(handle: Int64, sessionId: String, reason: String) -> String
    func recoverSessions(handle: Int64) -> String
    func cleanupExpiredSessions(handle: Int64) -> String
    func getState(handle: Int64) -> String
    func getAvailableUpdate(handle: Int64) -> String
    func getVerifiedArtifact(handle: Int64) -> String
    func exportAntiReplayState(handle: Int64) -> String
    func pollEvents(handle: Int64, afterSequence: UInt64, maxEvents: UInt32) -> String
}

/// UniFFI production bridge backed by `UniversalUpdaterCore.xcframework`.
///
/// Never simulates Rust update logic in Swift: if the compiled XCFramework
/// bindings are not linked, every call throws `UpdaterError.nativeInit`.
public final class UniffiRustUpdaterBridge: RustUpdaterBridge {
    private let underlying: RustUpdaterBridge?

    public init(underlying: RustUpdaterBridge? = nil) {
        self.underlying = underlying
    }

    private func requireUnderlying() -> Result<RustUpdaterBridge, String> {
        guard let underlying else {
            let errJSON = #"{"ok":false,"error":{"kind":"native_init","message":"UniversalUpdaterCore.xcframework bindings are not linked. Build them on macOS via scripts/build-apple-xcframework.sh and pass the generated UniFFI bridge.","retryable":false}}"#
            return .failure(errJSON)
        }
        return .success(underlying)
    }

    public func create(configJSON: String) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.create(configJSON: configJSON)
        case .failure(let err): return err
        }
    }

    public func dispose(handle: Int64) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.dispose(handle: handle)
        case .failure(let err): return err
        }
    }

    public func updateAvailableStorage(handle: Int64, availableBytes: UInt64) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.updateAvailableStorage(handle: handle, availableBytes: availableBytes)
        case .failure(let err): return err
        }
    }

    public func setOffline(handle: Int64, offline: Bool) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.setOffline(handle: handle, offline: offline)
        case .failure(let err): return err
        }
    }

    public func setChannel(handle: Int64, channelWire: String) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.setChannel(handle: handle, channelWire: channelWire)
        case .failure(let err): return err
        }
    }

    public func checkForUpdates(handle: Int64) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.checkForUpdates(handle: handle)
        case .failure(let err): return err
        }
    }

    public func checkWithManifest(handle: Int64, manifestJSON: String) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.checkWithManifest(handle: handle, manifestJSON: manifestJSON)
        case .failure(let err): return err
        }
    }

    public func startDownload(handle: Int64) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.startDownload(handle: handle)
        case .failure(let err): return err
        }
    }

    public func pauseDownload(handle: Int64) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.pauseDownload(handle: handle)
        case .failure(let err): return err
        }
    }

    public func resumeDownload(handle: Int64) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.resumeDownload(handle: handle)
        case .failure(let err): return err
        }
    }

    public func cancelUpdate(handle: Int64, reason: String?) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.cancelUpdate(handle: handle, reason: reason)
        case .failure(let err): return err
        }
    }

    public func markInstallationPending(handle: Int64, sessionId: String) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.markInstallationPending(handle: handle, sessionId: sessionId)
        case .failure(let err): return err
        }
    }

    public func markInstallationCompleted(handle: Int64, sessionId: String) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.markInstallationCompleted(handle: handle, sessionId: sessionId)
        case .failure(let err): return err
        }
    }

    public func markInstallationFailed(handle: Int64, sessionId: String, reason: String) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.markInstallationFailed(handle: handle, sessionId: sessionId, reason: reason)
        case .failure(let err): return err
        }
    }

    public func recoverSessions(handle: Int64) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.recoverSessions(handle: handle)
        case .failure(let err): return err
        }
    }

    public func cleanupExpiredSessions(handle: Int64) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.cleanupExpiredSessions(handle: handle)
        case .failure(let err): return err
        }
    }

    public func getState(handle: Int64) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.getState(handle: handle)
        case .failure(let err): return err
        }
    }

    public func getAvailableUpdate(handle: Int64) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.getAvailableUpdate(handle: handle)
        case .failure(let err): return err
        }
    }

    public func getVerifiedArtifact(handle: Int64) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.getVerifiedArtifact(handle: handle)
        case .failure(let err): return err
        }
    }

    public func exportAntiReplayState(handle: Int64) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.exportAntiReplayState(handle: handle)
        case .failure(let err): return err
        }
    }

    public func pollEvents(handle: Int64, afterSequence: UInt64, maxEvents: UInt32) -> String {
        switch requireUnderlying() {
        case .success(let b): return b.pollEvents(handle: handle, afterSequence: afterSequence, maxEvents: maxEvents)
        case .failure(let err): return err
        }
    }
}

/// Strict defensive decoder for `AppleEnvelope<T>` JSON payloads crossing the FFI boundary.
public enum BridgeCodec {
    private static let decoder = JSONDecoder()

    private struct Envelope<T: Decodable>: Decodable {
        let ok: Bool
        let data: T?
        let error: ErrorDTO?
    }

    private struct ErrorDTO: Decodable {
        let kind: String
        let message: String
        let retryable: Bool?
    }

    private struct PolledEventsDTO: Decodable {
        let nextSequence: UInt64
        let droppedCount: UInt64
        let events: [EventEnvelopeDTO]

        enum CodingKeys: String, CodingKey {
            case nextSequence = "next_sequence"
            case droppedCount = "dropped_count"
            case events
        }
    }

    private struct EventEnvelopeDTO: Decodable {
        let sequence: UInt64
        let sessionId: String?
        let timestamp: String
        let state: String
        let eventJSON: String

        enum CodingKeys: String, CodingKey {
            case sequence
            case sessionId = "session_id"
            case timestamp
            case state
            case eventJSON = "event_json"
        }
    }

    public static func unwrap<T: Decodable>(_ rawJSON: String, as type: T.Type = T.self) throws -> T {
        guard let data = rawJSON.data(using: .utf8) else {
            throw UpdaterError(kind: .malformedResponse, message: "native response was not valid UTF-8")
        }
        let env: Envelope<T>
        do {
            env = try decoder.decode(Envelope<T>.self, from: data)
        } catch {
            throw UpdaterError(
                kind: .malformedResponse,
                message: "failed to decode native response envelope: \(error.localizedDescription)"
            )
        }
        if !env.ok {
            let err = env.error
            throw UpdaterError(
                kind: UpdaterErrorKind.fromWire(err?.kind),
                message: err?.message ?? "unknown native error",
                isRetryable: err?.retryable ?? false
            )
        }
        guard let payload = env.data else {
            throw UpdaterError(kind: .malformedResponse, message: "native response omitted expected data")
        }
        return payload
    }

    public static func unwrapOptional<T: Decodable>(_ rawJSON: String, as type: T.Type = T.self) throws -> T? {
        guard let data = rawJSON.data(using: .utf8) else {
            throw UpdaterError(kind: .malformedResponse, message: "native response was not valid UTF-8")
        }
        let env: Envelope<T?>
        do {
            env = try decoder.decode(Envelope<T?>.self, from: data)
        } catch {
            throw UpdaterError(
                kind: .malformedResponse,
                message: "failed to decode optional native response: \(error.localizedDescription)"
            )
        }
        if !env.ok {
            let err = env.error
            throw UpdaterError(
                kind: UpdaterErrorKind.fromWire(err?.kind),
                message: err?.message ?? "unknown native error",
                isRetryable: err?.retryable ?? false
            )
        }
        return env.data ?? nil
    }

    public static func unwrapRawDataString(_ rawJSON: String) throws -> String? {
        guard let data = rawJSON.data(using: .utf8),
              let root = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw UpdaterError(kind: .malformedResponse, message: "malformed JSON envelope")
        }
        guard (root["ok"] as? Bool) == true else {
            let err = root["error"] as? [String: Any]
            throw UpdaterError(
                kind: UpdaterErrorKind.fromWire(err?["kind"] as? String),
                message: (err?["message"] as? String) ?? "unknown native error",
                isRetryable: (err?["retryable"] as? Bool) ?? false
            )
        }
        guard let payload = root["data"], !(payload is NSNull) else {
            return nil
        }
        let encoded = try JSONSerialization.data(withJSONObject: payload)
        return String(data: encoded, encoding: .utf8)
    }

    public static func decodePolledEvents(_ rawJSON: String) throws -> PolledEventsBatch {
        let dto = try unwrap(rawJSON, as: PolledEventsDTO.self)
        let mapped = dto.events.compactMap(mapEventEnvelope)
        return PolledEventsBatch(
            nextSequence: dto.nextSequence,
            droppedCount: dto.droppedCount,
            events: mapped
        )
    }

    private static func mapEventEnvelope(_ env: EventEnvelopeDTO) -> UpdaterEvent? {
        guard let payloadData = env.eventJSON.data(using: .utf8),
              let obj = (try? JSONSerialization.jsonObject(with: payloadData)) as? [String: Any],
              let type = obj["type"] as? String else {
            return nil
        }
        let state = UpdateState.fromWire(env.state)
        let kind: UpdaterEventKind?
        switch type {
        case "update_check_started":
            kind = .updateCheckStarted(
                providerId: (obj["provider_id"] as? String) ?? "unknown",
                channel: ReleaseChannel(rawValue: (obj["channel"] as? String) ?? "stable") ?? .stable
            )
        case "update_check_completed":
            kind = .updateCheckCompleted(
                providerId: (obj["provider_id"] as? String) ?? "unknown",
                updateAvailable: (obj["update_available"] as? Bool) ?? false,
                fromCache: (obj["from_cache"] as? Bool) ?? false
            )
        case "update_available":
            kind = .updateAvailable(
                version: (obj["version"] as? String) ?? "",
                channel: ReleaseChannel(rawValue: (obj["channel"] as? String) ?? "stable") ?? .stable,
                mandatory: (obj["mandatory"] as? Bool) ?? false,
                manifestVerified: (obj["manifest_verified"] as? Bool) ?? false,
                releaseNotes: obj["release_notes"] as? String
            )
        case "no_update_available":
            kind = .noUpdateAvailable(
                installedVersion: (obj["installed_version"] as? String) ?? "",
                checkedVersion: obj["checked_version"] as? String,
                reason: (obj["reason"] as? String) ?? "up_to_date"
            )
        case "manifest_verified":
            kind = .manifestVerified(
                version: (obj["version"] as? String) ?? "",
                channel: ReleaseChannel(rawValue: (obj["channel"] as? String) ?? "stable") ?? .stable,
                manifestSequence: uint64(obj["manifest_sequence"]) ?? 0,
                keyId: (obj["key_id"] as? String) ?? "",
                assetFilename: (obj["asset_filename"] as? String) ?? "",
                assetSize: uint64(obj["asset_size"]) ?? 0
            )
        case "download_started":
            kind = .downloadStarted(
                downloadId: (obj["download_id"] as? String) ?? "",
                assetFilename: (obj["asset_filename"] as? String) ?? "",
                expectedSize: uint64(obj["expected_size"]),
                resumed: (obj["resumed"] as? Bool) ?? false
            )
        case "download_progress":
            guard let p = obj["progress"] as? [String: Any] else { return nil }
            let status = DownloadStatus.fromWire(p["status"] as? String)
            let downloaded = uint64(p["bytes_downloaded"]) ?? 0
            let total = uint64(p["total_bytes"])
            let rawPct = (p["percentage"] as? NSNumber)?.doubleValue
            let pct: Double?
            if status == .verified {
                pct = 100.0
            } else if let rawPct {
                pct = min(max(rawPct, 0.0), 99.9)
            } else if let total, total > 0 {
                pct = min(max((Double(downloaded) / Double(total)) * 100.0, 0.0), 99.9)
            } else {
                pct = nil
            }
            kind = .downloadProgress(
                DownloadProgress(
                    downloadId: (p["download_id"] as? String) ?? "",
                    bytesDownloaded: downloaded,
                    totalBytes: total,
                    percentage: pct,
                    speedBytesPerSec: uint64(p["speed_bytes_per_sec"]),
                    etaSeconds: uint64(p["eta_seconds"]),
                    status: status,
                    resumed: (p["resumed"] as? Bool) ?? false,
                    attempt: UInt32(uint64(p["attempt"]) ?? 1)
                )
            )
        case "download_paused":
            kind = .downloadPaused(
                downloadId: obj["download_id"] as? String,
                bytesDownloaded: uint64(obj["bytes_downloaded"])
            )
        case "download_resumed":
            kind = .downloadResumed(
                downloadId: (obj["download_id"] as? String) ?? "",
                resumedFromBytes: uint64(obj["resumed_from_bytes"]) ?? 0
            )
        case "download_completed":
            kind = .downloadCompleted(
                downloadId: (obj["download_id"] as? String) ?? "",
                size: uint64(obj["size"]) ?? 0,
                resumed: (obj["resumed"] as? Bool) ?? false
            )
        case "verification_started":
            kind = .verificationStarted(
                version: (obj["version"] as? String) ?? "",
                assetFilename: (obj["asset_filename"] as? String) ?? ""
            )
        case "verification_completed":
            kind = .verificationCompleted(
                version: (obj["version"] as? String) ?? "",
                assetFilename: (obj["asset_filename"] as? String) ?? "",
                size: uint64(obj["size"]) ?? 0,
                sha256: (obj["sha256"] as? String) ?? ""
            )
        case "update_ready":
            kind = .updateReady(
                version: (obj["version"] as? String) ?? "",
                channel: ReleaseChannel(rawValue: (obj["channel"] as? String) ?? "stable") ?? .stable,
                assetFilename: (obj["asset_filename"] as? String) ?? "",
                size: uint64(obj["size"]) ?? 0,
                sha256: (obj["sha256"] as? String) ?? "",
                mandatory: (obj["mandatory"] as? Bool) ?? false
            )
        case "update_failed":
            kind = .updateFailed(
                kind: UpdaterErrorKind.fromWire(obj["kind"] as? String),
                message: (obj["message"] as? String) ?? "update failed",
                isRetryable: (obj["retryable"] as? Bool) ?? false,
                stage: UpdateState.fromWire(obj["stage"] as? String)
            )
        case "update_cancelled":
            kind = .updateCancelled(
                stage: UpdateState.fromWire(obj["stage"] as? String),
                reason: obj["reason"] as? String
            )
        default:
            kind = nil
        }
        guard let kind else { return nil }
        return UpdaterEvent(
            sequence: env.sequence,
            sessionId: env.sessionId,
            timestamp: env.timestamp,
            state: state,
            kind: kind
        )
    }

    private static func uint64(_ raw: Any?) -> UInt64? {
        if let v = raw as? UInt64 { return v }
        if let v = raw as? Int, v >= 0 { return UInt64(v) }
        if let n = raw as? NSNumber {
            let v = n.int64Value
            return v >= 0 ? UInt64(v) : nil
        }
        return nil
    }
}
