//! Phase 3 end-to-end integration tests for `UpdateOrchestrator`, the 14-state
//! lifecycle machine, ordered bounded events, concurrency control, and durable
//! session persistence/recovery.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use ed25519_dalek::SigningKey;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use universal_updater_core::{
    AntiReplayState, Architecture, DownloadConfig, ErrorKind, EventBus, ExistingFilePolicy,
    FileSessionStore, IntegrityFailurePolicy, MANIFEST_SCHEMA_VERSION, ManifestPayload,
    NetworkFailurePolicy, OrchestratorEvent, Platform, PlatformTarget, ProviderCapabilities,
    ReleaseAsset, ReleaseChannel, ReleaseInfo, ReleaseQuery, RetryPolicy, SESSION_SCHEMA_VERSION,
    SessionId, SessionStore, SignedManifest, TrustedKeyStore, UpdateOrchestrator, UpdatePolicy,
    UpdateProvider, UpdateState, UpdateStateMachine, UpdaterError, UrlPolicy, Version, sha256_hex,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("uu-phase3-{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn test_signing_key(seed: u8) -> (SigningKey, TrustedKeyStore) {
    let signing_key = SigningKey::from_bytes(&[seed; 32]);
    let mut store = TrustedKeyStore::new();
    store
        .add_key_bytes("key-1", &signing_key.verifying_key().to_bytes())
        .unwrap();
    (signing_key, store)
}

fn test_target() -> PlatformTarget {
    PlatformTarget::new(Platform::Android, Architecture::Arm64)
}

#[allow(clippy::too_many_arguments)]
fn make_signed_manifest(
    signing_key: &SigningKey,
    version: &str,
    channel: ReleaseChannel,
    platform: Platform,
    arch: Architecture,
    sequence: u64,
    asset_url: String,
    asset_filename: &str,
    body: &[u8],
    expires_at: DateTime<Utc>,
) -> Vec<u8> {
    let payload = ManifestPayload {
        schema_version: MANIFEST_SCHEMA_VERSION,
        app_id: "com.example.phase3".to_owned(),
        version: Version::parse(version).unwrap(),
        channel,
        min_supported_version: None,
        sequence,
        platform,
        architecture: arch,
        asset_filename: asset_filename.to_owned(),
        asset_url,
        asset_size: body.len() as u64,
        sha256: sha256_hex(body),
        published_at: Utc::now() - ChronoDuration::minutes(5),
        expires_at,
        key_id: "key-1".to_owned(),
        release_notes: Some(format!("Release {version}")),
    };
    let signed = SignedManifest::sign(payload, signing_key);
    serde_json::to_vec(&signed).unwrap()
}

struct MockProvider {
    id: String,
    release: std::result::Result<ReleaseInfo, String>,
    manifest_bytes: Option<Vec<u8>>,
    delay: Duration,
    fail_error: Option<fn() -> UpdaterError>,
    calls: Arc<AtomicUsize>,
}

impl MockProvider {
    fn with_release(release: ReleaseInfo, manifest_bytes: Option<Vec<u8>>) -> Self {
        Self {
            id: "mock".to_owned(),
            release: Ok(release),
            manifest_bytes,
            delay: Duration::ZERO,
            fail_error: None,
            calls: Arc::new(AtomicUsize::new(0)),
        }
    }

    fn failing(err_fn: fn() -> UpdaterError) -> Self {
        Self {
            id: "mock".to_owned(),
            release: Err("failing".to_owned()),
            manifest_bytes: None,
            delay: Duration::ZERO,
            fail_error: Some(err_fn),
            calls: Arc::new(AtomicUsize::new(0)),
        }
    }
}

#[async_trait]
impl UpdateProvider for MockProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_prereleases: true,
            supports_range_resume: true,
            supports_signed_manifests: true,
        }
    }

    async fn fetch_latest_release(
        &self,
        _query: &ReleaseQuery,
    ) -> universal_updater_core::Result<ReleaseInfo> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        if let Some(f) = self.fail_error {
            return Err(f());
        }
        self.release.clone().map_err(UpdaterError::ReleaseNotFound)
    }

    async fn fetch_manifest_bytes(
        &self,
        _url: &str,
        _max_bytes: u64,
    ) -> universal_updater_core::Result<Vec<u8>> {
        self.manifest_bytes
            .clone()
            .ok_or_else(|| UpdaterError::ReleaseNotFound("manifest missing".to_owned()))
    }
}

fn make_release(
    version: &str,
    is_prerelease: bool,
    manifest_url: Option<String>,
    asset_url: Option<String>,
) -> ReleaseInfo {
    let manifest_asset = manifest_url.map(|url| ReleaseAsset {
        name: "update-manifest.json".to_owned(),
        download_url: url,
        size: 512,
        content_type: Some("application/json".to_owned()),
        unsigned_digest: None,
    });
    let selected_asset = asset_url.map(|url| ReleaseAsset {
        name: "app-arm64-v8a.apk".to_owned(),
        download_url: url,
        size: 1024,
        content_type: Some("application/vnd.android.package-archive".to_owned()),
        unsigned_digest: None,
    });
    ReleaseInfo {
        provider_id: "mock".to_owned(),
        tag: format!("v{version}"),
        version: Version::parse(version).unwrap(),
        name: Some(format!("Release {version}")),
        release_notes: Some(format!("Notes for {version}")),
        is_prerelease,
        published_at: Utc::now() - ChronoDuration::minutes(10),
        html_url: None,
        assets: selected_asset.clone().into_iter().collect(),
        selected_asset,
        manifest_asset,
    }
}

async fn spawn_asset_server(body: Vec<u8>, chunk_size: usize, chunk_delay: Duration) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let body = Arc::new(body);

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let body = body.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let range_start = req.lines().find_map(|line| {
                    let lower = line.to_ascii_lowercase();
                    let rest = lower.strip_prefix("range:")?.trim();
                    let bytes = rest.strip_prefix("bytes=")?;
                    let (start, _) = bytes.split_once('-')?;
                    start.parse::<usize>().ok()
                });

                let total = body.len();
                let (status_line, slice, range_header) = match range_start {
                    Some(start) if start < total => (
                        "HTTP/1.1 206 Partial Content",
                        &body[start..],
                        format!("Content-Range: bytes {start}-{}/{total}\r\n", total - 1),
                    ),
                    _ => ("HTTP/1.1 200 OK", &body[..], String::new()),
                };

                let header = format!(
                    "{status_line}\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nETag: \"v2-etag\"\r\nContent-Length: {}\r\n{range_header}Connection: close\r\n\r\n",
                    slice.len()
                );
                if socket.write_all(header.as_bytes()).await.is_err() {
                    return;
                }
                for chunk in slice.chunks(chunk_size.max(1)) {
                    if !chunk_delay.is_zero() {
                        tokio::time::sleep(chunk_delay).await;
                    }
                    if socket.write_all(chunk).await.is_err() {
                        return;
                    }
                    let _ = socket.flush().await;
                }
            });
        }
    });

    format!("http://127.0.0.1:{}", addr.port())
}

fn build_orchestrator(
    dir: PathBuf,
    installed: &str,
    keys: TrustedKeyStore,
    policy: UpdatePolicy,
    provider: Option<Arc<dyn UpdateProvider>>,
) -> UpdateOrchestrator {
    let mut builder = UpdateOrchestrator::builder(
        "com.example.phase3",
        Version::parse(installed).unwrap(),
        test_target(),
        dir,
    )
    .with_trusted_keys(keys)
    .with_policy(policy)
    .with_url_policy(UrlPolicy::allow_loopback_http_for_tests())
    .with_download_config(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        retry_policy: RetryPolicy {
            max_retries: 1,
            initial_delay: Duration::from_millis(10),
            max_delay: Duration::from_millis(20),
        },
        progress_emit_interval: Duration::from_millis(20),
        progress_min_byte_delta: 32 * 1024,
        existing_file_policy: ExistingFilePolicy::ReuseIfVerified,
        integrity_failure_policy: IntegrityFailurePolicy::Quarantine,
        ..DownloadConfig::default()
    });
    if let Some(p) = provider {
        builder = builder.with_provider(p);
    }
    builder.build().unwrap()
}

// 1, 10, 17. Complete workflow, successful download integration, artifact handoff, and event ordering
#[tokio::test]
async fn complete_update_workflow_and_event_ordering() {
    let dir = unique_temp_dir("complete");
    let body = vec![0x42u8; 128 * 1024];
    let base = spawn_asset_server(body.clone(), 16 * 1024, Duration::from_millis(5)).await;
    let (sk, keys) = test_signing_key(7);
    let asset_url = format!("{base}/app-arm64-v8a.apk");
    let manifest_bytes = make_signed_manifest(
        &sk,
        "2.0.0",
        ReleaseChannel::Stable,
        Platform::Android,
        Architecture::Arm64,
        10,
        asset_url.clone(),
        "app-arm64-v8a.apk",
        &body,
        Utc::now() + ChronoDuration::hours(2),
    );
    let release = make_release(
        "2.0.0",
        false,
        Some(format!("{base}/update-manifest.json")),
        Some(asset_url),
    );
    let provider = Arc::new(MockProvider::with_release(release, Some(manifest_bytes)));
    let orch = build_orchestrator(
        dir.clone(),
        "1.0.0",
        keys,
        UpdatePolicy::default(),
        Some(provider),
    );

    let mut sub = orch.subscribe();
    let artifact = orch
        .run_update()
        .await
        .unwrap()
        .expect("expected update artifact");
    assert_eq!(orch.state().await, UpdateState::ReadyForInstallation);
    assert_eq!(artifact.version, Version::parse("2.0.0").unwrap());
    assert_eq!(artifact.sha256, sha256_hex(&body));
    assert_eq!(std::fs::read(&artifact.path).unwrap(), body);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&artifact.path)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o111,
            0,
            "downloaded artifact must not be executable"
        );
    }

    // Platform handoff states.
    orch.mark_installation_pending(&artifact.session_id)
        .await
        .unwrap();
    assert_eq!(orch.state().await, UpdateState::InstallationPending);
    orch.mark_installation_completed(&artifact.session_id)
        .await
        .unwrap();
    assert_eq!(orch.state().await, UpdateState::Completed);

    // Collect ordered events and verify sequence monotonicity & no raw host directory leak.
    let mut seqs = Vec::new();
    let mut kinds = Vec::new();
    let dir_str = dir.to_string_lossy().to_string();
    while let Some(env) = sub.try_recv() {
        let json = serde_json::to_string(&env.event).unwrap();
        assert!(
            !json.contains(&dir_str),
            "event payload leaked local dir: {json}"
        );
        seqs.push(env.sequence);
        let label = match env.event {
            OrchestratorEvent::UpdateCheckStarted { .. } => "check_started",
            OrchestratorEvent::ManifestVerified { .. } => "manifest_verified",
            OrchestratorEvent::UpdateCheckCompleted { .. } => "check_completed",
            OrchestratorEvent::UpdateAvailable { .. } => "update_available",
            OrchestratorEvent::DownloadStarted { .. } => "download_started",
            OrchestratorEvent::DownloadProgress { .. } => "download_progress",
            OrchestratorEvent::DownloadCompleted { .. } => "download_completed",
            OrchestratorEvent::VerificationStarted { .. } => "verification_started",
            OrchestratorEvent::VerificationCompleted { .. } => "verification_completed",
            OrchestratorEvent::UpdateReady { .. } => "update_ready",
            _ => "other",
        };
        if label != "download_progress" {
            kinds.push(label);
        }
    }
    assert!(
        seqs.windows(2).all(|w| w[0] < w[1]),
        "sequences must be strictly increasing"
    );
    assert_eq!(
        kinds,
        vec![
            "check_started",
            "manifest_verified",
            "check_completed",
            "update_available",
            "download_started",
            "download_completed",
            "verification_started",
            "verification_completed",
            "update_ready",
        ]
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// 2, 21. No-update workflow and repeated sequential checks
#[tokio::test]
async fn no_update_workflow_and_repeated_checks() {
    let dir = unique_temp_dir("no_update");
    let body = b"current-build".to_vec();
    let (sk, keys) = test_signing_key(8);
    let manifest = make_signed_manifest(
        &sk,
        "1.5.0",
        ReleaseChannel::Stable,
        Platform::Android,
        Architecture::Arm64,
        1,
        "http://127.0.0.1:9/app.apk".to_owned(),
        "app.apk",
        &body,
        Utc::now() + ChronoDuration::hours(1),
    );
    let release = make_release(
        "1.5.0",
        false,
        Some("http://127.0.0.1:9/m.json".to_owned()),
        None,
    );
    let provider = Arc::new(MockProvider::with_release(release, Some(manifest)));
    let orch = build_orchestrator(
        dir.clone(),
        "1.5.0",
        keys,
        UpdatePolicy::default(),
        Some(provider),
    );

    let mut sub = orch.subscribe();
    let first = orch.check_for_updates().await.unwrap();
    assert_eq!(first.state, UpdateState::UpToDate);
    assert!(!first.eligibility.is_available());

    let second = orch.run_update().await.unwrap();
    assert!(second.is_none());
    assert_eq!(orch.state().await, UpdateState::UpToDate);

    let mut saw_no_update = 0usize;
    while let Some(env) = sub.try_recv() {
        if matches!(env.event, OrchestratorEvent::NoUpdateAvailable { .. }) {
            saw_no_update += 1;
        }
    }
    assert_eq!(saw_no_update, 2);

    let _ = std::fs::remove_dir_all(&dir);
}

// 3 & 4. Stable vs prerelease channel selection
#[tokio::test]
async fn stable_and_prerelease_channel_selection() {
    let dir = unique_temp_dir("channels");
    let body = b"beta-build".to_vec();
    let (sk, keys) = test_signing_key(9);
    let manifest = make_signed_manifest(
        &sk,
        "2.0.0-beta.1",
        ReleaseChannel::Prerelease,
        Platform::Android,
        Architecture::Arm64,
        2,
        "http://127.0.0.1:9/beta.apk".to_owned(),
        "beta.apk",
        &body,
        Utc::now() + ChronoDuration::hours(1),
    );

    // Stable channel rejects prerelease manifest.
    let stable_orch = build_orchestrator(
        dir.clone(),
        "1.0.0",
        keys.clone(),
        UpdatePolicy {
            channel: ReleaseChannel::Stable,
            ..UpdatePolicy::default()
        },
        None,
    );
    let err = stable_orch
        .check_with_manifest(&manifest, Utc::now())
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::ManifestScopeMismatch(_)));
    assert_eq!(stable_orch.state().await, UpdateState::Failed);

    // Prerelease channel accepts it.
    let beta_orch = build_orchestrator(
        dir.clone(),
        "1.0.0",
        keys,
        UpdatePolicy {
            channel: ReleaseChannel::Prerelease,
            ..UpdatePolicy::default()
        },
        None,
    );
    let outcome = beta_orch
        .check_with_manifest(&manifest, Utc::now())
        .await
        .unwrap();
    assert_eq!(outcome.state, UpdateState::UpdateAvailable);
    assert!(outcome.eligibility.is_available());

    let _ = std::fs::remove_dir_all(&dir);
}

// 5, 6, 7, 8, 9. Invalid manifest, bad signature, expired manifest, downgrade, unsupported platform
#[tokio::test]
async fn rejects_invalid_signature_expired_downgrade_and_platform_mismatch() {
    let dir = unique_temp_dir("security_rejections");
    let body = b"payload".to_vec();
    let (sk, keys) = test_signing_key(11);
    let (wrong_sk, _) = test_signing_key(99);
    let orch = build_orchestrator(
        dir.clone(),
        "2.0.0",
        keys.clone(),
        UpdatePolicy::default(),
        None,
    );

    // Invalid manifest JSON.
    let err = orch
        .check_with_manifest(b"{not-json", Utc::now())
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::InvalidManifest(_)));

    // Signature verification failure.
    let bad_sig = make_signed_manifest(
        &wrong_sk,
        "3.0.0",
        ReleaseChannel::Stable,
        Platform::Android,
        Architecture::Arm64,
        1,
        "http://127.0.0.1:9/a.apk".to_owned(),
        "a.apk",
        &body,
        Utc::now() + ChronoDuration::hours(1),
    );
    let err = orch
        .check_with_manifest(&bad_sig, Utc::now())
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::InvalidSignature));

    // Expired manifest.
    let expired = make_signed_manifest(
        &sk,
        "3.0.0",
        ReleaseChannel::Stable,
        Platform::Android,
        Architecture::Arm64,
        1,
        "http://127.0.0.1:9/a.apk".to_owned(),
        "a.apk",
        &body,
        Utc::now() - ChronoDuration::minutes(1),
    );
    let err = orch
        .check_with_manifest(&expired, Utc::now())
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::ManifestExpired { .. }));

    // Downgrade prevention.
    let downgrade = make_signed_manifest(
        &sk,
        "1.9.0",
        ReleaseChannel::Stable,
        Platform::Android,
        Architecture::Arm64,
        1,
        "http://127.0.0.1:9/a.apk".to_owned(),
        "a.apk",
        &body,
        Utc::now() + ChronoDuration::hours(1),
    );
    let err = orch
        .check_with_manifest(&downgrade, Utc::now())
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::DowngradeRejected { .. }));

    // Unsupported platform in signed manifest.
    let wrong_platform = make_signed_manifest(
        &sk,
        "3.0.0",
        ReleaseChannel::Stable,
        Platform::Ios,
        Architecture::Arm64,
        1,
        "http://127.0.0.1:9/a.ipa".to_owned(),
        "a.ipa",
        &body,
        Utc::now() + ChronoDuration::hours(1),
    );
    let err = orch
        .check_with_manifest(&wrong_platform, Utc::now())
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::ManifestScopeMismatch(_)));

    // Unsupported platform when provider has no compatible asset (unsigned check mode).
    let no_asset_release = make_release("3.0.0", false, None, None);
    let provider = Arc::new(MockProvider::with_release(no_asset_release, None));
    let unsigned_orch = build_orchestrator(
        dir.clone(),
        "1.0.0",
        keys,
        UpdatePolicy {
            require_signed_manifest: false,
            ..UpdatePolicy::default()
        },
        Some(provider),
    );
    let err = unsigned_orch.check_for_updates().await.unwrap_err();
    assert!(matches!(err, UpdaterError::NoCompatibleAsset { .. }));

    let _ = std::fs::remove_dir_all(&dir);
}

// 11. Download cancellation stops active download cleanly and emits UpdateCancelled
#[tokio::test]
async fn cancels_active_download_cleanly() {
    let dir = unique_temp_dir("cancel");
    let body = vec![0x55u8; 256 * 1024];
    let base = spawn_asset_server(body.clone(), 8 * 1024, Duration::from_millis(25)).await;
    let (sk, keys) = test_signing_key(12);
    let asset_url = format!("{base}/slow.apk");
    let manifest = make_signed_manifest(
        &sk,
        "2.0.0",
        ReleaseChannel::Stable,
        Platform::Android,
        Architecture::Arm64,
        1,
        asset_url,
        "slow.apk",
        &body,
        Utc::now() + ChronoDuration::hours(2),
    );

    let orch = Arc::new(build_orchestrator(
        dir.clone(),
        "1.0.0",
        keys,
        UpdatePolicy::default(),
        None,
    ));
    orch.check_with_manifest(&manifest, Utc::now())
        .await
        .unwrap();
    let mut sub = orch.subscribe();

    let orch_bg = orch.clone();
    let task = tokio::spawn(async move { orch_bg.start_update().await });

    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(
        orch.cancel_session(Some("user cancelled".to_owned()))
            .await
            .unwrap()
    );
    let err = task.await.unwrap().unwrap_err();
    assert!(matches!(err, UpdaterError::Cancelled));
    assert_eq!(orch.state().await, UpdateState::Cancelled);

    let mut saw_cancelled = false;
    while let Some(env) = sub.try_recv() {
        if matches!(env.event, OrchestratorEvent::UpdateCancelled { .. }) {
            saw_cancelled = true;
        }
    }
    assert!(saw_cancelled);

    let _ = std::fs::remove_dir_all(&dir);
}

// 12. Pause -> restart recovery with new orchestrator -> resume -> ReadyForInstallation
#[tokio::test]
async fn pause_recover_and_resume_with_new_orchestrator() {
    let dir = unique_temp_dir("recover_resume");
    let body: Vec<u8> = (0..(192 * 1024)).map(|i| (i % 251) as u8).collect();
    let base = spawn_asset_server(body.clone(), 8 * 1024, Duration::from_millis(20)).await;
    let (sk, keys) = test_signing_key(13);
    let asset_url = format!("{base}/resume.apk");
    let manifest = make_signed_manifest(
        &sk,
        "2.1.0",
        ReleaseChannel::Stable,
        Platform::Android,
        Architecture::Arm64,
        5,
        asset_url,
        "resume.apk",
        &body,
        Utc::now() + ChronoDuration::hours(2),
    );

    let orch1 = Arc::new(build_orchestrator(
        dir.clone(),
        "1.0.0",
        keys.clone(),
        UpdatePolicy::default(),
        None,
    ));
    orch1
        .check_with_manifest(&manifest, Utc::now())
        .await
        .unwrap();
    let o1 = orch1.clone();
    let task = tokio::spawn(async move { o1.start_update().await });

    tokio::time::sleep(Duration::from_millis(90)).await;
    orch1.pause_download().await.unwrap();
    let err = task.await.unwrap().unwrap_err();
    assert!(matches!(err, UpdaterError::Paused));
    assert_eq!(orch1.state().await, UpdateState::DownloadPaused);
    drop(orch1);

    // Simulate process restart with a brand new orchestrator instance.
    let orch2 = build_orchestrator(dir.clone(), "1.0.0", keys, UpdatePolicy::default(), None);
    let outcomes = orch2.recover_sessions(Utc::now()).await.unwrap();
    assert!(
        outcomes
            .iter()
            .any(|o| !o.discarded && o.restored_state == UpdateState::DownloadPaused)
    );
    assert_eq!(orch2.state().await, UpdateState::DownloadPaused);

    let artifact = orch2.resume_download().await.unwrap();
    assert_eq!(orch2.state().await, UpdateState::ReadyForInstallation);
    assert_eq!(artifact.sha256, sha256_hex(&body));
    assert_eq!(std::fs::read(&artifact.path).unwrap(), body);

    let _ = std::fs::remove_dir_all(&dir);
}

// 13. Integrity verification failure never reaches ReadyForInstallation
#[tokio::test]
async fn integrity_failure_never_reaches_ready() {
    let dir = unique_temp_dir("integrity_fail");
    let expected = b"authentic-release-binary".to_vec();
    let tampered = b"CORRUPTED-release-binary".to_vec();
    let base = spawn_asset_server(tampered, 1024, Duration::ZERO).await;
    let (sk, keys) = test_signing_key(14);
    let manifest = make_signed_manifest(
        &sk,
        "2.0.0",
        ReleaseChannel::Stable,
        Platform::Android,
        Architecture::Arm64,
        1,
        format!("{base}/bad.apk"),
        "bad.apk",
        &expected,
        Utc::now() + ChronoDuration::hours(2),
    );

    let orch = build_orchestrator(dir.clone(), "1.0.0", keys, UpdatePolicy::default(), None);
    orch.check_with_manifest(&manifest, Utc::now())
        .await
        .unwrap();
    let err = orch.start_update().await.unwrap_err();
    assert!(matches!(err, UpdaterError::ChecksumMismatch { .. }));
    assert_eq!(orch.state().await, UpdateState::Failed);
    assert!(orch.verified_artifact().await.is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

// 14 & 15. Valid and invalid state machine transitions
#[test]
fn state_machine_enforces_phase3_transitions() {
    let mut sm = UpdateStateMachine::new();
    for next in [
        UpdateState::Checking,
        UpdateState::UpdateAvailable,
        UpdateState::Downloading,
        UpdateState::Verifying,
        UpdateState::Verified,
        UpdateState::ReadyForInstallation,
        UpdateState::InstallationPending,
        UpdateState::Completed,
        UpdateState::Idle,
    ] {
        sm.transition(next).unwrap();
    }

    // Cannot skip Verified -> ReadyForInstallation from Verifying.
    let mut sm2 = UpdateStateMachine::new();
    sm2.transition(UpdateState::Checking).unwrap();
    sm2.transition(UpdateState::UpdateAvailable).unwrap();
    sm2.transition(UpdateState::Downloading).unwrap();
    sm2.transition(UpdateState::Verifying).unwrap();
    assert!(sm2.transition(UpdateState::ReadyForInstallation).is_err());
    assert!(sm2.transition(UpdateState::Completed).is_err());

    // Failed verification can never jump to ReadyForInstallation or Completed.
    sm2.fail(&UpdaterError::InvalidSignature).unwrap();
    assert!(sm2.transition(UpdateState::ReadyForInstallation).is_err());
    assert!(sm2.transition(UpdateState::Completed).is_err());
}

// 16. Concurrent conflicting check_for_updates returns OperationInProgress
#[tokio::test]
async fn rejects_concurrent_conflicting_operations() {
    let dir = unique_temp_dir("concurrent");
    let (_, keys) = test_signing_key(15);
    let release = make_release(
        "2.0.0",
        false,
        None,
        Some("http://127.0.0.1:9/app.apk".to_owned()),
    );
    let mut provider = MockProvider::with_release(release, None);
    provider.delay = Duration::from_millis(120);
    let orch = Arc::new(build_orchestrator(
        dir.clone(),
        "1.0.0",
        keys,
        UpdatePolicy {
            require_signed_manifest: false,
            ..UpdatePolicy::default()
        },
        Some(Arc::new(provider)),
    ));

    let o1 = orch.clone();
    let o2 = orch.clone();
    let t1 = tokio::spawn(async move { o1.check_for_updates().await });
    tokio::time::sleep(Duration::from_millis(20)).await;
    let err = o2.check_for_updates().await.unwrap_err();
    assert!(matches!(err, UpdaterError::OperationInProgress(_)));
    assert_eq!(err.kind(), ErrorKind::Concurrency);

    let res = t1.await.unwrap();
    assert!(res.is_ok());

    let _ = std::fs::remove_dir_all(&dir);
}

// 18. Subscriber cancellation and bounded queue lag handling
#[tokio::test]
async fn subscriber_cancellation_and_bounded_bus() {
    let bus = EventBus::new(2);
    let sub1 = bus.subscribe();
    let mut sub2 = bus.subscribe();
    assert_eq!(bus.subscriber_count(), 2);
    sub1.unsubscribe();
    assert_eq!(bus.subscriber_count(), 1);

    for i in 0..5u64 {
        bus.emit(
            Some(SessionId::new(format!("s-{i}"))),
            UpdateState::Checking,
            OrchestratorEvent::UpdateCheckStarted {
                provider_id: "mock".to_owned(),
                channel: ReleaseChannel::Stable,
            },
        );
    }
    let received = sub2.try_recv();
    assert!(received.is_some());
    assert!(
        sub2.dropped_count() >= 1,
        "bounded bus should report dropped events"
    );
}

// 19, 20, 23. Persistence recovery revalidates tampered artifact, handles corrupt files, cleans expired
#[tokio::test]
async fn recovery_revalidates_artifacts_handles_corrupt_and_cleans_expired() {
    let dir = unique_temp_dir("persistence");
    let body = b"real-verified-apk-bytes".to_vec();
    let base = spawn_asset_server(body.clone(), 1024, Duration::ZERO).await;
    let (sk, keys) = test_signing_key(16);
    let manifest = make_signed_manifest(
        &sk,
        "2.0.0",
        ReleaseChannel::Stable,
        Platform::Android,
        Architecture::Arm64,
        1,
        format!("{base}/app.apk"),
        "app.apk",
        &body,
        Utc::now() + ChronoDuration::hours(2),
    );

    let orch1 = build_orchestrator(
        dir.clone(),
        "1.0.0",
        keys.clone(),
        UpdatePolicy::default(),
        None,
    );
    orch1
        .check_with_manifest(&manifest, Utc::now())
        .await
        .unwrap();
    let artifact = orch1.start_update().await.unwrap();

    // Write a corrupt session file into .sessions/.
    let sessions_dir = dir.join(".sessions");
    std::fs::write(sessions_dir.join("bad-one.session.json"), b"{corrupt").unwrap();

    // Tamper with the on-disk verified artifact before restart.
    std::fs::write(&artifact.path, b"TAMPERED-bytes-on-disk!").unwrap();

    let orch2 = build_orchestrator(
        dir.clone(),
        "1.0.0",
        keys.clone(),
        UpdatePolicy::default(),
        None,
    );
    let outcomes = orch2.recover_sessions(Utc::now()).await.unwrap();
    assert!(
        outcomes
            .iter()
            .any(|o| o.discarded && o.reason.contains("corrupt"))
    );
    assert!(
        outcomes
            .iter()
            .any(|o| o.discarded && o.reason.contains("integrity re-verification"))
    );
    assert_eq!(orch2.state().await, UpdateState::Idle);
    assert!(orch2.verified_artifact().await.is_none());

    // Create an expired session and verify cleanup_expired_sessions removes it.
    let store = FileSessionStore::new(sessions_dir);
    let now = Utc::now();
    store
        .save(&universal_updater_core::PersistedUpdateSession {
            schema_version: SESSION_SCHEMA_VERSION,
            session_id: SessionId::new("expired-session"),
            app_id: "com.example.phase3".to_owned(),
            target: test_target(),
            target_version: Some(Version::parse("2.0.0").unwrap()),
            channel: ReleaseChannel::Stable,
            mandatory: false,
            selected_asset_filename: None,
            selected_asset_size: None,
            download_id: None,
            download_status: None,
            state: UpdateState::Cancelled,
            signed_manifest_json: None,
            verified_artifact: None,
            anti_replay: AntiReplayState::new(),
            last_error: None,
            created_at: now - ChronoDuration::days(10),
            updated_at: now - ChronoDuration::days(10),
            expires_at: now - ChronoDuration::days(1),
        })
        .await
        .unwrap();

    let report = orch2.cleanup_expired_sessions(now).await.unwrap();
    assert_eq!(report.expired_removed, 1);

    let _ = std::fs::remove_dir_all(&dir);
}

// 22. Error propagation emits UpdateFailed event and transitions to Failed
#[tokio::test]
async fn error_propagation_emits_update_failed() {
    let dir = unique_temp_dir("error_prop");
    let (_, keys) = test_signing_key(17);
    let provider = Arc::new(MockProvider::failing(|| UpdaterError::ServerError {
        status: 503,
        message: "service unavailable".to_owned(),
    }));
    let orch = build_orchestrator(
        dir.clone(),
        "1.0.0",
        keys,
        UpdatePolicy {
            on_network_failure: NetworkFailurePolicy::ReturnError,
            ..UpdatePolicy::default()
        },
        Some(provider),
    );
    let mut sub = orch.subscribe();
    let err = orch.check_for_updates().await.unwrap_err();
    assert!(matches!(err, UpdaterError::ServerError { status: 503, .. }));
    assert_eq!(orch.state().await, UpdateState::Failed);

    let mut saw_failed = false;
    while let Some(env) = sub.try_recv() {
        if let OrchestratorEvent::UpdateFailed {
            kind, retryable, ..
        } = env.event
        {
            assert_eq!(kind, "server");
            assert!(retryable);
            saw_failed = true;
        }
    }
    assert!(saw_failed);

    let _ = std::fs::remove_dir_all(&dir);
}
