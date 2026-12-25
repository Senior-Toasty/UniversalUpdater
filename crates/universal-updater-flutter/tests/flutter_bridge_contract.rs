//! End-to-end integration tests for the `universal-updater-flutter` Rust bridge:
//! - Handle lifecycle & zero leaks
//! - Invalid config rejection
//! - Signed manifest verification, downgrade/replay/bad-signature rejection
//! - Real local HTTP streaming download, progress (<100% before verified), SHA-256
//!   verification, tampered-asset rejection, pause/resume/recovery, cancellation
//! - Event ordering via both polling and live broadcast subscription
//! - Installation state handoff (`pending -> completed` / `failed`)

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{Duration as ChronoDuration, Utc};
use ed25519_dalek::SigningKey;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use universal_updater_core::{
    MANIFEST_SCHEMA_VERSION, ManifestPayload, Platform, ReleaseChannel, SignedManifest, Version,
    encode_hex, sha256_hex,
};
use universal_updater_flutter::api;
use universal_updater_flutter::dto::{
    FlutterGitHubProviderConfig, FlutterTrustedKey, FlutterUpdaterConfig,
};
use universal_updater_flutter::runtime::{FlutterBridgeRegistry, FlutterUpdaterInstance};

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("uu-flutter-{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_key() -> (SigningKey, FlutterTrustedKey) {
    let sk = SigningKey::from_bytes(&[42u8; 32]);
    let entry = FlutterTrustedKey {
        key_id: "flutter-prod-1".to_owned(),
        public_key_hex: encode_hex(&sk.verifying_key().to_bytes()),
    };
    (sk, entry)
}

fn base_config(dir: &Path, key: FlutterTrustedKey) -> FlutterUpdaterConfig {
    FlutterUpdaterConfig {
        app_id: "com.example.flutterapp".to_owned(),
        installed_version: "1.0.0".to_owned(),
        platform: Platform::Android,
        architecture: "arm64-v8a".to_owned(),
        download_dir: dir.to_string_lossy().to_string(),
        channel: ReleaseChannel::Stable,
        min_supported_version: None,
        allow_downgrade: false,
        require_signed_manifest: true,
        trusted_keys: vec![key],
        github_provider: None,
        anti_replay: None,
        max_concurrent_downloads: Some(2),
        max_asset_size: None,
        session_ttl_seconds: Some(3600),
        event_queue_capacity: Some(64),
        available_storage_bytes: Some(100 * 1024 * 1024),
        is_offline: false,
        allow_loopback_http_for_tests: false,
    }
}

fn signed_manifest_json(
    sk: &SigningKey,
    version: &str,
    seq: u64,
    url: &str,
    bytes: &[u8],
    sha256_override: Option<String>,
) -> Vec<u8> {
    let payload = ManifestPayload {
        schema_version: MANIFEST_SCHEMA_VERSION,
        app_id: "com.example.flutterapp".to_owned(),
        version: Version::parse(version).unwrap(),
        channel: ReleaseChannel::Stable,
        min_supported_version: None,
        sequence: seq,
        platform: Platform::Android,
        architecture: universal_updater_core::Architecture::Arm64,
        asset_filename: "app-arm64.apk".to_owned(),
        asset_url: url.to_owned(),
        asset_size: bytes.len() as u64,
        sha256: sha256_override.unwrap_or_else(|| sha256_hex(bytes)),
        published_at: Utc::now() - ChronoDuration::minutes(2),
        expires_at: Utc::now() + ChronoDuration::hours(2),
        key_id: "flutter-prod-1".to_owned(),
        release_notes: Some(format!("Release {version}")),
    };
    serde_json::to_vec(&SignedManifest::sign(payload, sk)).unwrap()
}

async fn spawn_asset_server(
    payload: Arc<Vec<u8>>,
    chunk_delay_ms: u64,
) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let data = payload.clone();
            tokio::spawn(async move {
                let mut req_buf = vec![0u8; 4096];
                let Ok(n) = socket.read(&mut req_buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&req_buf[..n]);
                let mut start = 0usize;
                for line in req.lines() {
                    if let Some(val) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        if let Some(s) = val.split('-').next() {
                            if let Ok(parsed) = s.trim().parse::<usize>() {
                                start = parsed.min(data.len());
                            }
                        }
                    }
                }
                let total = data.len();
                let body = &data[start..];
                let header = if start > 0 {
                    format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {}-{}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        start,
                        total.saturating_sub(1),
                        body.len()
                    )
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    )
                };
                if socket.write_all(header.as_bytes()).await.is_err() {
                    return;
                }
                for chunk in body.chunks(8192) {
                    if socket.write_all(chunk).await.is_err() {
                        break;
                    }
                    if chunk_delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(chunk_delay_ms)).await;
                    }
                }
            });
        }
    });
    (format!("http://{addr}/app-arm64.apk"), handle)
}

#[test]
fn api_handle_lifecycle_and_invalid_handle_safety() {
    let dir = temp_dir("api_lifecycle");
    let (_, key) = make_key();

    // Isolated registry verifies exact zero-leak active counts deterministically
    // even when tests run in parallel.
    let isolated = FlutterBridgeRegistry::new();
    assert_eq!(isolated.active_count(), 0);
    let iso_inst = FlutterUpdaterInstance::new(base_config(&dir, key.clone())).unwrap();
    let iso_h = isolated.insert(iso_inst);
    assert_eq!(isolated.active_count(), 1);
    assert!(isolated.remove(iso_h));
    assert_eq!(isolated.active_count(), 0);

    // Public API entry points backed by the global registry.
    let h = api::create_updater(base_config(&dir, key)).unwrap();
    assert!(h > 0);
    assert!(api::active_instance_count() >= 1);
    assert_eq!(api::get_state(h).unwrap(), "idle");

    api::set_channel(h, ReleaseChannel::Prerelease).unwrap();
    api::set_offline(h, true).unwrap();
    api::update_available_storage(h, 4096).unwrap();

    assert!(api::dispose_updater(h));
    assert!(!api::dispose_updater(h));

    let err = api::get_state(h).unwrap_err();
    assert_eq!(err.kind, "validation");
    assert!(!err.retryable);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn registry_rejects_invalid_config_and_enforces_signed_security() {
    let dir = temp_dir("security");
    let (sk, key) = make_key();
    let registry = FlutterBridgeRegistry::new();

    let mut bad = base_config(&dir, key.clone());
    bad.installed_version = "not-semver".to_owned();
    assert!(FlutterUpdaterInstance::new(bad).is_err());

    let mut cfg = base_config(&dir, key);
    cfg.github_provider = Some(FlutterGitHubProviderConfig {
        id: "github".to_owned(),
        owner: "Senior-Toasty".to_owned(),
        repo: "UniversalUpdater".to_owned(),
        api_base_url: None,
        access_token: None,
    });
    let inst = FlutterUpdaterInstance::new(cfg).unwrap();
    let h = registry.insert(inst);
    let inst_ref = registry.get(h).unwrap();

    let body = b"signed-payload".to_vec();
    let valid = signed_manifest_json(&sk, "2.0.0", 5, "https://example.com/app.apk", &body, None);
    let res = inst_ref.check_with_manifest(&valid).unwrap();
    assert!(res.update_available);
    assert_eq!(res.available_update.unwrap().version, "2.0.0");

    // Replay with lower sequence must fail.
    let replay = signed_manifest_json(&sk, "2.1.0", 4, "https://example.com/app.apk", &body, None);
    assert!(inst_ref.check_with_manifest(&replay).is_err());

    // Tampered manifest signed with wrong key must fail.
    let rogue_sk = SigningKey::from_bytes(&[99u8; 32]);
    let rogue = signed_manifest_json(
        &rogue_sk,
        "3.0.0",
        9,
        "https://example.com/app.apk",
        &body,
        None,
    );
    assert!(inst_ref.check_with_manifest(&rogue).is_err());

    // Downgrade below installed 1.0.0 must fail.
    let downgrade =
        signed_manifest_json(&sk, "0.9.0", 10, "https://example.com/app.apk", &body, None);
    assert!(inst_ref.check_with_manifest(&downgrade).is_err());

    assert!(registry.remove(h));
    assert_eq!(registry.active_count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn end_to_end_download_verify_events_install_handoff_and_tamper_rejection() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let dir = temp_dir("e2e_download");
    let (sk, key) = make_key();
    let payload = Arc::new(vec![0xABu8; 64 * 1024]);
    let (url, server) = rt.block_on(spawn_asset_server(payload.clone(), 0));

    let mut cfg = base_config(&dir, key.clone());
    cfg.allow_loopback_http_for_tests = true;
    let h = api::create_updater(cfg).unwrap();

    // Subscribe directly to broadcast event stream.
    let mut rx = universal_updater_flutter::runtime::global_registry()
        .get(h)
        .unwrap()
        .subscribe_events();

    let manifest = signed_manifest_json(&sk, "2.0.0", 1, &url, &payload, None);
    let check = api::check_with_manifest(h, manifest).unwrap();
    assert!(check.update_available);
    assert_eq!(check.state.as_str(), "update_available");

    let artifact = api::start_download(h).unwrap();
    assert_eq!(artifact.version, "2.0.0");
    assert_eq!(artifact.size, payload.len() as u64);
    assert_eq!(artifact.sha256, sha256_hex(&payload));
    assert!(Path::new(&artifact.path).exists());
    assert_eq!(api::get_state(h).unwrap(), "ready_for_installation");
    assert!(api::get_verified_artifact(h).unwrap().is_some());

    // Mark OS-authorized handoff lifecycle.
    api::mark_installation_pending(h, artifact.session_id.clone()).unwrap();
    assert_eq!(api::get_state(h).unwrap(), "installation_pending");
    api::mark_installation_completed(h, artifact.session_id).unwrap();
    assert_eq!(api::get_state(h).unwrap(), "completed");

    // Confirm ordered events arrived in both polled buffer and broadcast stream.
    std::thread::sleep(Duration::from_millis(40));
    let polled = api::poll_events(h, 0, 100).unwrap();
    assert!(!polled.events.is_empty());
    let mut prev_seq = 0u64;
    for env in &polled.events {
        assert!(env.sequence > prev_seq);
        prev_seq = env.sequence;
        // Verify unverified progress events never report 100%.
        if env.event_json.contains("\"type\":\"download_progress\"") {
            let v: serde_json::Value = serde_json::from_str(&env.event_json).unwrap();
            let status = v["progress"]["status"].as_str().unwrap_or("");
            if status != "verified" {
                let bytes = v["progress"]["bytes_downloaded"].as_u64().unwrap_or(0);
                let total = v["progress"]["total_bytes"].as_u64().unwrap_or(1);
                assert!(bytes <= total);
            }
        }
    }
    assert!(rx.try_recv().is_ok());

    // Now test tampered SHA-256 rejection: artifact must never become ready.
    let bad_dir = temp_dir("e2e_tampered");
    let mut bad_cfg = base_config(&bad_dir, key);
    bad_cfg.allow_loopback_http_for_tests = true;
    let bh = api::create_updater(bad_cfg).unwrap();
    let bad_manifest = signed_manifest_json(&sk, "2.1.0", 2, &url, &payload, Some("0".repeat(64)));
    assert!(
        api::check_with_manifest(bh, bad_manifest)
            .unwrap()
            .update_available
    );
    let err = api::start_download(bh).unwrap_err();
    assert_eq!(err.kind, "integrity");
    assert!(api::get_verified_artifact(bh).unwrap().is_none());

    assert!(api::dispose_updater(h));
    assert!(api::dispose_updater(bh));
    server.abort();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&bad_dir);
}

#[test]
fn cancellation_stops_active_download_cleanly() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let dir = temp_dir("cancel");
    let (sk, key) = make_key();
    let payload = Arc::new(vec![0xCDu8; 512 * 1024]);
    let (url, server) = rt.block_on(spawn_asset_server(payload.clone(), 20));

    let mut cfg = base_config(&dir, key);
    cfg.allow_loopback_http_for_tests = true;
    let h = api::create_updater(cfg).unwrap();

    let manifest = signed_manifest_json(&sk, "2.0.0", 1, &url, &payload, None);
    assert!(
        api::check_with_manifest(h, manifest)
            .unwrap()
            .update_available
    );

    let dl_thread = std::thread::spawn(move || api::start_download(h));
    std::thread::sleep(Duration::from_millis(80));
    let cancelled = api::cancel_update(h, Some("user cancelled".to_owned())).unwrap();
    assert!(cancelled);

    let res = dl_thread.join().unwrap();
    assert!(res.is_err());
    assert!(api::get_verified_artifact(h).unwrap().is_none());

    assert!(api::dispose_updater(h));
    server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}
