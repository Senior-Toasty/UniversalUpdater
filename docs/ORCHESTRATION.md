# Update Orchestration & State Management (Phase 3)

`UpdateOrchestrator` (`crates/universal-updater-core/src/orchestrator.rs`) connects the Phase 1 update engine (`UpdateProvider`, `verify_manifest_json`, `UpdatePolicy`, `AntiReplayState`) and the Phase 2 secure download engine (`DownloadEngine`, `CancellationToken`, `verify_file_integrity`) into a single observable, recoverable, concurrency-safe workflow.

The shared Rust core **never** executes or installs downloaded artifacts. It stops at `UpdateState::ReadyForInstallation` and exposes a `VerifiedUpdateArtifact` to the host platform adapter.

## State Machine

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Checking
    Checking --> UpdateAvailable
    Checking --> UpToDate
    Checking --> Failed
    Checking --> Cancelled

    UpToDate --> Checking
    UpToDate --> Idle

    UpdateAvailable --> Downloading
    UpdateAvailable --> Verifying
    UpdateAvailable --> Checking
    UpdateAvailable --> Cancelled
    UpdateAvailable --> Failed
    UpdateAvailable --> Idle

    Downloading --> DownloadPaused
    Downloading --> Downloaded
    Downloading --> Verifying
    Downloading --> Failed
    Downloading --> Cancelled

    DownloadPaused --> Downloading
    DownloadPaused --> Cancelled
    DownloadPaused --> Failed
    DownloadPaused --> Idle

    Downloaded --> Verifying
    Downloaded --> Failed
    Downloaded --> Cancelled

    Verifying --> Verified
    Verifying --> Failed
    Verifying --> Cancelled

    Verified --> ReadyForInstallation
    Verified --> Checking
    Verified --> Idle
    Verified --> Failed
    Verified --> Cancelled

    ReadyForInstallation --> InstallationPending
    ReadyForInstallation --> Checking
    ReadyForInstallation --> Idle
    ReadyForInstallation --> Failed
    ReadyForInstallation --> Cancelled

    InstallationPending --> Completed
    InstallationPending --> Failed
    InstallationPending --> Cancelled

    Completed --> Checking
    Completed --> Idle

    Failed --> Checking
    Failed --> Downloading
    Failed --> Idle

    Cancelled --> Checking
    Cancelled --> Downloading
    Cancelled --> Idle
```

Key invariants:
- `Verifying` **cannot** transition directly to `ReadyForInstallation` or `Completed`.
- Failed verification transitions to `Failed` and clears any staged artifact.
- `Downloaded` is retained for Phase 1/2 compatibility while `Downloading -> Verifying` is used by the orchestrator.

## Structured Event System

`EventBus` emits bounded, strictly ordered `EventEnvelope` records:
- `sequence: u64` (strictly monotonic per orchestrator instance)
- `session_id: Option<SessionId>`
- `timestamp: DateTime<Utc>`
- `state: UpdateState`
- `event: OrchestratorEvent`

All 15 `OrchestratorEvent` variants:
1. `UpdateCheckStarted`
2. `UpdateCheckCompleted`
3. `UpdateAvailable`
4. `NoUpdateAvailable`
5. `ManifestVerified`
6. `DownloadStarted`
7. `DownloadProgress` (throttled by Phase 2; never `100.0%` before `Verified`)
8. `DownloadPaused`
9. `DownloadResumed`
10. `DownloadCompleted`
11. `VerificationStarted`
12. `VerificationCompleted`
13. `UpdateReady`
14. `UpdateFailed`
15. `UpdateCancelled`

Backpressure & privacy:
- Bounded queue (`DEFAULT_EVENT_QUEUE_CAPACITY = 128`); lagging subscribers increment `dropped_count()` instead of blocking orchestration.
- Dropping or calling `unsubscribe()` immediately releases the subscriber slot.
- Events carry sanitized filenames rather than full local directory paths or credentials.

## Persistence & Recovery

`SessionStore` is a platform-independent async storage trait with a built-in atomic `FileSessionStore` (temp file + `sync_all` + rename, `0o644` permissions on Unix, `2 MiB` max file size).

Each `PersistedUpdateSession` (`schema_version = 1`) stores:
- `session_id`, `app_id`, `target`, `channel`, `target_version`, `mandatory`
- `selected_asset_filename`, `selected_asset_size`, `download_id`, `download_status`, `state`
- `signed_manifest_json` (retained solely for full re-verification on recovery)
- `verified_artifact` metadata, `anti_replay` watermark, sanitized `last_error`
- `created_at`, `updated_at`, `expires_at`

Recovery rules enforced by `recover_sessions(now)`:
- Corrupt or schema-mismatched files are removed and reported as `discarded: true`.
- Expired sessions are deleted and reported as `discarded: true`.
- Persisted `Verified`, `ReadyForInstallation`, and `InstallationPending` sessions are **never trusted** until both the signed manifest (signature, expiry, scope, anti-replay) AND the on-disk artifact digest/size pass re-verification.
- Interrupted `Downloading` / `DownloadPaused` sessions restore to `DownloadPaused` only when the signed manifest re-verifies and compatible partial `.part` data exists.
- `cleanup_expired_sessions(now)` removes expired, abandoned, and corrupt session entries.

## Error Model

Phase 3 adds three explicit error classifications to `ErrorKind` / `UpdaterError`:
- `ErrorKind::Persistence` / `UpdaterError::Persistence`
- `ErrorKind::Recovery` / `UpdaterError::Recovery`
- `ErrorKind::Concurrency` / `UpdaterError::OperationInProgress`

## Integration Example

```rust
use std::sync::Arc;
use universal_updater_core::{
    GitHubReleasesProvider, Platform, PlatformTarget, Architecture,
    UpdateOrchestrator, Version,
};

# async fn run() -> universal_updater_core::Result<()> {
let provider = Arc::new(GitHubReleasesProvider::public_repo("org", "app")?);
let target = PlatformTarget::new(Platform::Android, Architecture::Arm64V8a);

let orchestrator = UpdateOrchestrator::builder(
    "com.example.app",
    Version::parse("1.0.0")?,
    target,
    "/path/to/private/updates",
)
.with_provider(provider)
// .with_trusted_keys(trusted_key_store)
.build()?;

let mut events = orchestrator.subscribe();
tokio::spawn(async move {
    while let Some(env) = events.recv().await {
        println!("[#{}] {:?} -> {:?}", env.sequence, env.state, env.event);
    }
});

orchestrator.recover_sessions(chrono::Utc::now()).await?;
if let Some(artifact) = orchestrator.run_update().await? {
    // Hand off artifact.path & metadata to OS-authorized installer.
    orchestrator.mark_installation_pending(&artifact.session_id).await?;
    // After OS installer reports success:
    orchestrator.mark_installation_completed(&artifact.session_id).await?;
}
# Ok(())
# }
```
