//! Integration tests for GitHubReleasesProvider, DownloadEngine, and Updater.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::Utc;
use ed25519_dalek::SigningKey;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use universal_updater_core::{
    AntiReplayState, Architecture, CancellationToken, DownloadConfig, DownloadEngine,
    DownloadProgress, DownloadRequest, GitHubReleasesConfig, GitHubReleasesProvider,
    MANIFEST_SCHEMA_VERSION, ManifestPayload, NetworkFailurePolicy, Platform, PlatformTarget,
    ReleaseChannel, ReleaseQuery, RetryPolicy, SignedManifest, StorageSpaceChecker,
    TrustedKeyStore, UpdateEvent, UpdatePolicy, UpdateProvider, UpdateState, Updater, UpdaterError,
    UrlPolicy, Version, sha256_hex,
};

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("uu_test_{label}_{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct MockResponse {
    status: u16,
    reason: &'static str,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
    truncate_after: Option<usize>,
    delay: Option<Duration>,
}

impl MockResponse {
    fn ok(content_type: &'static str, body: Vec<u8>) -> Self {
        Self {
            status: 200,
            reason: "OK",
            headers: vec![("Content-Type", content_type.to_owned())],
            body,
            truncate_after: None,
            delay: None,
        }
    }
}

async fn spawn_http_server<F>(handler: F) -> String
where
    F: Fn(usize, String) -> MockResponse + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = Arc::new(handler);
    let counter = Arc::new(AtomicUsize::new(0));

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let h = handler.clone();
            let c = counter.clone();
            tokio::spawn(async move {
                let mut req_buf = vec![0u8; 8192];
                let n = socket.read(&mut req_buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&req_buf[..n]).into_owned();
                let idx = c.fetch_add(1, Ordering::SeqCst);
                let resp = h(idx, req);

                if let Some(d) = resp.delay {
                    tokio::time::sleep(d).await;
                }

                let mut head = format!("HTTP/1.1 {} {}\r\n", resp.status, resp.reason);
                for (k, v) in resp.headers {
                    head.push_str(&format!("{k}: {v}\r\n"));
                }
                head.push_str(&format!("Content-Length: {}\r\n", resp.body.len()));
                head.push_str("Connection: close\r\n\r\n");

                if socket.write_all(head.as_bytes()).await.is_err() {
                    return;
                }

                match resp.truncate_after {
                    Some(limit) => {
                        let end = limit.min(resp.body.len());
                        let _ = socket.write_all(&resp.body[..end]).await;
                        let _ = socket.flush().await;
                        // Abruptly close without sending remaining bytes.
                    }
                    None => {
                        let _ = socket.write_all(&resp.body).await;
                        let _ = socket.flush().await;
                    }
                }
            });
        }
    });

    format!("http://127.0.0.1:{}", addr.port())
}

// 5, 6, 20. GitHubReleasesProvider: stable, prerelease promotion, rate limit, 404, 500, malformed JSON, token scoping
#[tokio::test]
async fn github_provider_handles_stable_prerelease_and_errors() {
    let base = spawn_http_server(|_idx, req| {
        if req.contains("/releases/latest") {
            let body = r#"{
                "tag_name": "v1.4.0",
                "name": "Stable 1.4.0",
                "body": "Stable notes",
                "draft": false,
                "prerelease": false,
                "published_at": "2026-06-01T10:00:00Z",
                "assets": [
                    {
                        "name": "app-1.4.0-arm64.apk",
                        "browser_download_url": "http://127.0.0.1/app-1.4.0-arm64.apk",
                        "size": 100
                    }
                ]
            }"#;
            MockResponse::ok("application/json", body.as_bytes().to_vec())
        } else if req.contains("/releases?per_page=30") {
            // Stable 2.0.0 has caught up to 2.0.0-beta.1 -> stable must win!
            let body = r#"[
                {
                    "tag_name": "v2.0.0-beta.1",
                    "draft": false,
                    "prerelease": true,
                    "published_at": "2026-05-01T10:00:00Z",
                    "assets": []
                },
                {
                    "tag_name": "v2.0.0",
                    "draft": false,
                    "prerelease": false,
                    "published_at": "2026-06-01T10:00:00Z",
                    "assets": []
                },
                {
                    "tag_name": "v9.9.9",
                    "draft": true,
                    "prerelease": false,
                    "published_at": "2026-06-02T10:00:00Z",
                    "assets": []
                }
            ]"#;
            MockResponse::ok("application/json", body.as_bytes().to_vec())
        } else {
            MockResponse {
                status: 404,
                reason: "Not Found",
                headers: vec![],
                body: b"{}".to_vec(),
                truncate_after: None,
                delay: None,
            }
        }
    })
    .await;

    let provider = GitHubReleasesProvider::new(
        GitHubReleasesConfig::new("Senior-Toasty", "UniversalUpdater")
            .with_api_base_url(&base)
            .with_url_policy(UrlPolicy::allow_loopback_http_for_tests()),
    )
    .unwrap();

    let target = PlatformTarget::new(Platform::Android, Architecture::Arm64);
    let stable = provider
        .fetch_latest_release(&ReleaseQuery::new(ReleaseChannel::Stable, target.clone()))
        .await
        .unwrap();
    assert_eq!(stable.version, Version::parse("1.4.0").unwrap());
    assert!(!stable.is_prerelease);

    let pre = provider
        .fetch_latest_release(&ReleaseQuery::new(ReleaseChannel::Prerelease, target))
        .await
        .unwrap();
    // Draft 9.9.9 ignored, stable 2.0.0 chosen over 2.0.0-beta.1.
    assert_eq!(pre.version, Version::parse("2.0.0").unwrap());
    assert!(!pre.is_prerelease);

    // Rate limit 403/429 handling.
    let rl_base = spawn_http_server(|_idx, _req| MockResponse {
        status: 403,
        reason: "Forbidden",
        headers: vec![
            ("x-ratelimit-remaining", "0".to_owned()),
            ("Retry-After", "42".to_owned()),
        ],
        body: b"{}".to_vec(),
        truncate_after: None,
        delay: None,
    })
    .await;
    let rl_provider = GitHubReleasesProvider::new(
        GitHubReleasesConfig::new("org", "repo")
            .with_api_base_url(&rl_base)
            .with_url_policy(UrlPolicy::allow_loopback_http_for_tests()),
    )
    .unwrap();
    let err = rl_provider
        .fetch_latest_release(&ReleaseQuery::new(
            ReleaseChannel::Stable,
            PlatformTarget::new(Platform::Linux, Architecture::X86_64),
        ))
        .await
        .unwrap_err();
    assert!(
        matches!(err, UpdaterError::RateLimited { retry_after: Some(d) } if d == Duration::from_secs(42))
    );
    assert!(err.is_retryable());

    // Malformed JSON handling.
    let bad_json_base = spawn_http_server(|_idx, _req| {
        MockResponse::ok("application/json", b"{not valid json".to_vec())
    })
    .await;
    let bad_provider = GitHubReleasesProvider::new(
        GitHubReleasesConfig::new("org", "repo")
            .with_api_base_url(&bad_json_base)
            .with_url_policy(UrlPolicy::allow_loopback_http_for_tests()),
    )
    .unwrap();
    let err = bad_provider
        .fetch_latest_release(&ReleaseQuery::new(
            ReleaseChannel::Stable,
            PlatformTarget::new(Platform::Linux, Architecture::X86_64),
        ))
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::MalformedResponse(_)));
}

// Ensure Bearer token is NOT sent to a different origin (e.g., asset/manifest CDN).
#[tokio::test]
async fn github_provider_does_not_leak_token_cross_origin() {
    let seen_auth = Arc::new(AtomicUsize::new(0));
    let seen_auth_clone = seen_auth.clone();
    let other_origin = spawn_http_server(move |_idx, req| {
        if req.to_ascii_lowercase().contains("authorization:") {
            seen_auth_clone.fetch_add(1, Ordering::SeqCst);
        }
        MockResponse::ok("application/json", b"{}".to_vec())
    })
    .await;

    let provider = GitHubReleasesProvider::new(
        GitHubReleasesConfig::new("org", "repo")
            .with_api_base_url("http://localhost:9")
            .with_access_token("super-secret-token")
            .with_url_policy(UrlPolicy::allow_loopback_http_for_tests()),
    )
    .unwrap();

    let _ = provider
        .fetch_manifest_bytes(&format!("{other_origin}/manifest.json"), 1024)
        .await
        .unwrap();
    assert_eq!(seen_auth.load(Ordering::SeqCst), 0);
}

// 13. Corrupted download & HTML response detection (no retry on HTML / 4xx)
#[tokio::test]
async fn download_rejects_corrupted_hash_and_html_without_retrying() {
    let dir = unique_temp_dir("corrupt");
    let true_payload = b"legitimate binary bytes".to_vec();
    let expected_hash = sha256_hex(&true_payload);

    let corrupt_base = spawn_http_server(|_idx, _req| {
        MockResponse::ok(
            "application/octet-stream",
            b"corrupted binary bytes!".to_vec(),
        )
    })
    .await;

    let engine = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        retry_policy: RetryPolicy {
            max_retries: 2,
            initial_delay: Duration::from_millis(5),
            max_delay: Duration::from_millis(20),
        },
        ..DownloadConfig::default()
    })
    .unwrap();

    let req = DownloadRequest {
        url: format!("{corrupt_base}/app.apk"),
        filename: "app.apk".to_owned(),
        destination_dir: dir.clone(),
        expected_size: Some(true_payload.len() as u64),
        expected_sha256: expected_hash.clone(),
        cleanup_on_cancel: true,
    };
    let err = engine
        .download(&req, CancellationToken::new(), |_| {})
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::ChecksumMismatch { .. }));
    assert!(!dir.join("app.apk").exists());
    assert!(!dir.join("app.apk.part").exists());

    // HTML error page stops immediately without retrying.
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_clone = attempts.clone();
    let html_base = spawn_http_server(move |_idx, _req| {
        attempts_clone.fetch_add(1, Ordering::SeqCst);
        MockResponse::ok(
            "text/html; charset=utf-8",
            b"<html><body>Sign in</body></html>".to_vec(),
        )
    })
    .await;
    let html_req = DownloadRequest {
        url: format!("{html_base}/app.apk"),
        filename: "html.apk".to_owned(),
        destination_dir: dir.clone(),
        expected_size: None,
        expected_sha256: expected_hash,
        cleanup_on_cancel: true,
    };
    let err = engine
        .download(&html_req, CancellationToken::new(), |_| {})
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::UnexpectedHtmlResponse));
    assert_eq!(attempts.load(Ordering::SeqCst), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

// 14 & 15. Interrupted download resumes via Range/If-Range and retries succeed within bounded attempts
#[tokio::test]
async fn download_resumes_interrupted_stream_and_retries_server_errors() {
    let dir = unique_temp_dir("resume");
    let full_body: Vec<u8> = (0..10_000).map(|i| (i % 251) as u8).collect();
    let expected_hash = sha256_hex(&full_body);
    let body_clone = full_body.clone();
    let saw_range = Arc::new(AtomicUsize::new(0));
    let saw_range_clone = saw_range.clone();

    let base = spawn_http_server(move |idx, req| match idx {
        // Attempt 1: transient 503 error.
        0 => MockResponse {
            status: 503,
            reason: "Service Unavailable",
            headers: vec![],
            body: Vec::new(),
            truncate_after: None,
            delay: None,
        },
        // Attempt 2: send first 4000 bytes with ETag then truncate mid-stream.
        1 => MockResponse {
            status: 200,
            reason: "OK",
            headers: vec![
                ("Content-Type", "application/octet-stream".to_owned()),
                ("ETag", "\"v1-abc\"".to_owned()),
            ],
            body: body_clone.clone(),
            truncate_after: Some(4000),
            delay: None,
        },
        // Attempt 3: honor Range: bytes=4000- and return 206 Partial Content.
        _ => {
            if req.contains("range: bytes=4000-") || req.contains("Range: bytes=4000-") {
                saw_range_clone.fetch_add(1, Ordering::SeqCst);
                MockResponse {
                    status: 206,
                    reason: "Partial Content",
                    headers: vec![
                        ("Content-Type", "application/octet-stream".to_owned()),
                        ("ETag", "\"v1-abc\"".to_owned()),
                        (
                            "Content-Range",
                            format!("bytes 4000-{}/{}", body_clone.len() - 1, body_clone.len()),
                        ),
                    ],
                    body: body_clone[4000..].to_vec(),
                    truncate_after: None,
                    delay: None,
                }
            } else {
                MockResponse::ok("application/octet-stream", body_clone.clone())
            }
        }
    })
    .await;

    let engine = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        retry_policy: RetryPolicy {
            max_retries: 3,
            initial_delay: Duration::from_millis(5),
            max_delay: Duration::from_millis(20),
        },
        ..DownloadConfig::default()
    })
    .unwrap();

    let progress_events = Arc::new(std::sync::Mutex::new(Vec::<DownloadProgress>::new()));
    let progress_clone = progress_events.clone();
    let req = DownloadRequest {
        url: format!("{base}/bundle.bin"),
        filename: "bundle.bin".to_owned(),
        destination_dir: dir.clone(),
        expected_size: Some(full_body.len() as u64),
        expected_sha256: expected_hash.clone(),
        cleanup_on_cancel: true,
    };

    let result = engine
        .download(&req, CancellationToken::new(), move |p| {
            progress_clone.lock().unwrap().push(p);
        })
        .await
        .unwrap();

    assert_eq!(result.sha256, expected_hash);
    assert_eq!(result.size, full_body.len() as u64);
    assert!(result.resumed);
    assert!(!result.reused_existing);
    assert_eq!(saw_range.load(Ordering::SeqCst), 1);
    assert!(!progress_events.lock().unwrap().is_empty());

    // Calling again reuses the verified file without redownloading.
    let reused = engine
        .download(&req, CancellationToken::new(), |_| {})
        .await
        .unwrap();
    assert!(reused.reused_existing);

    let _ = std::fs::remove_dir_all(&dir);
}

// 16. Cancellation cleans up partial files
#[tokio::test]
async fn download_cancellation_cleans_up_partial_file() {
    let dir = unique_temp_dir("cancel");
    let body = vec![42u8; 4096];
    let expected_hash = sha256_hex(&body);
    let base = spawn_http_server(move |_idx, _req| MockResponse {
        status: 200,
        reason: "OK",
        headers: vec![("Content-Type", "application/octet-stream".to_owned())],
        body: body.clone(),
        truncate_after: None,
        delay: Some(Duration::from_millis(250)),
    })
    .await;

    let engine = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        ..DownloadConfig::default()
    })
    .unwrap();

    let token = CancellationToken::new();
    let token_clone = token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(40)).await;
        token_clone.cancel();
    });

    let req = DownloadRequest {
        url: format!("{base}/slow.bin"),
        filename: "slow.bin".to_owned(),
        destination_dir: dir.clone(),
        expected_size: Some(4096),
        expected_sha256: expected_hash,
        cleanup_on_cancel: true,
    };

    let err = engine.download(&req, token, |_| {}).await.unwrap_err();
    assert!(matches!(err, UpdaterError::Cancelled));
    assert!(!dir.join("slow.bin").exists());
    assert!(!dir.join("slow.bin.part").exists());

    let _ = std::fs::remove_dir_all(&dir);
}

struct LowSpaceChecker(u64);
impl StorageSpaceChecker for LowSpaceChecker {
    fn available_bytes(&self, _dir: &std::path::Path) -> universal_updater_core::Result<u64> {
        Ok(self.0)
    }
}

#[tokio::test]
async fn download_reports_insufficient_storage() {
    let dir = unique_temp_dir("storage");
    let engine = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        ..DownloadConfig::default()
    })
    .unwrap()
    .with_storage_checker(Arc::new(LowSpaceChecker(50)));

    let req = DownloadRequest {
        url: "http://127.0.0.1:9/big.apk".to_owned(),
        filename: "big.apk".to_owned(),
        destination_dir: dir.clone(),
        expected_size: Some(1024),
        expected_sha256: sha256_hex(b"placeholder"),
        cleanup_on_cancel: true,
    };
    let err = engine
        .download(&req, CancellationToken::new(), |_| {})
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        UpdaterError::InsufficientStorage {
            required: 1024,
            available: 50
        }
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

// End-to-end Updater facade test: check signed manifest -> download -> verify -> events
#[tokio::test]
async fn updater_end_to_end_manifest_download_and_verify() {
    let dir = unique_temp_dir("e2e");
    let payload_bytes = b"REAL-RELEASE-ARTIFACT-BYTES-v2.0.0".to_vec();
    let expected_hash = sha256_hex(&payload_bytes);
    let body_clone = payload_bytes.clone();

    let base = spawn_http_server(move |_idx, _req| {
        MockResponse::ok("application/octet-stream", body_clone.clone())
    })
    .await;

    let signing_key = SigningKey::from_bytes(&[42u8; 32]);
    let mut keys = TrustedKeyStore::new();
    keys.add_key("release-key-1", signing_key.verifying_key())
        .unwrap();

    let now = Utc::now();
    let manifest_payload = ManifestPayload {
        schema_version: MANIFEST_SCHEMA_VERSION,
        app_id: "com.example.e2e".to_owned(),
        version: Version::parse("2.0.0").unwrap(),
        channel: ReleaseChannel::Stable,
        min_supported_version: Some(Version::parse("1.5.0").unwrap()),
        sequence: 1,
        platform: Platform::Linux,
        architecture: Architecture::X86_64,
        asset_filename: "demo-2.0.0-linux-x86_64.AppImage".to_owned(),
        asset_url: format!("{base}/demo-2.0.0-linux-x86_64.AppImage"),
        asset_size: payload_bytes.len() as u64,
        sha256: expected_hash.clone(),
        published_at: now - chrono::Duration::seconds(10),
        expires_at: now + chrono::Duration::days(1),
        key_id: "release-key-1".to_owned(),
        release_notes: Some("Major release".to_owned()),
    };
    let signed_json =
        serde_json::to_vec(&SignedManifest::sign(manifest_payload, &signing_key)).unwrap();

    let updater = Updater::builder(
        "com.example.e2e",
        Version::parse("1.0.0").unwrap(),
        PlatformTarget::new(Platform::Linux, Architecture::X86_64),
        &dir,
    )
    .with_trusted_keys(keys)
    .with_policy(UpdatePolicy {
        on_offline: NetworkFailurePolicy::UseCachedRelease,
        ..UpdatePolicy::default()
    })
    .with_url_policy(UrlPolicy::allow_loopback_http_for_tests())
    .with_anti_replay_state(AntiReplayState::new())
    .build()
    .unwrap();

    let mut events = updater.subscribe();
    let (verified, eligibility) = updater
        .check_with_manifest(&signed_json, now)
        .await
        .unwrap();
    assert!(eligibility.is_mandatory());
    assert_eq!(updater.state().await, UpdateState::UpdateAvailable);
    assert_eq!(
        updater
            .export_anti_replay_state()
            .await
            .last_verified_sequence,
        1
    );

    let dl = updater.download_verified_update(&verified).await.unwrap();
    assert_eq!(updater.state().await, UpdateState::Verified);
    assert_eq!(dl.sha256, expected_hash);
    assert!(dl.path.exists());

    // Confirm AssetVerified event was broadcast.
    let mut saw_verified = false;
    while let Ok(evt) = events.try_recv() {
        if matches!(evt, UpdateEvent::AssetVerified { .. }) {
            saw_verified = true;
        }
    }
    assert!(saw_verified);

    let _ = std::fs::remove_dir_all(&dir);
}
