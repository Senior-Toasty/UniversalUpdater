import Foundation
#if canImport(CryptoKit)
import CryptoKit
#endif
#if canImport(Security) && os(macOS)
import Security
#endif
#if canImport(UIKit)
import UIKit
#endif
#if canImport(AppKit)
import AppKit
#endif

/// Platform-specific capability reporting and safe distribution handoffs for
/// iOS, iPadOS, and macOS.
///
/// Security & App Store compliance invariants:
/// - **iOS / iPadOS**: Never attempts self-replacement, IPA installation, private
///   APIs, or App Store bypass. Handoffs redirect the user to the App Store or
///   TestFlight URL when configured.
/// - **macOS**: Never executes downloaded installers automatically, never strips
///   quarantine flags, and never bypasses Gatekeeper or code signing. Validates
///   containment, size, SHA-256, and (read-only) code signature before revealing
///   or opening with explicit user authorization.
public final class ApplePlatformAdapter: Sendable {
    public let platform: UpdaterPlatform
    public let distributionChannel: AppleDistributionChannel
    public let storeURL: URL?
    public let verifyMacOSCodeSignature: Bool

    public init(
        platform: UpdaterPlatform,
        distributionChannel: AppleDistributionChannel,
        storeURL: URL? = nil,
        verifyMacOSCodeSignature: Bool = true
    ) {
        self.platform = platform
        self.distributionChannel = distributionChannel
        self.storeURL = storeURL
        self.verifyMacOSCodeSignature = verifyMacOSCodeSignature
    }

    /// Honest capabilities for the active Apple platform and distribution channel.
    public var capabilities: PlatformCapabilities {
        switch platform {
        case .ios, .ipados:
            return PlatformCapabilities(
                platform: platform,
                distributionChannel: distributionChannel,
                supportsDownloadToAppStorage: false,
                supportsDirectSelfInstall: false,
                supportsStoreRedirect: true,
                supportsVerifiedArtifactReveal: false,
                requiresUserAuthorization: true,
                enforcesGatekeeperAndNotarization: false,
                notes: "iOS and iPadOS prohibit silent or self-hosted app binary replacement. Updates must be installed via the App Store, TestFlight, or authorized MDM/Enterprise distribution."
            )
        case .macos:
            return PlatformCapabilities(
                platform: .macos,
                distributionChannel: distributionChannel,
                supportsDownloadToAppStorage: true,
                supportsDirectSelfInstall: false,
                supportsStoreRedirect: distributionChannel == .appStore,
                supportsVerifiedArtifactReveal: true,
                requiresUserAuthorization: true,
                enforcesGatekeeperAndNotarization: true,
                notes: "macOS enforces code signing, notarization, and Gatekeeper. Verified artifacts are revealed in Finder or opened only with explicit user action; automatic execution is never performed."
            )
        }
    }

    /// Performs the legal, platform-appropriate update handoff.
    public func handoff(
        sessionId: String,
        artifact: VerifiedArtifact?,
        storage: AppleStorage
    ) async throws -> InstallOutcome {
        switch platform {
        case .ios, .ipados:
            return await handleIOSHandoff(sessionId: sessionId)
        case .macos:
            guard let artifact else {
                throw UpdaterError(
                    kind: .validation,
                    message: "no verified artifact available for macOS handoff"
                )
            }
            return try await handleMacOSHandoff(artifact: artifact, storage: storage)
        }
    }

    private func handleIOSHandoff(sessionId: String) async -> InstallOutcome {
        guard let url = storeURL else {
            return .unsupported(
                sessionId: sessionId,
                reason: "iOS and iPadOS do not allow direct self-installation. Configure storeURL for App Store or TestFlight handoff.",
                storeURL: nil
            )
        }
        #if canImport(UIKit)
        let opened = await MainActor.run { () -> Bool in
            guard UIApplication.shared.canOpenURL(url) else { return false }
            UIApplication.shared.open(url, options: [:], completionHandler: nil)
            return true
        }
        if opened {
            return .openedStore(sessionId: sessionId, url: url)
        }
        return .failure(sessionId: sessionId, reason: "unable to open configured distribution URL")
        #else
        return .unsupported(
            sessionId: sessionId,
            reason: "iOS/iPadOS App Store redirect requires UIKit runtime.",
            storeURL: url
        )
        #endif
    }

    private func handleMacOSHandoff(
        artifact: VerifiedArtifact,
        storage: AppleStorage
    ) async throws -> InstallOutcome {
        if distributionChannel == .appStore, let url = storeURL {
            #if canImport(AppKit) && os(macOS)
            let opened = await MainActor.run { NSWorkspace.shared.open(url) }
            if opened {
                return .openedStore(sessionId: artifact.sessionId, url: url)
            }
            #endif
            return .unsupported(
                sessionId: artifact.sessionId,
                reason: "Mac App Store updates must be installed through the App Store.",
                storeURL: url
            )
        }

        let fileURL = URL(fileURLWithPath: artifact.path)
        try Self.validateMacOSArtifactFile(
            fileURL: fileURL,
            expectedSize: artifact.size,
            expectedSHA256: artifact.sha256,
            storage: storage
        )

        #if canImport(Security) && os(macOS)
        if verifyMacOSCodeSignature {
            try Self.verifyCodeSignatureIfApplicable(fileURL: fileURL)
        }
        #endif

        #if canImport(AppKit) && os(macOS)
        await MainActor.run {
            NSWorkspace.shared.activateFileViewerSelecting([fileURL])
        }
        return .revealedInFinder(sessionId: artifact.sessionId, path: fileURL.path)
        #else
        return .pendingUserAction(
            sessionId: artifact.sessionId,
            details: "Verified macOS artifact staged at \(fileURL.path) awaiting user-authorized installation."
        )
        #endif
    }

    /// Validates storage containment, file existence, exact byte size, and
    /// canonical lowercase SHA-256 digest prior to macOS handoff.
    public static func validateMacOSArtifactFile(
        fileURL: URL,
        expectedSize: UInt64,
        expectedSHA256: String,
        storage: AppleStorage
    ) throws {
        guard storage.isInsideUpdaterStorage(fileURL) else {
            throw UpdaterError(
                kind: .security,
                message: "refusing to hand off artifact outside app-private updater storage"
            )
        }
        var isDir: ObjCBool = false
        guard FileManager.default.fileExists(atPath: fileURL.path, isDirectory: &isDir), !isDir.boolValue else {
            throw UpdaterError(
                kind: .integrity,
                message: "verified artifact file is missing"
            )
        }
        let resourceValues = try fileURL.resourceValues(forKeys: [.isSymbolicLinkKey, .isRegularFileKey])
        guard resourceValues.isSymbolicLink != true, resourceValues.isRegularFile == true else {
            throw UpdaterError(
                kind: .security,
                message: "refusing to hand off symlinked or non-regular artifact"
            )
        }
        let attrs = try FileManager.default.attributesOfItem(atPath: fileURL.path)
        let actualSize = (attrs[.size] as? NSNumber)?.uint64Value ?? 0
        guard actualSize == expectedSize else {
            throw UpdaterError(
                kind: .integrity,
                message: "artifact size mismatch before macOS handoff"
            )
        }
        #if canImport(CryptoKit)
        let handle = try FileHandle(forReadingFrom: fileURL)
        defer { try? handle.close() }
        var hasher = SHA256()
        while let chunk = try handle.read(upToCount: 64 * 1024), !chunk.isEmpty {
            hasher.update(data: chunk)
        }
        let digest = hasher.finalize().map { String(format: "%02x", $0) }.joined()
        guard digest == expectedSHA256 else {
            throw UpdaterError(
                kind: .integrity,
                message: "artifact SHA-256 mismatch before macOS handoff"
            )
        }
        #endif
    }

    #if canImport(Security) && os(macOS)
    /// Read-only static code-signature self-consistency check for macOS app/bundle artifacts.
    ///
    /// Security note: this check uses a `nil` designated requirement and does NOT validate
    /// `.dmg` images, `.pkg` installer signatures (`pkgutil --check-signature`), team ID /
    /// Developer ID authority, or Gatekeeper notarization. See `docs/SECURITY_ACCEPTED_RISKS.md`.
    /// Never bypasses Gatekeeper, strips quarantine attributes, or invokes installers.
    private static func verifyCodeSignatureIfApplicable(fileURL: URL) throws {
        let ext = fileURL.pathExtension.lowercased()
        guard ext == "app" || ext == "bundle" else {
            return
        }
        var staticCode: SecStaticCode?
        let createStatus = SecStaticCodeCreateWithPath(fileURL as CFURL, [], &staticCode)
        guard createStatus == errSecSuccess, let code = staticCode else {
            throw UpdaterError(
                kind: .handoffRejected,
                message: "failed to inspect macOS code signature (status \(createStatus))"
            )
        }
        let checkStatus = SecStaticCodeCheckValidity(code, SecCSFlags(rawValue: kSecCSCheckAllArchitectures), nil)
        guard checkStatus == errSecSuccess else {
            throw UpdaterError(
                kind: .handoffRejected,
                message: "macOS artifact failed code-signature validation (status \(checkStatus))"
            )
        }
    }
    #endif
}
