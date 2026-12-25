import XCTest
@testable import UniversalUpdater
#if canImport(CryptoKit)
import CryptoKit
#endif

final class UniversalUpdaterTests: XCTestCase {

    private func makeTempDir(_ name: String) throws -> URL {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("uu-swift-\(name)-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    func testConfigValidationRejectsInvalidInputs() {
        let validKey = TrustedKey(keyId: "k1", publicKeyHex: String(repeating: "a", count: 64))

        XCTAssertThrowsError(
            try UpdaterConfig(appId: " ", installedVersion: "1.0.0", trustedKeys: [validKey]).validate()
        )
        XCTAssertThrowsError(
            try UpdaterConfig(appId: "com.example.app", installedVersion: "", trustedKeys: [validKey]).validate()
        )
        XCTAssertThrowsError(
            try UpdaterConfig(
                appId: "com.example.app",
                installedVersion: "1.0.0",
                requireSignedManifest: true,
                trustedKeys: []
            ).validate()
        )
        XCTAssertThrowsError(
            try UpdaterConfig(
                appId: "com.example.app",
                installedVersion: "1.0.0",
                trustedKeys: [TrustedKey(keyId: "k1", publicKeyHex: "not-hex")]
            ).validate()
        )
        XCTAssertNoThrow(
            try UpdaterConfig(appId: "com.example.app", installedVersion: "1.0.0", trustedKeys: [validKey]).validate()
        )
    }

    func testUnlinkedUniffiBridgeFailsExplicitlyWithNativeInit() {
        let bridge = UniffiRustUpdaterBridge()
        let raw = bridge.create(configJSON: "{}")
        XCTAssertThrowsError(try BridgeCodec.unwrap(raw, as: Int64.self)) { error in
            let ue = error as? UpdaterError
            XCTAssertEqual(ue?.kind, .nativeInit)
            XCTAssertEqual(ue?.isRetryable, false)
        }
    }

    func testBridgeCodecMapsAll15EventsAndCapsUnverifiedProgress() throws {
        let json = """
        {
          "ok": true,
          "data": {
            "next_sequence": 16,
            "dropped_count": 0,
            "events": [
              {"sequence":1,"session_id":"s1","timestamp":"2026-01-01T00:00:00Z","state":"checking","event_json":"{\\"type\\":\\"update_check_started\\",\\"provider_id\\":\\"github\\",\\"channel\\":\\"stable\\"}"},
              {"sequence":2,"session_id":"s1","timestamp":"2026-01-01T00:00:01Z","state":"update_available","event_json":"{\\"type\\":\\"update_check_completed\\",\\"provider_id\\":\\"github\\",\\"update_available\\":true,\\"from_cache\\":false}"},
              {"sequence":3,"session_id":"s1","timestamp":"2026-01-01T00:00:02Z","state":"update_available","event_json":"{\\"type\\":\\"update_available\\",\\"version\\":\\"2.0.0\\",\\"channel\\":\\"stable\\",\\"mandatory\\":true,\\"manifest_verified\\":true,\\"release_notes\\":\\"Notes\\"}"},
              {"sequence":4,"session_id":"s1","timestamp":"2026-01-01T00:00:03Z","state":"up_to_date","event_json":"{\\"type\\":\\"no_update_available\\",\\"installed_version\\":\\"1.0.0\\",\\"checked_version\\":\\"1.0.0\\",\\"reason\\":\\"up_to_date\\"}"},
              {"sequence":5,"session_id":"s1","timestamp":"2026-01-01T00:00:04Z","state":"update_available","event_json":"{\\"type\\":\\"manifest_verified\\",\\"version\\":\\"2.0.0\\",\\"channel\\":\\"stable\\",\\"manifest_sequence\\":7,\\"key_id\\":\\"k1\\",\\"asset_filename\\":\\"app.dmg\\",\\"asset_size\\":1024}"},
              {"sequence":6,"session_id":"s1","timestamp":"2026-01-01T00:00:05Z","state":"downloading","event_json":"{\\"type\\":\\"download_started\\",\\"download_id\\":\\"d1\\",\\"asset_filename\\":\\"app.dmg\\",\\"expected_size\\":1024,\\"resumed\\":false}"},
              {"sequence":7,"session_id":"s1","timestamp":"2026-01-01T00:00:06Z","state":"downloading","event_json":"{\\"type\\":\\"download_progress\\",\\"progress\\":{\\"download_id\\":\\"d1\\",\\"bytes_downloaded\\":1024,\\"total_bytes\\":1024,\\"status\\":\\"downloading\\",\\"resumed\\":false,\\"attempt\\":1}}"},
              {"sequence":8,"session_id":"s1","timestamp":"2026-01-01T00:00:07Z","state":"download_paused","event_json":"{\\"type\\":\\"download_paused\\",\\"download_id\\":\\"d1\\",\\"bytes_downloaded\\":512}"},
              {"sequence":9,"session_id":"s1","timestamp":"2026-01-01T00:00:08Z","state":"downloading","event_json":"{\\"type\\":\\"download_resumed\\",\\"download_id\\":\\"d1\\",\\"resumed_from_bytes\\":512}"},
              {"sequence":10,"session_id":"s1","timestamp":"2026-01-01T00:00:09Z","state":"downloaded","event_json":"{\\"type\\":\\"download_completed\\",\\"download_id\\":\\"d1\\",\\"size\\":1024,\\"resumed\\":true}"},
              {"sequence":11,"session_id":"s1","timestamp":"2026-01-01T00:00:10Z","state":"verifying","event_json":"{\\"type\\":\\"verification_started\\",\\"version\\":\\"2.0.0\\",\\"asset_filename\\":\\"app.dmg\\"}"},
              {"sequence":12,"session_id":"s1","timestamp":"2026-01-01T00:00:11Z","state":"verified","event_json":"{\\"type\\":\\"verification_completed\\",\\"version\\":\\"2.0.0\\",\\"asset_filename\\":\\"app.dmg\\",\\"size\\":1024,\\"sha256\\":\\"abc\\"}"},
              {"sequence":13,"session_id":"s1","timestamp":"2026-01-01T00:00:12Z","state":"ready_for_installation","event_json":"{\\"type\\":\\"update_ready\\",\\"version\\":\\"2.0.0\\",\\"channel\\":\\"stable\\",\\"asset_filename\\":\\"app.dmg\\",\\"size\\":1024,\\"sha256\\":\\"abc\\",\\"mandatory\\":true}"},
              {"sequence":14,"session_id":"s1","timestamp":"2026-01-01T00:00:13Z","state":"failed","event_json":"{\\"type\\":\\"update_failed\\",\\"kind\\":\\"network\\",\\"message\\":\\"offline\\",\\"retryable\\":true,\\"stage\\":\\"downloading\\"}"},
              {"sequence":15,"session_id":"s1","timestamp":"2026-01-01T00:00:14Z","state":"cancelled","event_json":"{\\"type\\":\\"update_cancelled\\",\\"stage\\":\\"downloading\\",\\"reason\\":\\"user\\"}"}
            ]
          }
        }
        """
        let batch = try BridgeCodec.decodePolledEvents(json)
        XCTAssertEqual(batch.nextSequence, 16)
        XCTAssertEqual(batch.events.count, 15)
        if case .downloadProgress(let progress) = batch.events[6].kind {
            XCTAssertNotNil(progress.percentage)
            XCTAssertLessThan(progress.percentage ?? 100.0, 100.0)
        } else {
            XCTFail("Expected downloadProgress event at index 6")
        }
    }

    func testBridgeCodecRejectsMalformedResponseAndMapsErrors() {
        XCTAssertThrowsError(try BridgeCodec.unwrap("not-json", as: String.self)) { error in
            XCTAssertEqual((error as? UpdaterError)?.kind, .malformedResponse)
        }
        let errEnvelope = #"{"ok":false,"error":{"kind":"integrity","message":"sha mismatch","retryable":false}}"#
        XCTAssertThrowsError(try BridgeCodec.unwrap(errEnvelope, as: String.self)) { error in
            let ue = error as? UpdaterError
            XCTAssertEqual(ue?.kind, .integrity)
            XCTAssertEqual(ue?.isRetryable, false)
        }
    }

    func testIOSAndIPadOSDisableSelfInstallAndDirectDownload() async throws {
        let dir = try makeTempDir("ios_restrictions")
        defer { try? FileManager.default.removeItem(at: dir) }
        let fake = FakeRustBridge()
        let config = UpdaterConfig(
            appId: "com.example.iosapp",
            installedVersion: "1.0.0",
            platform: .ios,
            architecture: .arm64,
            distributionChannel: .appStore,
            trustedKeys: [TrustedKey(keyId: "k1", publicKeyHex: String(repeating: "0", count: 64))],
            eventPollIntervalNanoseconds: 5_000_000_000
        )
        let updater = try UniversalUpdater(
            config: config,
            bridge: fake,
            storageBaseDirectory: dir,
            antiReplayStore: InMemoryAntiReplayStore()
        )
        XCTAssertFalse(updater.capabilities.supportsDirectSelfInstall)
        XCTAssertFalse(updater.capabilities.supportsDownloadToAppStorage)
        XCTAssertTrue(updater.capabilities.supportsStoreRedirect)

        do {
            _ = try await updater.startDownload()
            XCTFail("Expected platformUnsupported on iOS App Store distribution")
        } catch let error as UpdaterError {
            XCTAssertEqual(error.kind, .platformUnsupported)
        }

        let outcome = try await updater.beginInstallation()
        if case .unsupported = outcome {
            // Expected when no storeURL / UIKit runtime is present.
        } else {
            XCTFail("Expected unsupported handoff without storeURL on iOS")
        }
        await updater.close()
    }

    func testMacOSWorkflowCheckDownloadVerifyCancelAndDispose() async throws {
        let dir = try makeTempDir("macos_flow")
        defer { try? FileManager.default.removeItem(at: dir) }
        let storage = try AppleStorage(appId: "com.example.macapp", baseDirectory: dir)
        let payload = Data("verified-macos-dmg-content".utf8)
        let fileURL = storage.downloadsURL.appendingPathComponent("app-macos-arm64.dmg")
        try payload.write(to: fileURL)

        let shaHex: String
        #if canImport(CryptoKit)
        shaHex = SHA256.hash(data: payload).map { String(format: "%02x", $0) }.joined()
        #else
        shaHex = String(repeating: "a", count: 64)
        #endif

        let fake = FakeRustBridge(artifactPath: fileURL.path, artifactSize: UInt64(payload.count), artifactSHA256: shaHex)
        let replayStore = InMemoryAntiReplayStore()
        let config = UpdaterConfig(
            appId: "com.example.macapp",
            installedVersion: "1.0.0",
            platform: .macos,
            architecture: .arm64,
            distributionChannel: .directMacOS,
            trustedKeys: [TrustedKey(keyId: "k1", publicKeyHex: String(repeating: "a", count: 64))],
            eventPollIntervalNanoseconds: 5_000_000_000,
            verifyMacOSCodeSignature: false
        )
        let updater = try UniversalUpdater(
            config: config,
            bridge: fake,
            storageBaseDirectory: dir,
            antiReplayStore: replayStore
        )

        XCTAssertTrue(updater.capabilities.supportsDownloadToAppStorage)
        XCTAssertFalse(updater.capabilities.supportsDirectSelfInstall)
        XCTAssertTrue(updater.capabilities.enforcesGatekeeperAndNotarization)

        let check = try await updater.checkForUpdates()
        XCTAssertTrue(check.updateAvailable)
        XCTAssertEqual(check.availableUpdate?.version, "2.0.0")
        XCTAssertNotNil(replayStore.stored)

        let artifact = try await updater.startDownload()
        XCTAssertEqual(artifact.version, "2.0.0")
        XCTAssertEqual(try await updater.currentState, .readyForInstallation)

        try await updater.pauseDownload()
        XCTAssertEqual(try await updater.currentState, .downloadPaused)

        let cancelled = try await updater.cancelUpdate(reason: "test cancel")
        XCTAssertTrue(cancelled)

        // Storage containment rejects path traversal outside updater root.
        let outsideURL = FileManager.default.temporaryDirectory.appendingPathComponent("outside.dmg")
        XCTAssertFalse(storage.isInsideUpdaterStorage(outsideURL))
        XCTAssertTrue(storage.isInsideUpdaterStorage(fileURL))

        await updater.close()
        await updater.close() // idempotent
        XCTAssertEqual(fake.disposeCalls, 1)
    }
}

private final class InMemoryAntiReplayStore: AntiReplayStore, @unchecked Sendable {
    var stored: String?
    func read() -> String? { stored }
    func save(_ json: String) { stored = json }
}

private final class FakeRustBridge: RustUpdaterBridge, @unchecked Sendable {
    let artifactPath: String
    let artifactSize: UInt64
    let artifactSHA256: String
    private(set) var disposeCalls = 0
    private var state = "idle"

    init(
        artifactPath: String = "/tmp/app.dmg",
        artifactSize: UInt64 = 1024,
        artifactSHA256: String = String(repeating: "a", count: 64)
    ) {
        self.artifactPath = artifactPath
        self.artifactSize = artifactSize
        self.artifactSHA256 = artifactSHA256
    }

    func create(configJSON: String) -> String { #"{"ok":true,"data":1}"# }
    func dispose(handle: Int64) -> String {
        disposeCalls += 1
        return #"{"ok":true,"data":true}"#
    }
    func updateAvailableStorage(handle: Int64, availableBytes: UInt64) -> String { #"{"ok":true,"data":true}"# }
    func setOffline(handle: Int64, offline: Bool) -> String { #"{"ok":true,"data":true}"# }
    func setChannel(handle: Int64, channelWire: String) -> String { #"{"ok":true,"data":true}"# }
    func checkForUpdates(handle: Int64) -> String {
        state = "update_available"
        return """
        {"ok":true,"data":{"session_id":"s1","state":"update_available","update_available":true,"from_cache":false,"available_update":{"session_id":"s1","version":"2.0.0","channel":"stable","mandatory":false,"manifest_verified":true,"release_notes":"Fixes","asset_filename":"app-macos-arm64.dmg","asset_size":\(artifactSize),"from_cache":false,"state":"update_available"}}}
        """
    }
    func checkWithManifest(handle: Int64, manifestJSON: String) -> String { checkForUpdates(handle: handle) }
    func startDownload(handle: Int64) -> String {
        state = "ready_for_installation"
        return """
        {"ok":true,"data":{"session_id":"s1","app_id":"com.example.macapp","version":"2.0.0","channel":"stable","filename":"app-macos-arm64.dmg","path":"\(artifactPath)","size":\(artifactSize),"sha256":"\(artifactSHA256)","manifest_sequence":1,"mandatory":false,"release_notes":"Fixes","verified_at":"2026-01-01T00:00:00Z"}}
        """
    }
    func pauseDownload(handle: Int64) -> String {
        state = "download_paused"
        return #"{"ok":true,"data":true}"#
    }
    func resumeDownload(handle: Int64) -> String { startDownload(handle: handle) }
    func cancelUpdate(handle: Int64, reason: String?) -> String {
        state = "cancelled"
        return #"{"ok":true,"data":true}"#
    }
    func markInstallationPending(handle: Int64, sessionId: String) -> String {
        state = "installation_pending"
        return #"{"ok":true,"data":true}"#
    }
    func markInstallationCompleted(handle: Int64, sessionId: String) -> String {
        state = "completed"
        return #"{"ok":true,"data":true}"#
    }
    func markInstallationFailed(handle: Int64, sessionId: String, reason: String) -> String {
        state = "failed"
        return #"{"ok":true,"data":true}"#
    }
    func recoverSessions(handle: Int64) -> String { #"{"ok":true,"data":[]}"# }
    func cleanupExpiredSessions(handle: Int64) -> String { #"{"ok":true,"data":{"expired_removed":0,"corrupt_removed":0}}"# }
    func getState(handle: Int64) -> String { "{\"ok\":true,\"data\":\"\(state)\"}" }
    func getAvailableUpdate(handle: Int64) -> String { #"{"ok":true,"data":null}"# }
    func getVerifiedArtifact(handle: Int64) -> String { #"{"ok":true,"data":null}"# }
    func exportAntiReplayState(handle: Int64) -> String { #"{"ok":true,"data":{"last_verified_sequence":1}}"# }
    func pollEvents(handle: Int64, afterSequence: UInt64, maxEvents: UInt32) -> String {
        #"{"ok":true,"data":{"next_sequence":0,"dropped_count":0,"events":[]}}"#
    }
}
