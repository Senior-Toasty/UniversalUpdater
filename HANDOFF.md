# Handoff

## Current state
- **Phases 1–3 (`crates/universal-updater-core`)**: Implemented and previously verified (`cargo fmt`, `clippy`, `test`, `doc`).
- **Phase 4 (`crates/universal-updater-jni`, `android/`)**: Implemented; Rust JNI previously verified on `x86_64-unknown-linux-gnu`; Android NDK/Gradle/device verification wired into CI.
- **Phase 5 (`crates/universal-updater-flutter`, `scripts/generate-flutter-bindings.sh`)**: Partially implemented (Rust FRB bridge crate & integration tests exist; `flutter/universal_updater/` Dart package is **not yet created**).
- **Phase 6 (`crates/universal-updater-apple`, `apple/`, `scripts/build-apple-xcframework.sh`)**: Implemented and statically validated.
  - **Not executed locally**: `cargo fmt`/`clippy`/`test` for `universal-updater-apple`, `uniffi-bindgen` codegen, XCFramework multi-architecture compilation, `swift test`, or iOS/iPadOS/macOS runtime tests. The current restarted Linux container has no `rustc`, `cargo`, `swift`, `xcodebuild`, `clang`, or `uniffi-bindgen`.
- `themes/catalog/` and `docs/THEMES_SDK_SPEC.md` remain untouched.

## Phase 6 deliverables added/updated
- `Cargo.toml` (added `crates/universal-updater-apple` workspace member)
- `crates/universal-updater-apple/` (`Cargo.toml`, `src/{lib,dto,runtime,api,uniffi_bridge}.rs`, `tests/apple_bridge_contract.rs`)
- `scripts/build-apple-xcframework.sh`
- `apple/Package.swift`
- `apple/Sources/UniversalUpdater/` (`UniversalUpdater.swift`, `Models/UpdaterModels.swift`, `Config/UpdaterConfig.swift`, `Bridge/RustBridge.swift`, `Storage/AppleStorage.swift`, `Platform/ApplePlatformAdapter.swift`)
- `apple/Sources/UniversalUpdaterUI/UpdateViews.swift`
- `apple/Tests/UniversalUpdaterTests/UniversalUpdaterTests.swift`
- `apple/Tests/UniversalUpdaterUITests/UniversalUpdaterUITests.swift`
- `.github/workflows/ci.yml` (`apple-xcframework-and-swift` job on `macos-14`)
- `docs/APPLE_INTEGRATION.md`

## Next recommended steps
1. Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test -p universal-updater-apple --features test-insecure-http` on a host/CI runner with Rust installed.
2. Run the `apple-xcframework-and-swift` GitHub Actions job (or execute on macOS with Xcode):
   - `cargo install uniffi-bindgen --version "^0.28" --locked`
   - `bash scripts/build-apple-xcframework.sh`
   - `cd apple && swift test`
3. Verify the Android `android-jni-build` + `android-library` CI jobs.
4. Complete the remaining Phase 5 Dart/Flutter package (`flutter/universal_updater/`) before starting desktop adapters (Linux/Windows).

## Required reading
- `rulestofollow.md`
- `PROGRESS.md`
- `docs/MANIFEST_SPEC.md`
- `docs/DOWNLOAD_ENGINE.md`
- `docs/ORCHESTRATION.md`
- `docs/ANDROID_INTEGRATION.md`
- `docs/APPLE_INTEGRATION.md`
- `docs/API_AND_INTEGRATION.md`
- `ORION_FEATURES.md`
