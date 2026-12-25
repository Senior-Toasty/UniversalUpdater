# UniversalUpdater

A reusable cross-platform application update system providing one shared Rust update engine core with thin platform-specific adapters.

**Status:**
- **Phases 1–3 (`universal-updater-core`)**: Complete.
- **Phase 4 (`universal-updater-jni`, `android/`)**: Implemented; Android NDK/Gradle/device verification wired into CI.
- **Phase 5 (`universal-updater-flutter`)**: Rust bridge crate complete; Dart/Flutter package pending.
- **Phase 6 (`universal-updater-apple`, `apple/`)**: Implemented; Rust build, UniFFI XCFramework packaging, and Swift tests wired into macOS CI.
- **Phase 7 (`universal-updater-desktop`)**: Implemented for Windows, Linux, and macOS Phase 6 compatibility; Rust builds and native OS tests wired into CI.
- **Phase 8 (`universal-updater-core/src/provider/*`)**: Implemented GitHub Releases (reference), GitLab Releases, Generic HTTPS, and Self-Hosted release providers; Rust builds and tests wired into CI.
- **Phase 10 (Independent Security Audit & Remediation)**: Source audit (`SEC-001`–`SEC-018`) completed and actionable confirmed findings remediated; CI/runtime verification pending toolchain hosts.
- **Phase 11 (Performance & Resource Optimization)**: Baseline recorded, `[profile.release]` tuned (keeping `panic = "unwind"` for JNI), unused `reqwest` `"json"` feature removed, HTTP pooling & conditional `304` added, allocations/idle polling reduced, zero-dependency benchmark harness added.
- **Phase 12 (Packaging, Distribution & DX)**: Both **UniversalUpdater** (`0.1.0`) and **Universal Themes** (`0.1.0`, exact 84 themes) packaged independently across Rust, Android (Maven publishing configs), Flutter/Dart, and Apple SPM, with `scripts/validate-packages.mjs`, real quickstart examples, and non-publishing release staging workflow.
- **Phase 13 (Final QA & Release Readiness — Final Phase)**: Verdict **`NOT RELEASE-READY`** — all static checks passed and defects `QA-001`–`QA-004` were fixed, but native CI/toolchain builds, `Cargo.lock`/`cargo audit`, FRB Dart bindings, and runtime benchmarks remain pending hosts with toolchains installed. See [Release Readiness](docs/RELEASE_READINESS.md) and [Final QA Report](docs/FINAL_QA_REPORT.md).

## Architecture
- **UniversalUpdater Core (`crates/universal-updater-core`, Rust 2024)**: Semantic versioning (3- and 4-part + prerelease), channel/mandatory/downgrade policies, platform/architecture asset selection, versioned signed JSON manifests (deterministic binary Ed25519 signing), modular release providers (`github`, `gitlab`, `generic_https`, `self_hosted`), streaming download engine with resume & recovery, 14-state lifecycle machine, bounded event bus, durable session persistence, `UpdateOrchestrator`, and `Updater` facade.
- **UniversalUpdater Adapters**: Android JNI + Kotlin/Compose (`crates/universal-updater-jni`, `android/universal-updater`, `android/universal-updater-compose`), Flutter FRB bridge + contract package (`crates/universal-updater-flutter`, `flutter/universal_updater`), Apple UniFFI/SPM (`crates/universal-updater-apple`, `apple/`), and Desktop (`crates/universal-updater-desktop`).
- **Universal Themes SDK (Independent, zero updater dependencies)**: Canonical 84-theme catalogue (`80` shipped palettes + `4` built-in themes + exact `No Way Home` `SYSTEM`/`LIGHT`/`DARK`/`THIRD` variants + `38` legacy migration aliases) packaged independently in `crates/universal-themes-core`, `android/universal-themes`, `flutter/universal_themes`, and `themes/apple/`.

## Documentation
- [Final QA Report](docs/FINAL_QA_REPORT.md) · [Release Readiness](docs/RELEASE_READINESS.md) · [Requirements Traceability](docs/REQUIREMENTS_TRACEABILITY.md) · [Supported Platforms](docs/SUPPORTED_PLATFORMS.md) · [Known Limitations](docs/KNOWN_LIMITATIONS.md) · [Final Release Checklist](docs/FINAL_RELEASE_CHECKLIST.md)
- [Packaging, Distribution & Independent Versioning (Phase 12)](docs/PACKAGING_AND_DISTRIBUTION.md)
- [Supported Platforms & Version Compatibility Matrix](docs/COMPATIBILITY_MATRIX.md)
- [Troubleshooting Guide](docs/TROUBLESHOOTING.md)
- [UniversalUpdater Core README](crates/universal-updater-core/README.md) & [Universal Themes Core README](crates/universal-themes-core/README.md)
- [Security Architecture & Threat Model](docs/SECURITY.md) & [Performance Reports](docs/PERFORMANCE_RESULTS.md)
- [Manifest Specification (v1)](docs/MANIFEST_SPEC.md) · [Download Engine](docs/DOWNLOAD_ENGINE.md) · [Orchestration](docs/ORCHESTRATION.md) · [Providers](docs/PROVIDERS.md) · [Themes Spec](docs/THEMES_SDK_SPEC.md)
- [Android](docs/ANDROID_INTEGRATION.md) · [Apple](docs/APPLE_INTEGRATION.md) · [Desktop](docs/DESKTOP_INTEGRATION.md) · [API Guide](docs/API_AND_INTEGRATION.md)
- [Contributing](CONTRIBUTING.md) · [Releasing](RELEASING.md) · [Progress](PROGRESS.md) · [Handoff](HANDOFF.md)

## Verification
```bash
# Independent packaging, 84-theme catalog parity, WCAG contrast & boundary checks (Node 22+)
node scripts/validate-packages.mjs

# Rust workspace (universal-updater-* + universal-themes-core)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo run -p universal-themes-core --example themes_quickstart
cargo run -p universal-updater-core --example updater_quickstart
cargo test -p universal-updater-apple --features test-insecure-http
cargo test -p universal-updater-desktop --features test-insecure-http
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps

# Android JNI multi-ABI + Gradle libraries (Android SDK 35, NDK, cargo-ndk, JDK 17)
bash scripts/build-android-jni.sh
cd android && gradle :universal-updater:testDebugUnitTest :universal-updater:assembleRelease :universal-updater-compose:assembleRelease :universal-themes:assembleRelease

# Apple XCFramework + independent Swift Packages (macOS with Xcode + uniffi-bindgen 0.28)
bash scripts/build-apple-xcframework.sh
cd apple && swift test
cd themes/apple && swift test
```

## Licensing
Orion Store is GPL-3.0. This engine is a clean-room implementation written from `ORION_FEATURES.md` and project specifications with no copied Orion Store or LokeaChess source code. See `docs/licensing-assessment.md`.
