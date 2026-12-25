# Handoff

## Current state
- **Phases 1–3 (`crates/universal-updater-core`)**: Implemented and previously verified (`cargo fmt`, `clippy`, `test`, `doc`).
- **Phase 4 (`crates/universal-updater-jni`, `android/`)**: Implemented; Rust JNI previously verified on `x86_64-unknown-linux-gnu`; Android NDK/Gradle/device verification wired into CI.
- **Phase 5 (`crates/universal-updater-flutter`, `scripts/generate-flutter-bindings.sh`)**: Partially implemented (Rust FRB bridge crate & integration tests exist; `flutter/universal_updater/` Dart package is **not yet created**).
- **Phase 6 (`crates/universal-updater-apple`, `apple/`, `scripts/build-apple-xcframework.sh`)**: Implemented and statically validated; macOS XCFramework and Swift tests wired into CI.
- **Phase 7 (`crates/universal-updater-desktop`)**: Implemented and statically validated (Windows, Linux, and macOS Phase 6 compatibility adapter).
- **Phase 8 (`crates/universal-updater-core/src/provider/*`)**: Implemented and statically validated (refactored provider layer with GitHub Releases reference, GitLab Releases, Generic HTTPS, and Self-Hosted providers, plus additive `Updater`/`UpdateOrchestrator` helpers).
  - **Not executed locally**: `cargo fmt`/`clippy`/`test`/`doc` for `universal-updater-core` (Phase 8), `universal-updater-desktop`, and `universal-updater-apple`, native Windows/Linux graphical runtime checks, and macOS Xcode/Swift checks. This Linux container has no `rustc`, `cargo`, `swift`, `xcodebuild`, `clang`, Windows host, or `.git` history.
- `themes/catalog/` and `docs/THEMES_SDK_SPEC.md` remain untouched.

## Phase 8 deliverables added/updated
- Deleted `crates/universal-updater-core/src/provider.rs`
- Added `crates/universal-updater-core/src/provider/{mod,http,github,gitlab,generic_https,self_hosted}.rs`
- Updated `crates/universal-updater-core/src/{lib,updater,orchestrator}.rs`
- Added `crates/universal-updater-core/tests/providers_phase8.rs`
- Added `docs/PROVIDERS.md` and updated `docs/API_AND_INTEGRATION.md`, `PROGRESS.md`, `HANDOFF.md`, `README.md`

## Phase 7 deliverables added/updated
- `Cargo.toml` (added `crates/universal-updater-desktop` workspace member)
- `crates/universal-updater-desktop/Cargo.toml`
- `crates/universal-updater-desktop/src/{lib,error,adapter,security,windows,linux,macos,updater}.rs`
- `crates/universal-updater-desktop/tests/desktop_integration.rs`
- `.github/workflows/ci.yml` (`desktop-windows-and-linux` matrix job + macOS desktop check in `apple-xcframework-and-swift`)
- `docs/DESKTOP_INTEGRATION.md`

## Next recommended steps
1. Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --all-targets` (covers `providers_phase8.rs`), and `cargo test -p universal-updater-desktop --features test-insecure-http` on a host/CI runner with Rust installed.
2. Run the GitHub Actions CI workflow across `rust-core`, `desktop-windows-and-linux` (`ubuntu-latest`, `windows-latest`), `apple-xcframework-and-swift` (`macos-14`), and `android-jni-build`/`android-library`.
3. Verify native Windows Task Scheduler/Toast/Explorer behavior and Linux `systemd --user`/`notify-send`/`xdg-open`/package-manager prompts on desktop OS hosts.
4. Complete the remaining Phase 5 Dart/Flutter package (`flutter/universal_updater/`).

## Required reading
- `rulestofollow.md`
- `PROGRESS.md`
- `docs/MANIFEST_SPEC.md`
- `docs/DOWNLOAD_ENGINE.md`
- `docs/ORCHESTRATION.md`
- `docs/PROVIDERS.md`
- `docs/ANDROID_INTEGRATION.md`
- `docs/APPLE_INTEGRATION.md`
- `docs/DESKTOP_INTEGRATION.md`
- `docs/API_AND_INTEGRATION.md`
- `ORION_FEATURES.md`
