# Progress

## Overall status
<badge>Phase 4 (Native Android Integration) — Implemented; Rust JNI verified, Android Gradle/NDK build pending CI or Android SDK host</badge>

## Completed
- [x] **Phase 0**: Project governance, architecture direction, licensing boundary documentation.
- [x] **Phase 1 (Rust Core)**: Rust 2024 Cargo workspace (`crates/universal-updater-core`), strict SemVer + 4-part versioning, channel/mandatory/downgrade policies, platform/arch asset selection, versioned signed JSON manifests with deterministic binary Ed25519 verification, `UpdateProvider` trait & `GitHubReleasesProvider`, explicit lifecycle `UpdateStateMachine`, `Updater` facade, CI workflow.
- [x] **Phase 2 (Secure Download Engine)**:
  - Refactored download subsystem into `src/download/{mod,http,storage,integrity,progress}.rs` without adding dependencies or replacing Phase 1.
  - Added distinct `connect_timeout` / `request_timeout` / `read_timeout`, strict `Content-Range` bounds validation (`start`, `end`, `total`), `Range`/`If-Range` resume, validator-change & server-ignores-Range safe restart, HTML error rejection, configurable `max_redirects`.
  - Added `DownloadId`, `DownloadStatus`, `DownloadProgress` with smoothed speed/ETA calculation, configurable event throttling, and strict invariant never reporting `100.0%` before `DownloadStatus::Verified`.
  - Added bounded concurrency (`max_concurrent_downloads` via `Semaphore`), `64 KiB` `BufWriter` buffered writes, unique temporary `.part` filenames, atomic `.part.meta` persistence, `ExistingFilePolicy` (`ReuseIfVerified`, `Overwrite`, `Error`, `RenameUnique`), `IntegrityFailurePolicy` (`Delete`, `Quarantine`), and `discover_recoverable_downloads` for restart recovery.
  - Fixed pause vs cancel semantics (`CancellationToken::pause()` always preserves partial data regardless of `cleanup_on_cancel`).
  - Added `Downloading -> Verifying` transition while keeping `Downloading -> Downloaded -> Verifying` compatible.
  - Expanded automated tests across unit, property-based, security, and local deterministic HTTP integration suites.
  - Added `docs/DOWNLOAD_ENGINE.md` and updated `docs/API_AND_INTEGRATION.md`, `PROGRESS.md`, `HANDOFF.md`, `README.md`.
- [x] **Phase 3 (Update Orchestration & State Management)**:
  - Extended `UpdateState` to 14 states adding `ReadyForInstallation`, `InstallationPending`, and `Completed`, with explicit transition guards and validated `restore()` helper.
  - Added `ErrorKind::{Persistence, Recovery, Concurrency}` and `UpdaterError::{Persistence, Recovery, OperationInProgress}`.
  - Added `src/events.rs`: bounded ordered `EventBus`, `EventSubscription` with lag tracking & clean unsubscribe, `SessionId`, `EventEnvelope`, and all 15 `OrchestratorEvent` variants without leaking local host paths.
  - Added `src/session.rs`: platform-independent `SessionStore` trait, atomic `FileSessionStore`, `PersistedUpdateSession` (`schema_version = 1`), `VerifiedUpdateArtifact`, `RecoveryOutcome`, and `CleanupReport`.
  - Added `src/orchestrator.rs`: `UpdateOrchestrator` coordinating Phase 1 and Phase 2 end-to-end with single-operation concurrency protection, cancellation-safe timed provider checks, mandatory re-verification on recovery (never trusting persisted verification status), installation handoff callbacks, and expired/corrupt session cleanup.
  - Fixed audit bugs in `Updater::check_with_manifest` (now rejects downgrades with `DowngradeRejected` instead of `UpToDate`) and unsigned provider checks without compatible platform assets (`NoCompatibleAsset`).
  - Added `tests/orchestration_phase3.rs` covering all 23 Phase 3 scenarios and `docs/ORCHESTRATION.md` with Mermaid state diagram.
- [x] **Phase 4 (Native Android Integration)** *(Rust JNI bridge verified locally on `x86_64-unknown-linux-gnu`; Android NDK/Gradle/emulator builds require JDK + Android SDK + NDK and are wired into CI)*:
  - Added Rust JNI bridge crate `crates/universal-updater-jni` (`cdylib` + `rlib`, `jni = "0.21"`, handle registry, Tokio runtime, `DynamicStorageSpaceChecker`, bounded polled `EventBuffer`, 21 panic-safe JNI exports) and contract tests (`tests/jni_bridge_contract.rs`).
  - Added `scripts/build-android-jni.sh` targeting `arm64-v8a`, `armeabi-v7a`, `x86_64`, and `x86` via `cargo-ndk`.
  - Added core Android library `android/universal-updater` (no Compose dependency, `minSdk 26`, `compileSdk 35`, `targetSdk 35`): `UniversalUpdater` facade, `JniRustBridge`/`NativeBridge`, `JsonCodec`, `AndroidUpdateAdapter`, `UpdateScheduler`/`UpdateCheckWorker` (WorkManager), `UpdateNotificationManager` (API 33+ permission-aware), `AndroidStorage` (`StatFs` + `EncryptedSharedPreferences`), `UpdaterFileProvider`, `ApkInstaller`/`InstallResultReceiver` (`PackageInstaller.Session`), ProGuard/R8 rules.
  - Added optional Jetpack Compose module `android/universal-updater-compose`: `UpdateAvailableCard`, `DownloadProgressIndicator`, `UpdateStatusIndicator`, `UpdateErrorView`.
  - Added JVM unit tests under `android/universal-updater/src/test/kotlin/io/universalupdater/`.
  - Updated `.github/workflows/ci.yml` with `android-jni-build` and `android-library` jobs, and added `docs/ANDROID_INTEGRATION.md`.

## Not yet implemented (next phases)
- [ ] Run Android NDK multi-ABI build, Gradle unit tests, Compose UI/instrumentation tests, and real-device `PackageInstaller` tests in CI or an Android SDK host (not installed in this container).
- [ ] Parallel multi-range segmented downloads (4 concurrent byte ranges for large files).
- [ ] Flutter adapter (Dart, `flutter_rust_bridge`).
- [ ] Apple adapter (Swift, SPM, XCFramework).
- [ ] Desktop native platform adapters.
- [ ] Universal Themes SDK (separate module; `themes/catalog/` untouched).

## Definition of done
A phase is complete only when its deliverables exist, relevant checks pass, known limitations are documented, and HANDOFF.md / PROGRESS.md are current.
