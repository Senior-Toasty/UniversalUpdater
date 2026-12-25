# Handoff

## Current state
- **Phases 1–3 (`crates/universal-updater-core`)**: Implemented and verified (`cargo fmt`, `clippy`, `test`, `doc` all pass).
- **Phase 4 (`crates/universal-updater-jni`, `android/universal-updater`, `android/universal-updater-compose`)**: Implemented.
  - Verified locally on `x86_64-unknown-linux-gnu`: `universal-updater-core` (45 tests) + `universal-updater-jni` (3 tests + release `libuniversal_updater_jni.so` build), `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, and `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`.
  - **Not executed locally**: Android NDK multi-ABI `.so` compilation, `./gradlew` / `gradle` Kotlin compilation, JVM/instrumentation tests, Compose rendering, or device APK installation (this container has no JDK, Gradle, Android SDK, Android NDK, Android Rust targets, or emulator).
- Flutter, Apple, and Desktop adapters are not yet implemented. `themes/catalog/` and `docs/THEMES_SDK_SPEC.md` remain untouched.

## Phase 4 deliverables added/updated
- `crates/universal-updater-jni/` (`Cargo.toml`, `src/{lib,protocol,bridge,jni_exports}.rs`, `tests/jni_bridge_contract.rs`)
- `scripts/build-android-jni.sh`
- `android/` (`settings.gradle.kts`, `build.gradle.kts`, `gradle.properties`, `gradle/libs.versions.toml`)
- `android/universal-updater/` (core library, manifest, restricted `FileProvider` XML, ProGuard/R8 rules, Kotlin SDK, 5 JVM test files)
- `android/universal-updater-compose/` (optional Material 3 Compose components)
- `.github/workflows/ci.yml` (`rust-core`, `android-jni-build`, `android-library` jobs)
- `docs/ANDROID_INTEGRATION.md`

## Next recommended steps
1. Run the GitHub Actions workflow (or build on a workstation with JDK 17, Android SDK 35, Android NDK `r27c`, and `cargo-ndk`):
   - `bash scripts/build-android-jni.sh`
   - `gradle :universal-updater:testDebugUnitTest :universal-updater:assembleRelease :universal-updater-compose:assembleRelease` (from `android/`)
2. Optional: generate and commit the Gradle wrapper (`gradle wrapper` in `android/`).
3. Run instrumentation/device tests covering WorkManager background execution, `POST_NOTIFICATIONS` on API 33+, `EncryptedSharedPreferences`, and `PackageInstaller` user-confirmation & cancellation flows.
4. Proceed to Phase 5 (Flutter / Apple / Desktop adapter) only after Android CI is green.

## Required reading
- `rulestofollow.md`
- `PROGRESS.md`
- `docs/MANIFEST_SPEC.md`
- `docs/DOWNLOAD_ENGINE.md`
- `docs/ORCHESTRATION.md`
- `docs/ANDROID_INTEGRATION.md`
- `docs/API_AND_INTEGRATION.md`
- `ORION_FEATURES.md`
