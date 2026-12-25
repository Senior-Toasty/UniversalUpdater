# Progress

## Overall status
<badge>Phase 2 (Secure Download Engine) — Implemented and verified</badge>

## Completed
- [x] **Phase 0**: Project governance, architecture direction, licensing boundary documentation.
- [x] **Phase 1 (Rust Core)**: Rust 2024 Cargo workspace (`crates/universal-updater-core`), strict SemVer + 4-part versioning, channel/mandatory/downgrade policies, platform/arch asset selection, versioned signed JSON manifests with deterministic binary Ed25519 verification, `UpdateProvider` trait & `GitHubReleasesProvider`, explicit 11-state `UpdateStateMachine`, `Updater` facade, CI workflow.
- [x] **Phase 2 (Secure Download Engine)**:
  - Refactored download subsystem into `src/download/{mod,http,storage,integrity,progress}.rs` without adding dependencies or replacing Phase 1.
  - Added distinct `connect_timeout` / `request_timeout` / `read_timeout`, strict `Content-Range` bounds validation (`start`, `end`, `total`), `Range`/`If-Range` resume, validator-change & server-ignores-Range safe restart, HTML error rejection, configurable `max_redirects`.
  - Added `DownloadId`, `DownloadStatus`, `DownloadProgress` with smoothed speed/ETA calculation, configurable event throttling, and strict invariant never reporting `100.0%` before `DownloadStatus::Verified`.
  - Added bounded concurrency (`max_concurrent_downloads` via `Semaphore`), `64 KiB` `BufWriter` buffered writes, unique temporary `.part` filenames, atomic `.part.meta` persistence, `ExistingFilePolicy` (`ReuseIfVerified`, `Overwrite`, `Error`, `RenameUnique`), `IntegrityFailurePolicy` (`Delete`, `Quarantine`), and `discover_recoverable_downloads` for restart recovery.
  - Fixed pause vs cancel semantics (`CancellationToken::pause()` always preserves partial data regardless of `cleanup_on_cancel`).
  - Added `Downloading -> Verifying` transition while keeping `Downloading -> Downloaded -> Verifying` compatible.
  - Expanded automated tests across unit, property-based, security, and local deterministic HTTP integration suites.
  - Added `docs/DOWNLOAD_ENGINE.md` and updated `docs/API_AND_INTEGRATION.md`, `PROGRESS.md`, `HANDOFF.md`, `README.md`.

## Not yet implemented (next phases)
- [ ] Parallel multi-range segmented downloads (4 concurrent byte ranges for large files).
- [ ] Android adapter (Kotlin, Jetpack Compose, JNI/UniFFI bridge, WorkManager, `StatFs`, APK signature check, `PackageInstaller` handoff).
- [ ] Flutter adapter (Dart, `flutter_rust_bridge`).
- [ ] Apple adapter (Swift, SPM, XCFramework).
- [ ] Desktop native platform adapters.
- [ ] Universal Themes SDK (separate module; `themes/catalog/` untouched).

## Definition of done
A phase is complete only when its deliverables exist, relevant checks pass, known limitations are documented, and HANDOFF.md / PROGRESS.md are current.
