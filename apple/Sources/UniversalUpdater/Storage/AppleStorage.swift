import Foundation
#if canImport(Security)
import Security
#endif

/// Abstraction for secure persistence of Rust `AntiReplayState` JSON.
public protocol AntiReplayStore: Sendable {
    func read() -> String?
    func save(_ json: String)
}

/// Keychain-backed anti-replay persistence on Apple platforms.
public final class KeychainAntiReplayStore: AntiReplayStore, @unchecked Sendable {
    private let service: String
    private let account: String

    public init(service: String, account: String = "anti_replay_state") {
        self.service = service
        self.account = account
    }

    public func read() -> String? {
        #if canImport(Security)
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        guard status == errSecSuccess, let data = item as? Data else {
            return nil
        }
        return String(data: data, encoding: .utf8)
        #else
        return nil
        #endif
    }

    public func save(_ json: String) {
        #if canImport(Security)
        guard let data = json.data(using: .utf8) else { return }
        let baseQuery: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        let attributes: [String: Any] = [
            kSecValueData as String: data,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]
        let status = SecItemUpdate(baseQuery as CFDictionary, attributes as CFDictionary)
        if status == errSecItemNotFound {
            var addQuery = baseQuery
            addQuery[kSecValueData as String] = data
            addQuery[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            SecItemAdd(addQuery as CFDictionary, nil)
        }
        #endif
    }
}

/// Manages app-private updater directories, backup exclusion, free-space
/// queries, and strict path-containment validation before platform handoff.
public final class AppleStorage: @unchecked Sendable {
    public let rootURL: URL
    public let downloadsURL: URL
    public let verifiedURL: URL

    private let fileManager: FileManager

    public init(appId: String, baseDirectory: URL? = nil, fileManager: FileManager = .default) throws {
        guard !appId.isEmpty,
              appId.utf8.count <= 128,
              appId == appId.trimmingCharacters(in: .whitespacesAndNewlines),
              !appId.contains("/"),
              !appId.contains("\\"),
              !appId.contains(".."),
              !appId.unicodeScalars.contains(where: {
                  $0.value < 0x20 || $0.value == 0x7F ||
                  $0.value == 0x061C || $0.value == 0x200E || $0.value == 0x200F ||
                  (0x202A...0x202E).contains($0.value) ||
                  (0x2066...0x2069).contains($0.value)
              }) else {
            throw UpdaterError(
                kind: .security,
                message: "invalid appId for AppleStorage directory path"
            )
        }
        self.fileManager = fileManager
        let base: URL
        if let baseDirectory {
            base = baseDirectory
        } else {
            let appSupport = try fileManager.url(
                for: .applicationSupportDirectory,
                in: .userDomainMask,
                appropriateFor: nil,
                create: true
            )
            base = appSupport.appendingPathComponent(appId, isDirectory: true)
        }
        self.rootURL = base.appendingPathComponent("UniversalUpdater", isDirectory: true)
        self.downloadsURL = rootURL.appendingPathComponent("downloads", isDirectory: true)
        self.verifiedURL = rootURL.appendingPathComponent("verified", isDirectory: true)

        try ensureDirectory(rootURL)
        try ensureDirectory(downloadsURL)
        try ensureDirectory(verifiedURL)
    }

    private func ensureDirectory(_ url: URL) throws {
        if !fileManager.fileExists(atPath: url.path) {
            try fileManager.createDirectory(at: url, withIntermediateDirectories: true)
        }
        var mutableURL = url
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? mutableURL.setResourceValues(values)
        #if os(iOS)
        try? fileManager.setAttributes(
            [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication],
            ofItemAtPath: url.path
        )
        #endif
    }

    /// Queries available free bytes on the volume backing `downloadsURL`.
    public func availableStorageBytes() -> UInt64? {
        #if os(iOS) || os(macOS)
        let values = try? downloadsURL.resourceValues(
            forKeys: [.volumeAvailableCapacityForImportantUsageKey, .volumeAvailableCapacityKey]
        )
        if let important = values?.volumeAvailableCapacityForImportantUsage, important > 0 {
            return UInt64(important)
        }
        if let standard = values?.volumeAvailableCapacity, standard > 0 {
            return UInt64(standard)
        }
        return nil
        #else
        return nil
        #endif
    }

    /// Returns `true` strictly when `candidate` resolves inside `rootURL`
    /// after resolving symlinks and relative segments.
    public func isInsideUpdaterStorage(_ candidate: URL) -> Bool {
        let canonicalRoot = rootURL.resolvingSymlinksInPath().standardizedFileURL.path
        let canonicalTarget = candidate.resolvingSymlinksInPath().standardizedFileURL.path
        if canonicalTarget == canonicalRoot {
            return true
        }
        return canonicalTarget.hasPrefix(canonicalRoot.hasSuffix("/") ? canonicalRoot : canonicalRoot + "/")
    }
}
