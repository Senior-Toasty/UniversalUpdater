# Handoff

## Current state
Phase 1 (Rust shared update core), Phase 2 (modular secure download engine), and Phase 3 (update orchestration, 14-state machine, ordered event bus, durable session persistence & recovery) in `crates/universal-updater-core` are implemented and documented.

Platform adapters (Android, Flutter, Apple, Desktop) have **not** been implemented or tested yet. `themes/catalog/` and `docs/THEMES_SDK_SPEC.md` remain a separate untouched module.

## Phase 3 deliverables added/updated
- `crates/universal-updater-core/src/{events,session,orchestrator}.rs`
- `crates/universal-updater-core/src/{error,state,updater,lib}.rs`
- `crates/universal-updater-core/tests/orchestration_phase3.rs`
- `docs/ORCHESTRATION.md`
- `docs/API_AND_INTEGRATION.md`

## Next recommended task
Phase 4 / Platform Adapter Integration (starting with Android):
1. Introduce a thin JNI/UniFFI bridge crate wrapping `UpdateOrchestrator`.
2. Wire `PackageManager` installed version lookup, `WorkManager` periodic checks (`>= 15 min`), `StatFs`-backed `StorageSpaceChecker`, secure host `SessionStore` (or `FileSessionStore` in app-private storage), and startup `recover_sessions()` + `cleanup_expired_sessions()`.
3. Hand off `VerifiedUpdateArtifact` strictly through Android's authorized `PackageInstaller` session API after verifying package name and signing certificate, reporting `mark_installation_pending` / `mark_installation_completed`.

## Required reading
- `rulestofollow.md`
- `PROGRESS.md`
- `docs/MANIFEST_SPEC.md`
- `docs/DOWNLOAD_ENGINE.md`
- `docs/ORCHESTRATION.md`
- `docs/API_AND_INTEGRATION.md`
- `ORION_FEATURES.md`
