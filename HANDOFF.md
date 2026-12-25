# Handoff

## Current state
Phase 1 (Rust shared update core) and Phase 2 (modular secure download engine) in `crates/universal-updater-core` are implemented, documented, and passing formatting, Clippy (`-D warnings`), doc build, and automated tests.

Platform adapters (Android, Flutter, Apple, Desktop) have **not** been implemented or tested yet. `themes/catalog/` and `docs/THEMES_SDK_SPEC.md` remain a separate untouched module.

## Phase 2 deliverables added/updated
- `crates/universal-updater-core/src/download/{mod,http,storage,integrity,progress}.rs` (replaces monolithic `src/download.rs`)
- `crates/universal-updater-core/src/{error,security,state,updater,lib}.rs`
- `crates/universal-updater-core/tests/download_engine_phase2.rs`
- `docs/DOWNLOAD_ENGINE.md`
- `docs/API_AND_INTEGRATION.md`

## Next recommended task
Phase 3 / Android Adapter Integration:
1. Introduce a thin JNI/UniFFI bridge crate wrapping `universal-updater-core`.
2. Wire `PackageManager` installed version lookup, `WorkManager` periodic checks (`>= 15 min`), `StatFs`-backed `StorageSpaceChecker`, private persistent storage for `AntiReplayState`, and restart recovery via `recover_interrupted_downloads()`.
3. Hand off verified APKs strictly through Android's authorized `PackageInstaller` session API after verifying package name and signing certificate.

## Required reading
- `rulestofollow.md`
- `PROGRESS.md`
- `docs/MANIFEST_SPEC.md`
- `docs/DOWNLOAD_ENGINE.md`
- `docs/API_AND_INTEGRATION.md`
- `ORION_FEATURES.md`
