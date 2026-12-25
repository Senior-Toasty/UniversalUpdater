# UniversalUpdater

A reusable cross-platform application update system providing one shared Rust update engine core with thin platform-specific adapters.

**Status:** Phase 4 — Shared Rust core (`universal-updater-core`), Rust JNI bridge (`universal-updater-jni`), native Android SDK (`android/universal-updater`), and optional Compose UI module (`android/universal-updater-compose`) implemented. Rust core + JNI bridge are verified locally on `x86_64-unknown-linux-gnu`; Android NDK/Gradle/device verification runs via CI or an Android SDK host. Flutter, Apple, and desktop adapters are planned and not yet implemented.

## Architecture
- **Shared Core (`crates/universal-updater-core`, Rust 2024)**: Semantic versioning (3- and 4-part + prerelease), channel/mandatory/downgrade policies, platform/architecture asset selection, versioned signed JSON manifests (deterministic binary Ed25519 signing), GitHub Releases provider, modular secure download engine (`download/{mod,http,storage,integrity,progress}.rs`), 14-state lifecycle machine, structured bounded event bus (`events.rs`), durable platform-independent session persistence & recovery (`session.rs`), central `UpdateOrchestrator` (`orchestrator.rs`), and Phase 1/2 `Updater` facade.
- **Rust JNI Bridge (`crates/universal-updater-jni`)**: Panic-safe `cdylib`/`rlib` bridge exposing 21 JNI symbols backed by a handle registry, Tokio runtime, `DynamicStorageSpaceChecker`, and bounded polled event buffer.
- **Android SDK (`android/universal-updater`)**: Native Kotlin library (no Compose dependency, `minSdk 26`, `compileSdk 35`, `targetSdk 35`) adding Coroutines/Flow state observation, WorkManager background scheduling, `StatFs` storage queries, encrypted anti-replay persistence, permission-aware notifications, restricted `FileProvider`, and authorized `PackageInstaller.Session` handoff.
- **Android Compose UI (`android/universal-updater-compose`)**: Optional Material 3 components (`UpdateAvailableCard`, `DownloadProgressIndicator`, `UpdateStatusIndicator`, `UpdateErrorView`).
- **Universal Themes (`themes/catalog/`)**: Separate independent module; not a dependency of the Rust updater core.

## Documentation
- [Manifest Specification (v1)](docs/MANIFEST_SPEC.md)
- [Download Engine Guide (Phase 2)](docs/DOWNLOAD_ENGINE.md)
- [Orchestration & State Management (Phase 3)](docs/ORCHESTRATION.md)
- [Native Android Integration Guide (Phase 4)](docs/ANDROID_INTEGRATION.md)
- [API, Security, and Integration Guide](docs/API_AND_INTEGRATION.md)
- [Architecture Decision Records](docs/adr/)
- [Progress](PROGRESS.md) & [Handoff](HANDOFF.md)

## Verification
```bash
# Rust core + JNI bridge (runs anywhere with Rust stable)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo build -p universal-updater-jni --release
cargo test --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps

# Android JNI multi-ABI + Gradle library (requires Android SDK 35, NDK, cargo-ndk, JDK 17)
bash scripts/build-android-jni.sh
cd android && gradle :universal-updater:testDebugUnitTest :universal-updater:assembleRelease :universal-updater-compose:assembleRelease
```

## Licensing
Orion Store is GPL-3.0. This engine is a clean-room implementation written from `ORION_FEATURES.md` and project specifications with no copied Orion Store or LokeaChess source code. See `docs/licensing-assessment.md`.
