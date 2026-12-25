import Foundation

/// Trusted Ed25519 verifying key pinned by the host Apple application.
public struct TrustedKey: Codable, Equatable, Sendable {
    public let keyId: String
    public let publicKeyHex: String

    public init(keyId: String, publicKeyHex: String) {
        self.keyId = keyId
        self.publicKeyHex = publicKeyHex
    }

    enum CodingKeys: String, CodingKey {
        case keyId = "key_id"
        case publicKeyHex = "public_key_hex"
    }
}

/// GitHub Releases provider configuration forwarded to the Rust core.
public struct GitHubProviderConfig: Codable, Equatable, Sendable {
    public let id: String
    public let owner: String
    public let repo: String
    public let apiBaseUrl: String?
    public let accessToken: String?

    public init(
        owner: String,
        repo: String,
        id: String = "github",
        apiBaseUrl: String? = nil,
        accessToken: String? = nil
    ) {
        self.id = id
        self.owner = owner
        self.repo = repo
        self.apiBaseUrl = apiBaseUrl
        self.accessToken = accessToken
    }

    enum CodingKeys: String, CodingKey {
        case id
        case owner
        case repo
        case apiBaseUrl = "api_base_url"
        case accessToken = "access_token"
    }
}

/// Top-level validated configuration used to initialize `UniversalUpdater`.
public struct UpdaterConfig: Sendable {
    public let appId: String
    public let installedVersion: String
    public let platform: UpdaterPlatform
    public let architecture: UpdaterArchitecture
    public let distributionChannel: AppleDistributionChannel
    public let githubProvider: GitHubProviderConfig?
    public let channel: ReleaseChannel
    public let minSupportedVersion: String?
    public let allowDowngrade: Bool
    public let requireSignedManifest: Bool
    public let trustedKeys: [TrustedKey]
    public let maxConcurrentDownloads: Int
    public let maxAssetSizeBytes: UInt64?
    public let sessionTtlSeconds: UInt64
    public let eventQueueCapacity: Int
    public let eventPollIntervalNanoseconds: UInt64
    /// Optional App Store or TestFlight URL opened on iOS/iPadOS handoff.
    public let storeURL: URL?
    /// Require macOS code-signing verification before safe user-authorized handoff.
    public let verifyMacOSCodeSignature: Bool

    public init(
        appId: String,
        installedVersion: String,
        platform: UpdaterPlatform = UpdaterConfig.defaultPlatform(),
        architecture: UpdaterArchitecture = UpdaterConfig.defaultArchitecture(),
        distributionChannel: AppleDistributionChannel = UpdaterConfig.defaultDistributionChannel(),
        githubProvider: GitHubProviderConfig? = nil,
        channel: ReleaseChannel = .stable,
        minSupportedVersion: String? = nil,
        allowDowngrade: Bool = false,
        requireSignedManifest: Bool = true,
        trustedKeys: [TrustedKey] = [],
        maxConcurrentDownloads: Int = 2,
        maxAssetSizeBytes: UInt64? = nil,
        sessionTtlSeconds: UInt64 = 7 * 24 * 60 * 60,
        eventQueueCapacity: Int = 256,
        eventPollIntervalNanoseconds: UInt64 = 100_000_000,
        storeURL: URL? = nil,
        verifyMacOSCodeSignature: Bool = true
    ) {
        self.appId = appId
        self.installedVersion = installedVersion
        self.platform = platform
        self.architecture = architecture
        self.distributionChannel = distributionChannel
        self.githubProvider = githubProvider
        self.channel = channel
        self.minSupportedVersion = minSupportedVersion
        self.allowDowngrade = allowDowngrade
        self.requireSignedManifest = requireSignedManifest
        self.trustedKeys = trustedKeys
        self.maxConcurrentDownloads = maxConcurrentDownloads
        self.maxAssetSizeBytes = maxAssetSizeBytes
        self.sessionTtlSeconds = sessionTtlSeconds
        self.eventQueueCapacity = eventQueueCapacity
        self.eventPollIntervalNanoseconds = eventPollIntervalNanoseconds
        self.storeURL = storeURL
        self.verifyMacOSCodeSignature = verifyMacOSCodeSignature
    }

    /// Validates preconditions before crossing the UniFFI boundary.
    public func validate() throws {
        if appId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            throw UpdaterError(kind: .validation, message: "appId must not be empty")
        }
        if installedVersion.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            throw UpdaterError(kind: .validation, message: "installedVersion must not be empty")
        }
        if maxConcurrentDownloads < 1 {
            throw UpdaterError(
                kind: .validation,
                message: "maxConcurrentDownloads must be at least 1"
            )
        }
        if eventQueueCapacity < 1 {
            throw UpdaterError(
                kind: .validation,
                message: "eventQueueCapacity must be at least 1"
            )
        }
        if requireSignedManifest && trustedKeys.isEmpty {
            throw UpdaterError(
                kind: .validation,
                message: "trustedKeys must not be empty when requireSignedManifest is true"
            )
        }
        let hexSet = CharacterSet(charactersIn: "0123456789abcdefABCDEF")
        for key in trustedKeys {
            let trimmedId = key.keyId.trimmingCharacters(in: .whitespacesAndNewlines)
            let hex = key.publicKeyHex.trimmingCharacters(in: .whitespacesAndNewlines)
            if trimmedId.isEmpty || hex.count != 64 || hex.rangeOfCharacter(from: hexSet.inverted) != nil {
                throw UpdaterError(
                    kind: .validation,
                    message: "each TrustedKey requires a non-empty keyId and 64-character hex Ed25519 key"
                )
            }
        }
    }

    /// Encodes this configuration into the exact JSON schema accepted by Rust `AppleUpdaterConfig`.
    func encodeRustInitJSON(
        downloadDir: String,
        antiReplayJSON: String?,
        availableStorageBytes: UInt64?,
        isOffline: Bool
    ) throws -> String {
        var dict: [String: Any] = [
            "app_id": appId,
            "installed_version": installedVersion,
            "platform": platform.rustWireName,
            "architecture": architecture.rawValue,
            "download_dir": downloadDir,
            "channel": channel.rawValue,
            "allow_downgrade": allowDowngrade,
            "require_signed_manifest": requireSignedManifest,
            "trusted_keys": trustedKeys.map { [
                "key_id": $0.keyId,
                "public_key_hex": $0.publicKeyHex,
            ] },
            "max_concurrent_downloads": maxConcurrentDownloads,
            "session_ttl_seconds": sessionTtlSeconds,
            "event_queue_capacity": eventQueueCapacity,
            "is_offline": isOffline,
        ]
        if let minSupportedVersion {
            dict["min_supported_version"] = minSupportedVersion
        }
        if let maxAssetSizeBytes {
            dict["max_asset_size"] = maxAssetSizeBytes
        }
        if let availableStorageBytes {
            dict["available_storage_bytes"] = availableStorageBytes
        }
        if let githubProvider {
            var gh: [String: Any] = [
                "id": githubProvider.id,
                "owner": githubProvider.owner,
                "repo": githubProvider.repo,
            ]
            if let apiBaseUrl = githubProvider.apiBaseUrl {
                gh["api_base_url"] = apiBaseUrl
            }
            if let accessToken = githubProvider.accessToken {
                gh["access_token"] = accessToken
            }
            dict["github_provider"] = gh
        }
        if let antiReplayJSON,
           let rawData = antiReplayJSON.data(using: .utf8),
           let parsed = try? JSONSerialization.jsonObject(with: rawData) {
            dict["anti_replay"] = parsed
        }
        let data = try JSONSerialization.data(withJSONObject: dict)
        guard let str = String(data: data, encoding: .utf8) else {
            throw UpdaterError(kind: .validation, message: "failed to encode updater configuration JSON")
        }
        return str
    }

    public static func defaultPlatform() -> UpdaterPlatform {
        #if os(macOS)
        return .macos
        #elseif os(iOS)
        if #available(iOS 15.0, *), ProcessInfo.processInfo.isiOSAppOnMac {
            return .ipados
        }
        return .ios
        #else
        return .macos
        #endif
    }

    public static func defaultArchitecture() -> UpdaterArchitecture {
        #if arch(arm64)
        return .arm64
        #elseif arch(x86_64)
        return .x86_64
        #else
        return .universal
        #endif
    }

    public static func defaultDistributionChannel() -> AppleDistributionChannel {
        #if os(macOS)
        return .directMacOS
        #else
        return .appStore
        #endif
    }
}
