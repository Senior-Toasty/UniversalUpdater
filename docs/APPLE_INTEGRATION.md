# Apple Platform Integration (`UniversalUpdater` Phase 6)

This guide covers integrating the native Apple Swift Package (`apple/`) and the UniFFI-ready Rust XCFramework crate (`crates/universal-updater-apple`) across **iOS**, **iPadOS**, and **macOS**.

All update intelligence — SemVer comparison, release-channel policy, Ed25519 manifest verification, anti-replay/downgrade protection, HTTPS streaming/resumable downloads, SHA-256 verification, the 14-state lifecycle machine, and durable session recovery — lives inside `crates/universal-updater-core`. Swift provides concurrency-safe `actor` APIs, `AsyncStream` observation, Keychain anti-replay persistence, App Store/TestFlight redirection on iOS/iPadOS, and Gatekeeper-safe Finder handoffs on macOS.

## 1. Supported Apple Platforms & Architectures

| Platform | Deployment Target | Rust Targets | Distribution / Handoff |
| --- | --- | --- | --- |
| **iOS** | iOS 15.0+ | `aarch64-apple-ios` | App Store / TestFlight / MDM URL handoff only (no self-install) |
| **iPadOS** | iPadOS 15.0+ | `aarch64-apple-ios` | App Store / TestFlight / MDM URL handoff only (no self-install) |
| **iOS/iPadOS Simulator** | iOS 15.0+ | `aarch64-apple-ios-sim`, `x86_64-apple-ios` (fat slice via `lipo`) | Testing & verification |
| **macOS** | macOS 12.0+ | `aarch64-apple-darwin`, `x86_64-apple-darwin` (universal slice via `lipo`) | Verified artifact storage + read-only code-signature check + reveal in Finder (or Mac App Store redirect) |

## 2. Build the Rust XCFramework & UniFFI Bindings

Building an XCFramework requires **macOS with Xcode**, Rust stable, and `uniffi-bindgen` matching `uniffi = "0.28"`:

```bash
cargo install uniffi-bindgen --version "^0.28" --locked
bash scripts/build-apple-xcframework.sh
```

Outputs:

- `apple/Frameworks/UniversalUpdaterCore.xcframework` (3 slices: iOS arm64 device, iOS arm64+x86_64 simulator, macOS arm64+x86_64 universal)
- `apple/Sources/UniversalUpdaterCoreBindings/` (generated Swift bindings)

No placeholder frameworks are committed to this repository.

## 3. Swift Package Manager Installation

Add `apple/` as a local or versioned Swift Package dependency in Xcode or `Package.swift`:

```swift
dependencies: [
    .package(path: "../UniversalUpdater/apple")
],
targets: [
    .target(
        name: "MyApp",
        dependencies: [
            .product(name: "UniversalUpdater", package: "UniversalUpdater"),
            // Optional SwiftUI views (not required for core SDK):
            .product(name: "UniversalUpdaterUI", package: "UniversalUpdater"),
        ]
    )
]
```

`UniversalUpdater` has **no** SwiftUI, UIKit, or AppKit dependency and works with SwiftUI, UIKit, AppKit, and CLI hosts.

## 4. SDK Initialization

```swift
import UniversalUpdater

let config = UpdaterConfig(
    appId: Bundle.main.bundleIdentifier ?? "com.example.app",
    installedVersion: Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "1.0.0",
    githubProvider: GitHubProviderConfig(owner: "your-org", repo: "your-app"),
    channel: .stable,
    requireSignedManifest: true,
    trustedKeys: [
        TrustedKey(
            keyId: "prod-2026-01",
            publicKeyHex: "<64-char-ed25519-public-key-hex>"
        )
    ],
    // Set for iOS/iPadOS App Store or TestFlight handoff:
    storeURL: URL(string: "https://apps.apple.com/app/id000000000")
)

let updater = try UniversalUpdater(config: config, bridge: myLinkedUniffiBridge)
```

If compiled XCFramework bindings are not linked, `UniffiRustUpdaterBridge` throws `UpdaterError(kind: .nativeInit)` immediately — there is no fake Swift fallback.

## 5. Checking for Updates & Observing State

```swift
Task {
    for await state in await updater.stateStream() {
        print("Updater state:", state.rawValue)
    }
}

let result = try await updater.checkForUpdates()
if let update = result.availableUpdate {
    print("Update \(update.version) available (mandatory: \(update.mandatory))")
}
```

## 6. Download Progress & Cancellation (macOS Direct Distribution)

```swift
let progressTask = Task {
    for await progress in await updater.progressStream() {
        // progress.percentage stays strictly < 100.0 until progress.status == .verified
        print("Progress:", progress.percentage ?? -1)
    }
}

let downloadTask = Task {
    let artifact = try await updater.startDownload()
    let outcome = try await updater.beginInstallation(artifact: artifact)
    print("Handoff outcome:", outcome)
}

// Cancel cooperatively; propagates immediately to Rust cancel_update:
// downloadTask.cancel()
// or explicitly:
// try await updater.cancelUpdate(reason: "user cancelled")
```

## 7. iOS & iPadOS Distribution Restrictions

Apple prohibits apps on iOS and iPadOS from downloading and silently replacing their own executables outside authorized distribution systems:

- **App Store**: Updates are delivered exclusively by the App Store; `UniversalUpdater` reports eligibility and opens the App Store listing (`storeURL`).
- **TestFlight**: Beta updates are managed by the TestFlight app.
- **Enterprise / MDM**: Managed distribution is controlled by the organization's MDM server.
- Calling `startDownload()` on iOS/iPadOS App Store distribution throws `UpdaterError(kind: .platformUnsupported)`.
- No private APIs, jailbreak assumptions, or IPA self-install code exist in this SDK.

## 8. macOS Handoff & Gatekeeper Compatibility

- Artifacts are stored in app-private `~/Library/Application Support/<appId>/UniversalUpdater/{downloads,verified}/` with `isExcludedFromBackup = true`.
- Before handoff, `ApplePlatformAdapter.validateMacOSArtifactFile` verifies path containment, exact byte size, and canonical lowercase SHA-256 via `CryptoKit`.
- For `.app`, `.bundle`, and `.pkg` artifacts, `SecStaticCodeCreateWithPath` / `SecStaticCodeCheckValidity` performs a **read-only** code-signature validation check (macOS only) when `verifyMacOSCodeSignature == true`.
- The SDK **never** disables Gatekeeper, strips quarantine xattrs, or executes installers automatically; it reveals the verified artifact in Finder (`NSWorkspace.shared.activateFileViewerSelecting`) or redirects to the Mac App Store.

## 9. Optional SwiftUI Components (`UniversalUpdaterUI`)

- `UpdateAvailableView(update:onPrimaryAction:onDismiss:)`
- `DownloadProgressView(progress:onPause:onResume:onCancel:)`
- `UpdateStatusView(state:)`
- `UpdateErrorView(error:onRetry:onDismiss:)` (Retry button shown only when `error.isRetryable`)

All views adapt automatically to light/dark system appearance, avoid hardcoded branding, and include VoiceOver accessibility labels/traits.

## 10. Security Guarantees

- Ed25519 manifest signature verification, expiry, scope, downgrade protection, and SHA-256 verification execute exclusively in Rust.
- Anti-replay state is stored in Apple Keychain (`kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`) via `KeychainAntiReplayStore`.
- All payloads crossing the UniFFI JSON envelope boundary are strictly decoded by `BridgeCodec`, throwing `UpdaterError(kind: .malformedResponse)` on invalid input.

## 11. Troubleshooting

- **`native_init: UniversalUpdaterCore.xcframework bindings are not linked`**: Run `bash scripts/build-apple-xcframework.sh` on macOS and link the generated XCFramework + Swift bindings.
- **`platform_unsupported` on iOS/iPadOS**: Expected when calling `startDownload()` on App Store distribution; use `beginInstallation()` with `storeURL`.
- **`handoff_rejected: failed code-signature validation`**: Confirm the macOS artifact is signed with a valid Developer ID certificate and notarized for Gatekeeper.
- **`malformed_response`**: Confirm the XCFramework version matches the Swift package version.

## 12. API Reference

| Symbol | Purpose |
| --- | --- |
| `UniversalUpdater` (actor) | Thread-safe SDK entry point |
| `checkForUpdates()` / `checkWithManifest(_:)` | Check provider or signed manifest |
| `setChannel(_:)` | Switch `.stable` / `.prerelease` |
| `startDownload()` / `pauseDownload()` / `resumeDownload()` / `cancelUpdate(reason:)` | Manage downloads (macOS direct) |
| `stateStream()` / `progressStream()` / `eventStream()` / `errorStream()` | Swift `AsyncStream` observation |
| `getAvailableUpdate()` / `getVerifiedArtifact()` | Query latest metadata and verified artifact |
| `recoverSessions()` / `cleanupExpiredSessions()` | Post-restart recovery and cleanup |
| `beginInstallation(artifact:)` | Legal App Store URL or Finder handoff |
| `capabilities` | Honest per-platform capability flags |
| `close()` | Dispose native Rust handle and end streams |
