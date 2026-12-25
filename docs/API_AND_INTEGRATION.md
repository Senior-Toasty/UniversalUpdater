# API, Security Model, and Platform Integration Guide

## Module Status
- **`crates/universal-updater-core` (Rust 2024)**: Implemented (Phases 1–3 + Phase 8 multi-provider layer).
- **Android adapter (`crates/universal-updater-jni`, `android/`)**: Implemented; Android NDK/Gradle/emulator builds wired into CI.
- **Flutter adapter (`crates/universal-updater-flutter`)**: Rust FRB bridge crate implemented; `flutter/universal_updater/` Dart package pending.
- **Apple adapter (`crates/universal-updater-apple`, `apple/`)**: Implemented; XCFramework and Swift tests wired into macOS CI.
- **Desktop adapters (`crates/universal-updater-desktop`)**: Implemented for Windows, Linux, and macOS Phase 6 compatibility; Rust builds and native OS tests wired into CI.

Universal Themes (`themes/catalog/`) remains a separate, independent module and is not a dependency of `universal-updater-core`.

## Core Public API
All primary types are re-exported from the crate root `universal_updater_core`. See [Download Engine Guide (Phase 2)](DOWNLOAD_ENGINE.md), [Orchestration & State Management (Phase 3)](ORCHESTRATION.md), and [Release Providers Guide (Phase 8)](PROVIDERS.md) for detailed configuration, security guarantees, and examples.

- **Orchestrator (Phase 3 recommended entry point)**: `UpdateOrchestrator::builder(app_id, installed_version, target, download_dir)` with `with_provider`, `with_trusted_keys`, `with_policy`, `with_url_policy`, `with_download_config`, `with_session_store`, `with_storage_checker`, `with_anti_replay_state`, `with_event_queue_capacity`, `with_session_ttl`. Methods: `check_for_updates`, `check_with_provider`, `check_with_manifest`, `list_providers`, `select_default_provider`, `list_releases`, `fetch_release_metadata`, `start_update`, `run_update`, `pause_download`, `resume_download`, `cancel_session`, `recover_sessions`, `cleanup_expired_sessions`, `mark_installation_pending`, `mark_installation_completed`, `mark_installation_failed`, `verified_artifact`, `subscribe` (`EventSubscription`).
- **Session Persistence**: `SessionStore` trait, `FileSessionStore`, `PersistedUpdateSession`, `VerifiedUpdateArtifact`, `RecoveryOutcome`, `CleanupReport`.
- **Events**: `EventBus`, `EventEnvelope`, `EventSubscription`, `SessionId`, `OrchestratorEvent` (15 variants).
- **Initialization (Phase 1/2 facade)**: `Updater::builder(app_id, installed_version, target, download_dir)` with `with_trusted_keys`, `with_policy`, `with_provider`, `with_anti_replay_state`, `with_cached_release`, and `with_storage_checker`.
- **Providers (Phase 8)**: `UpdateProvider` trait (`Send + Sync`, `async_trait`, with default `supports_release_listing` and `list_releases`), `ProviderAuth` (`None`, `BearerToken`, `PrivateToken`, `CustomHeader`), `GitHubReleasesProvider`, `GitLabReleasesProvider`, `GenericHttpsProvider` (`ReleaseFeed` / `SignedManifest`), and `SelfHostedProvider`. Additional providers can be registered via `register_provider(arc_provider)` and switched via `select_default_provider(id)`.
- **Policies & Channels**: `UpdatePolicy`, `ReleaseChannel` (`Stable`, `Prerelease`), `UpdateCheckMode`, `NetworkFailurePolicy`, `RetryPolicy`, `UpdateEligibility`.
- **Checking**: `updater.check_for_updates()`, `updater.check_with_provider(id, now)`, `updater.check_with_manifest(raw_json, now)`, `updater.list_providers()`, `updater.select_default_provider(id)`, `updater.list_releases(provider_id)`, `updater.fetch_release_metadata(provider_id)`.
- **Downloading & Verification**: `updater.download_verified_update(&verified_manifest)`, `updater.pause_download()`, `updater.resume_download(&verified_manifest)`, `updater.cancel_download()`, `updater.recover_interrupted_downloads()`, `updater.verify_asset(path, &verified_manifest, delete_on_failure)`, plus direct `DownloadEngine` task APIs (`create_download`, `start_download`, `pause`, `resume`, `cancel`, `progress`, `status`, `completed_path`, `recover_interrupted`, `verify_integrity`).
- **State & Events**: `updater.state()`, `updater.subscribe()` returning `broadcast::Receiver<UpdateEvent>`.
- **Persistence hooks**: `updater.export_anti_replay_state()` and `updater.latest_release()` so host adapters persist anti-replay watermarks and cached metadata safely across restarts.

## Security Assumptions & Guarantees
- **Untrusted transport**: All API responses, release tags, download URLs, and binary assets are treated as untrusted.
- **HTTPS only**: `UrlPolicy::strict_https()` is enabled by default. Non-HTTPS URLs, embedded credentials, and HTTPS-to-HTTP redirect downgrades are rejected. Certificate validation is never disabled.
- **Token scoping**: Optional provider credentials (`BearerToken`, `PrivateToken`, `CustomHeader`) are sent **only** to the exact configured API origin (`scheme + host + port`). Manual redirect handling guarantees every auth header is stripped on cross-origin redirects, never leaking to download CDNs or third-party hosts.
- **Trusted digests only**: Provider-advertised unsigned digests (`ReleaseAsset::unsigned_digest`) are informational only. Downloads require an expected SHA-256 derived from a `VerifiedManifest`.
- **Safe storage & no auto-execution**: Assets stream to unique hidden `.part` files inside the caller-configured directory using buffered writes, pass `sync_all()`, size, and constant-time SHA-256 checks before atomic rename, have Unix execute bits cleared (`0o644`), and are never executed by the core.
- **HTML error rejection**: Responses with `text/html`/`application/xhtml+xml` or leading `<!doctype html`/`<html` bytes terminate immediately without retry and remove or quarantine partial files.

## Known Limitations (Phase 2)
1. **No parallel multi-range download segments yet**: Downloads stream over a single connection with HTTP `Range`/`If-Range` resume. Multi-range parallel downloading (4 segments for large files) is deferred to a later milestone.
2. **Storage free-space detection**: Without a host-provided `StorageSpaceChecker`, the core relies on OS `ErrorKind::StorageFull` responses during write. Host adapters should supply a platform checker (`StatFs` on Android, etc.).
3. **Manifest signing key distribution**: Out-of-band pinning and rotation of public keys in `TrustedKeyStore` is owned by the host application.
4. **Anti-replay persistence**: The core is stateless across process restarts; host adapters must persist and restore `AntiReplayState` in tamper-resistant storage.
5. **No platform package-signature verification**: APK/IPA/MSIX/codesign verification is platform-specific and must be executed by each native adapter after the core emits `UpdateState::Verified`.
6. **Clock accuracy**: Manifest expiry and future-skew checks depend on the device clock; strongly skewed clocks may reject valid manifests or accept recently expired ones until synced.

## Planned Android Adapter Boundary (Next Phase)
- Expose a thin JNI bridge wrapping `Updater` with a Tokio runtime owned by the native library.
- Pass the installed version from `PackageManager` (never a cached value).
- Schedule periodic checks with `WorkManager` (`>= 15 min`, respecting network type, battery, and storage constraints).
- Supply a `StorageSpaceChecker` backed by Android `StatFs`.
- Hand off verified APKs strictly to Android's authorized `PackageInstaller` session API after checking `canRequestPackageInstalls()` and verifying APK package name and signing certificate match the installed app. Never attempt silent root/Shizuku installs or automatic execution.
