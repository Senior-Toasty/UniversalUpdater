# UniversalUpdater

A reusable cross-platform application update system providing one shared Rust update engine core with thin platform-specific adapters.

**Status:**
- **Phases 1–3 (`universal-updater-core`)**: Complete.
- **Phase 4 (`universal-updater-jni`, `android/`)**: Implemented; Android NDK/Gradle/device verification wired into CI.
- **Phase 5 (`universal-updater-flutter`)**: Rust bridge crate complete; Dart/Flutter package pending.
- **Phase 6 (`universal-updater-apple`, `apple/`)**: Implemented; Rust build, UniFFI XCFramework packaging, and Swift tests wired into macOS CI.
- **Phase 7 (`universal-updater-desktop`)**: Implemented for Windows, Linux, and macOS Phase 6 compatibility; Rust builds and native OS tests wired into CI.
- **Phase 8 (`universal-updater-core/src/provider/*`)**: Implemented GitHub Releases (reference), GitLab Releases, Generic HTTPS, and Self-Hosted release providers; Rust builds and tests wired into CI.
- **Phase 9 (Security & Reliability)**: Hardened crypto, manifest parsing, URL/redirect/SSRF controls, symlink/permission storage safety, recovery anti-replay merge, bridge resource clamps, adapter checks, and diagnostic redaction; Rust/audit/CI verification pending toolchain hosts.

## Architecture
- **Shared Core (`crates/universal-updater-core`, Rust 2024)**: Semantic versioning (3- and 4-part + prerelease), channel/mandatory/downgrade policies, platform/architecture asset selection, versioned signed JSON manifests (deterministic binary Ed25519 signing), modular release providers (`provider/{mod,http,github,gitlab,generic_https,self_hosted}.rs` covering GitHub Releases, GitLab Releases, Generic HTTPS feeds/manifests, and Self-Hosted servers), modular secure download engine (`download/{mod,http,storage,integrity,progress}.rs`), 14-state lifecycle machine, structured bounded event bus (`events.rs`), durable platform-independent session persistence & recovery (`session.rs`), central `UpdateOrchestrator` (`orchestrator.rs`), and Phase 1/2 `Updater` facade.
- **Rust JNI Bridge (`crates/universal-updater-jni`) & Android SDK (`android/universal-updater`, `android/universal-updater-compose`)**: Kotlin SDK with WorkManager scheduling, `StatFs` storage checks, encrypted anti-replay persistence, API 33+ permission-aware notifications, restricted `FileProvider`, `PackageInstaller.Session` handoff, and optional Material 3 Compose components.
- **Rust Flutter Bridge (`crates/universal-updater-flutter`)**: `flutter_rust_bridge` v2–ready bridge crate (`flutter/universal_updater/` Dart package pending).
- **Rust Apple Bridge (`crates/universal-updater-apple`) & Swift Package (`apple/`)**: UniFFI-ready Rust staticlib/XCFramework crate + Swift Package Manager library (`UniversalUpdater` core actor SDK + optional `UniversalUpdaterUI` SwiftUI module) for iOS, iPadOS, and macOS.
- **Desktop SDK (`crates/universal-updater-desktop`)**: Pure-safe Rust desktop adapters for Windows (WOW64 arch, `%LOCALAPPDATA%`/`%APPDATA%`, Task Scheduler XML + `schtasks.exe`, env-var Toast XML, Explorer reveal), Linux (XDG paths, `0o700`/`0o600` temp files, hardened `systemd --user` units, `notify-send --`, explicit non-auto-executing package-manager adapters), and macOS compatibility delegating to Phase 6.
- **Universal Themes (`themes/catalog/`)**: Separate independent module; not a dependency of the Rust updater core.

## Documentation
- [Security Architecture & Threat Model (Phase 9)](docs/SECURITY.md)
- [Manifest Specification (v1)](docs/MANIFEST_SPEC.md)
- [Download Engine Guide (Phase 2)](docs/DOWNLOAD_ENGINE.md)
- [Orchestration & State Management (Phase 3)](docs/ORCHESTRATION.md)
- [Release Providers Guide (Phase 8)](docs/PROVIDERS.md)
- [Native Android Integration Guide (Phase 4)](docs/ANDROID_INTEGRATION.md)
- [Apple Platform Integration Guide (Phase 6)](docs/APPLE_INTEGRATION.md)
- [Desktop Integration Guide (Phase 7)](docs/DESKTOP_INTEGRATION.md)
- [API, Security, and Integration Guide](docs/API_AND_INTEGRATION.md)
- [Architecture Decision Records](docs/adr/)
- [Progress](PROGRESS.md) & [Handoff](HANDOFF.md)

## Verification
```bash
# Rust workspace (core + jni + flutter + apple + desktop)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo test -p universal-updater-apple --features test-insecure-http
cargo test -p universal-updater-desktop --features test-insecure-http
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps

# Android JNI multi-ABI + Gradle library (Android SDK 35, NDK, cargo-ndk, JDK 17)
bash scripts/build-android-jni.sh
cd android && gradle :universal-updater:testDebugUnitTest :universal-updater:assembleRelease :universal-updater-compose:assembleRelease

# Apple XCFramework + Swift Package (macOS with Xcode + uniffi-bindgen 0.28)
bash scripts/build-apple-xcframework.sh
cd apple && swift test
```

## Licensing
Orion Store is GPL-3.0. This engine is a clean-room implementation written from `ORION_FEATURES.md` and project specifications with no copied Orion Store or LokeaChess source code. See `docs/licensing-assessment.md`.
