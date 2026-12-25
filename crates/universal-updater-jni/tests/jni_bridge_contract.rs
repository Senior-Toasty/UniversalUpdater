//! Integration tests verifying the Rust JNI bridge registry, JSON protocol,
//! event polling, storage-space hook, error mapping, and handle lifecycle.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{Duration as ChronoDuration, Utc};
use ed25519_dalek::SigningKey;
use universal_updater_core::{
    Architecture, MANIFEST_SCHEMA_VERSION, ManifestPayload, Platform, ReleaseChannel,
    SignedManifest, Version, encode_hex, sha256_hex,
};
use universal_updater_jni::bridge::{BridgeRegistry, NativeUpdaterInstance};
use universal_updater_jni::protocol::{
    AndroidInitConfig, BridgeResponse, GitHubProviderConfigDto, TrustedKeyEntryDto,
};

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("uu-jni-{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_key() -> (SigningKey, TrustedKeyEntryDto) {
    let sk = SigningKey::from_bytes(&[23u8; 32]);
    let entry = TrustedKeyEntryDto {
        key_id: "prod-1".to_owned(),
        public_key_hex: encode_hex(&sk.verifying_key().to_bytes()),
    };
    (sk, entry)
}

fn base_config(dir: &Path, key: TrustedKeyEntryDto) -> AndroidInitConfig {
    AndroidInitConfig {
        app_id: "com.example.android".to_owned(),
        installed_version: "1.0.0".to_owned(),
        architecture: "arm64-v8a".to_owned(),
        platform: Some(Platform::Android),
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
        event_queue_capacity: Some(32),
        available_storage_bytes: Some(100 * 1024 * 1024),
        is_offline: false,
        allow_loopback_http_for_tests: false,
    }
}

#[test]
fn registry_lifecycle_and_drop_prevent_handle_leaks() {
    let dir = temp_dir("lifecycle");
    let (_, key) = make_key();
    let registry = BridgeRegistry::new();
    assert_eq!(registry.active_count(), 0);

    let inst = NativeUpdaterInstance::new(base_config(&dir, key)).unwrap();
    let h = registry.insert(inst);
    assert!(h > 0);
    assert_eq!(registry.active_count(), 1);
    assert_eq!(registry.get(h).unwrap().current_state(), "idle");

    assert!(registry.remove(h));
    assert_eq!(registry.active_count(), 0);
    assert!(registry.get(h).is_none());
    assert!(!registry.remove(h));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn manifest_check_event_polling_and_error_envelope() {
    let dir = temp_dir("manifest_events");
    let (sk, key) = make_key();
    let inst = NativeUpdaterInstance::new(base_config(&dir, key)).unwrap();
    let body = b"signed-android-apk".to_vec();
    let payload = ManifestPayload {
        schema_version: MANIFEST_SCHEMA_VERSION,
        app_id: "com.example.android".to_owned(),
        version: Version::parse("2.0.0").unwrap(),
        channel: ReleaseChannel::Stable,
        min_supported_version: None,
        sequence: 7,
        platform: Platform::Android,
        architecture: Architecture::Arm64,
        asset_filename: "app-arm64.apk".to_owned(),
        asset_url: "https://example.com/app-arm64.apk".to_owned(),
        asset_size: body.len() as u64,
        sha256: sha256_hex(&body),
        published_at: Utc::now() - ChronoDuration::minutes(2),
        expires_at: Utc::now() + ChronoDuration::hours(2),
        key_id: "prod-1".to_owned(),
        release_notes: Some("Android 2.0 release".to_owned()),
    };
    let manifest_json = serde_json::to_vec(&SignedManifest::sign(payload, &sk)).unwrap();

    let result = inst.check_with_manifest(&manifest_json).unwrap();
    assert!(result.update_available);
    assert_eq!(result.state.as_str(), "update_available");
    let available = inst.available_update().unwrap();
    assert_eq!(available.version, "2.0.0");
    assert!(available.manifest_verified);

    // Wait briefly for the collector task to flush events from broadcast channel.
    std::thread::sleep(std::time::Duration::from_millis(50));
    let polled = inst.poll_events(0, 50);
    assert!(!polled.events.is_empty());
    assert!(polled.next_sequence >= polled.events.len() as u64);

    // Verify anti-replay state advanced.
    let replay = inst.export_anti_replay_state();
    assert_eq!(replay.last_verified_sequence, 7);

    // Invalid manifest maps cleanly to structured JSON error envelope.
    let err = inst.check_with_manifest(b"{bad-json").unwrap_err();
    let json = BridgeResponse::<()>::from_result(Err(err));
    assert!(json.contains("\"ok\":false"));
    assert!(json.contains("\"kind\":\"validation\""));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rejects_invalid_init_config_and_storage_updates() {
    let dir = temp_dir("config");
    let (_, key) = make_key();
    let mut bad = base_config(&dir, key.clone());
    bad.installed_version = "not-a-semver".to_owned();
    assert!(NativeUpdaterInstance::new(bad).is_err());

    let mut cfg = base_config(&dir, key);
    cfg.github_provider = Some(GitHubProviderConfigDto {
        id: "github".to_owned(),
        owner: "Senior-Toasty".to_owned(),
        repo: "UniversalUpdater".to_owned(),
        api_base_url: None,
        access_token: None,
    });
    let inst = NativeUpdaterInstance::new(cfg).unwrap();
    inst.update_available_storage(4096);
    inst.set_offline(true);
    inst.set_channel(ReleaseChannel::Prerelease);
    assert_eq!(inst.current_state(), "idle");

    let _ = std::fs::remove_dir_all(&dir);
}
