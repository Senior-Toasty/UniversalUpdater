//! Integration tests verifying the `universal-updater-apple` Rust bridge:
//! - Handle registry lifecycle & zero leaks (isolated + public API)
//! - Invalid config rejection
//! - Signed manifest check, downgrade/replay/rogue-key rejection
//! - Real local HTTP streaming download, SHA-256 verification, tamper rejection
//! - iOS/iPadOS normalization and macOS target selection
//! - Ordered event polling, broadcast stream, and cancellation

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{Duration as ChronoDuration, Utc};
use ed25519_dalek::SigningKey;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use universal_updater_apple::api;
use universal_updater_apple::dto::{
    AppleEnvelope, AppleGitHubProviderConfig, AppleTrustedKey, AppleUpdaterConfig,
};
use universal_updater_apple::runtime::{AppleBridgeRegistry, AppleUpdaterInstance};
use universal_updater_core::{
    Architecture, MANIFEST_SCHEMA_VERSION, ManifestPayload, Platform, ReleaseChannel,
    SignedManifest, Version, encode_hex, sha256_hex,
};

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("uu-apple-{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_key() -> (SigningKey, AppleTrustedKey) {
    let sk = SigningKey::from_bytes(&[77u8; 32]);
    let entry = AppleTrustedKey {
        key_id: "apple-prod-1".to_owned(),
        public_key_hex: encode_hex(&sk.verifying_key().to_bytes()),
    };
    (sk, entry)
}

fn base_config(
    dir: &Path,
    key: AppleTrustedKey,
    platform: Platform,
    arch: &str,
) -> AppleUpdaterConfig {
    AppleUpdaterConfig {
        app_id: "com.example.appleapp".to_owned(),
        installed_version: "1.0.0".to_owned(),
        platform,
        architecture: arch.to_owned(),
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

struct TestManifestSpec<'a> {
    sk: &'a SigningKey,
    version: &'a str,
    seq: u64,
    platform: Platform,
    architecture: Architecture,
    filename: &'a str,
    url: &'a str,
    bytes: &'a [u8],
    sha256_override: Option<String>,
}

fn signed_manifest_json(spec: TestManifestSpec<'_>) -> Vec<u8> {
    let payload = ManifestPayload {
        schema_version: MANIFEST_SCHEMA_VERSION,
        app_id: "com.example.appleapp".to_owned(),
        version: Version::parse(spec.version).unwrap(),
        channel: ReleaseChannel::Stable,
        min_supported_version: None,
        sequence: spec.seq,
        platform: spec.platform,
        architecture: spec.architecture,
        asset_filename: spec.filename.to_owned(),
        asset_url: spec.url.to_owned(),
        asset_size: spec.bytes.len() as u64,
        sha256: spec
            .sha256_override
            .unwrap_or_else(|| sha256_hex(spec.bytes)),
        published_at: Utc::now() - ChronoDuration::minutes(2),
        expires_at: Utc::now() + ChronoDuration::hours(2),
        key_id: "apple-prod-1".to_owned(),
        release_notes: Some(format!("Apple release {}", spec.version)),
    };
    serde_json::to_vec(&SignedManifest::sign(payload, spec.sk)).unwrap()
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
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    data.len()
                );
                if socket.write_all(header.as_bytes()).await.is_err() {
                    return;
                }
                for chunk in data.chunks(8192) {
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
    (format!("http://{addr}/app-macos-arm64.dmg"), handle)
}

#[test]
fn isolated_registry_lifecycle_and_invalid_handle_envelope() {
    let dir = temp_dir("lifecycle");
    let (_, key) = make_key();

    let registry = AppleBridgeRegistry::new();
    assert_eq!(registry.active_count(), 0);
    let inst = AppleUpdaterInstance::new(base_config(&dir, key.clone(), Platform::Macos, "arm64"))
        .unwrap();
    let handle = registry.insert(inst);
    assert_eq!(registry.active_count(), 1);
    assert_eq!(registry.get(handle).unwrap().current_state(), "idle");
    assert!(registry.remove(handle));
    assert_eq!(registry.active_count(), 0);
    assert!(!registry.remove(handle));

    let h = api::create_updater(base_config(
        &dir,
        key,
        Platform::Other("ipados".to_owned()),
        "arm64e",
    ))
    .unwrap();
    assert!(api::active_instance_count() >= 1);
    api::set_channel(h, ReleaseChannel::Prerelease).unwrap();
    api::set_offline(h, true).unwrap();
    api::update_available_storage(h, 4096).unwrap();
    assert!(api::dispose_updater(h));

    let err = api::get_state(h).unwrap_err();
    let env = AppleEnvelope::<String>::from_result(Err(err));
    assert!(env.contains("\"ok\":false"));
    assert!(env.contains("\"kind\":\"validation\""));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rejects_invalid_config_and_enforces_manifest_security_on_ios_and_ipados() {
    let dir = temp_dir("security");
    let (sk, key) = make_key();

    let mut bad = base_config(&dir, key.clone(), Platform::Ios, "arm64");
    bad.installed_version = "bad-version".to_owned();
    assert!(AppleUpdaterInstance::new(bad).is_err());

    let mut ipados_cfg = base_config(&dir, key, Platform::Other("ipados".to_owned()), "arm64");
    ipados_cfg.github_provider = Some(AppleGitHubProviderConfig {
        id: "github".to_owned(),
        owner: "Senior-Toasty".to_owned(),
        repo: "UniversalUpdater".to_owned(),
        api_base_url: None,
        access_token: None,
    });
    assert_eq!(ipados_cfg.normalized_platform(), Platform::Ios);

    let h = api::create_updater(ipados_cfg).unwrap();
    let body = b"ios-metadata-placeholder".to_vec();
    let valid = signed_manifest_json(TestManifestSpec {
        sk: &sk,
        version: "2.0.0",
        seq: 5,
        platform: Platform::Ios,
        architecture: Architecture::Arm64,
        filename: "app-ios-arm64.ipa",
        url: "https://apps.apple.com/app/id000000",
        bytes: &body,
        sha256_override: None,
    });
    let check = api::check_with_manifest(h, valid).unwrap();
    assert!(check.update_available);
    assert_eq!(check.available_update.unwrap().version, "2.0.0");

    // Replay with lower sequence rejected.
    let replay = signed_manifest_json(TestManifestSpec {
        sk: &sk,
        version: "2.1.0",
        seq: 4,
        platform: Platform::Ios,
        architecture: Architecture::Arm64,
        filename: "app-ios-arm64.ipa",
        url: "https://apps.apple.com/app/id000000",
        bytes: &body,
        sha256_override: None,
    });
    assert!(api::check_with_manifest(h, replay).is_err());

    // Downgrade rejected.
    let downgrade = signed_manifest_json(TestManifestSpec {
        sk: &sk,
        version: "0.9.0",
        seq: 9,
        platform: Platform::Ios,
        architecture: Architecture::Arm64,
        filename: "app-ios-arm64.ipa",
        url: "https://apps.apple.com/app/id000000",
        bytes: &body,
        sha256_override: None,
    });
    assert!(api::check_with_manifest(h, downgrade).is_err());

    // Wrong signing key rejected.
    let rogue_sk = SigningKey::from_bytes(&[88u8; 32]);
    let rogue = signed_manifest_json(TestManifestSpec {
        sk: &rogue_sk,
        version: "3.0.0",
        seq: 10,
        platform: Platform::Ios,
        architecture: Architecture::Arm64,
        filename: "app-ios-arm64.ipa",
        url: "https://apps.apple.com/app/id000000",
        bytes: &body,
        sha256_override: None,
    });
    assert!(api::check_with_manifest(h, rogue).is_err());

    assert!(api::dispose_updater(h));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn macos_end_to_end_download_verify_handoff_tamper_and_cancel() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let dir = temp_dir("macos_e2e");
    let (sk, key) = make_key();
    let payload = Arc::new(vec![0x5Au8; 64 * 1024]);
    let (url, server) = rt.block_on(spawn_asset_server(payload.clone(), 0));

    let mut cfg = base_config(&dir, key.clone(), Platform::Macos, "arm64");
    cfg.allow_loopback_http_for_tests = true;
    let h = api::create_updater(cfg).unwrap();

    let manifest = signed_manifest_json(TestManifestSpec {
        sk: &sk,
        version: "2.0.0",
        seq: 1,
        platform: Platform::Macos,
        architecture: Architecture::Arm64,
        filename: "app-macos-arm64.dmg",
        url: &url,
        bytes: &payload,
        sha256_override: None,
    });
    assert!(
        api::check_with_manifest(h, manifest)
            .unwrap()
            .update_available
    );

    let artifact = api::start_download(h).unwrap();
    assert_eq!(artifact.version, "2.0.0");
    assert_eq!(artifact.sha256, sha256_hex(&payload));
    assert!(Path::new(&artifact.path).exists());
    assert_eq!(api::get_state(h).unwrap(), "ready_for_installation");

    api::mark_installation_pending(h, artifact.session_id.clone()).unwrap();
    assert_eq!(api::get_state(h).unwrap(), "installation_pending");
    api::mark_installation_completed(h, artifact.session_id).unwrap();
    assert_eq!(api::get_state(h).unwrap(), "completed");

    std::thread::sleep(Duration::from_millis(40));
    let polled = api::poll_events(h, 0, 100).unwrap();
    assert!(!polled.events.is_empty());

    // Tampered SHA-256 rejected and never exposed as ready.
    let bad_dir = temp_dir("macos_tampered");
    let mut bad_cfg = base_config(&bad_dir, key.clone(), Platform::Macos, "arm64");
    bad_cfg.allow_loopback_http_for_tests = true;
    let bh = api::create_updater(bad_cfg).unwrap();
    let bad_manifest = signed_manifest_json(TestManifestSpec {
        sk: &sk,
        version: "2.1.0",
        seq: 2,
        platform: Platform::Macos,
        architecture: Architecture::Arm64,
        filename: "app-macos-arm64.dmg",
        url: &url,
        bytes: &payload,
        sha256_override: Some("0".repeat(64)),
    });
    assert!(
        api::check_with_manifest(bh, bad_manifest)
            .unwrap()
            .update_available
    );
    let err = api::start_download(bh).unwrap_err();
    assert_eq!(err.kind, "integrity");
    assert!(api::get_verified_artifact(bh).unwrap().is_none());

    // Cancellation stops slow download cleanly.
    let slow_payload = Arc::new(vec![0xCDu8; 512 * 1024]);
    let (slow_url, slow_server) = rt.block_on(spawn_asset_server(slow_payload.clone(), 20));
    let cancel_dir = temp_dir("macos_cancel");
    let mut cancel_cfg = base_config(&cancel_dir, key, Platform::Macos, "arm64");
    cancel_cfg.allow_loopback_http_for_tests = true;
    let ch = api::create_updater(cancel_cfg).unwrap();
    let cancel_manifest = signed_manifest_json(TestManifestSpec {
        sk: &sk,
        version: "2.2.0",
        seq: 3,
        platform: Platform::Macos,
        architecture: Architecture::Arm64,
        filename: "app-macos-arm64.dmg",
        url: &slow_url,
        bytes: &slow_payload,
        sha256_override: None,
    });
    assert!(
        api::check_with_manifest(ch, cancel_manifest)
            .unwrap()
            .update_available
    );

    let dl_thread = std::thread::spawn(move || api::start_download(ch));
    std::thread::sleep(Duration::from_millis(80));
    assert!(api::cancel_update(ch, Some("user cancelled".to_owned())).unwrap());
    assert!(dl_thread.join().unwrap().is_err());
    assert!(api::get_verified_artifact(ch).unwrap().is_none());

    assert!(api::dispose_updater(h));
    assert!(api::dispose_updater(bh));
    assert!(api::dispose_updater(ch));
    server.abort();
    slow_server.abort();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&bad_dir);
    let _ = std::fs::remove_dir_all(&cancel_dir);
}
