//! Phase 10 independent security audit regression tests (core engine).
//!
//! Covers confirmed findings:
//! - SEC-001: Multi-word Authorization/Proxy-Authorization headers & extra secret prefixes.
//! - SEC-002: Trailing-dot FQDN & 0.0.0.0/8 SSRF / metadata bypasses (IPv4 & IPv4-mapped IPv6).
//! - SEC-003: Updater facade downgrade ordering, fallback active_manifest clear,
//!   anti-replay preservation, concurrency serialization, and symlink rejection.
//! - SEC-004: UpdateOrchestrator downgrade rejection state/anti-replay hygiene & queue cap.
//! - SEC-006: ProviderAuth forbidden proxy/hop-by-hop headers & ProviderHttpClient bounds.
//! - SEC-007: Duplicate JSON key rejection in provider parsers and `.part.meta` discovery cap.
//! - SEC-013: Diagnostic sanitization for untrusted tags & GitLab project bounds/BiDi checks.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use ed25519_dalek::SigningKey;
use universal_updater_core::{
    Architecture, GitLabReleasesConfig, GitLabReleasesProvider, MANIFEST_SCHEMA_VERSION,
    MAX_RETRIES_LIMIT, MAX_RETRY_DELAY, ManifestPayload, NetworkFailurePolicy, Platform,
    PlatformTarget, ProviderAuth, ProviderCapabilities, ReleaseChannel, ReleaseInfo, ReleaseQuery,
    RetryPolicy, SignedManifest, TrustedKeyStore, UpdateOrchestrator, UpdatePolicy, UpdateProvider,
    UpdateState, Updater, UpdaterError, UrlPolicy, Version, discover_recoverable_downloads,
    parse_generic_feed_json, parse_github_release_json, parse_gitlab_releases_json,
    sanitize_diagnostic_text, sha256_hex,
};

static COUNTER: AtomicU64 = AtomicU64::new(1);

fn unique_temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("uu-phase10-{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn test_key(seed: u8, key_id: &str) -> (SigningKey, TrustedKeyStore) {
    let sk = SigningKey::from_bytes(&[seed; 32]);
    let mut store = TrustedKeyStore::new();
    store
        .add_key_bytes(key_id, &sk.verifying_key().to_bytes())
        .unwrap();
    (sk, store)
}

fn test_target() -> PlatformTarget {
    PlatformTarget::new(Platform::Linux, Architecture::X86_64)
}

fn signed_manifest_json(
    sk: &SigningKey,
    key_id: &str,
    version: &str,
    sequence: u64,
    now: DateTime<Utc>,
) -> Vec<u8> {
    let body = b"phase10-test-payload";
    let payload = ManifestPayload {
        schema_version: MANIFEST_SCHEMA_VERSION,
        app_id: "com.example.phase10".to_owned(),
        version: Version::parse(version).unwrap(),
        channel: ReleaseChannel::Stable,
        min_supported_version: None,
        sequence,
        platform: Platform::Linux,
        architecture: Architecture::X86_64,
        asset_filename: "app-update.bin".to_owned(),
        asset_url: "https://updates.example.com/app-update.bin".to_owned(),
        asset_size: body.len() as u64,
        sha256: sha256_hex(body),
        published_at: now - ChronoDuration::minutes(5),
        expires_at: now + ChronoDuration::hours(24),
        key_id: key_id.to_owned(),
        release_notes: Some("Phase 10 regression".to_owned()),
    };
    serde_json::to_vec(&SignedManifest::sign(payload, sk)).unwrap()
}

struct SlowDummyProvider {
    release: ReleaseInfo,
    delay: Duration,
}

#[async_trait]
impl UpdateProvider for SlowDummyProvider {
    fn id(&self) -> &str {
        "slow"
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_prereleases: false,
            supports_range_resume: true,
            supports_signed_manifests: true,
        }
    }

    async fn fetch_latest_release(
        &self,
        _query: &ReleaseQuery,
    ) -> universal_updater_core::Result<ReleaseInfo> {
        tokio::time::sleep(self.delay).await;
        Ok(self.release.clone())
    }

    async fn list_releases(
        &self,
        _query: &ReleaseQuery,
    ) -> universal_updater_core::Result<Vec<ReleaseInfo>> {
        tokio::time::sleep(self.delay).await;
        Ok(vec![self.release.clone()])
    }

    async fn fetch_manifest_bytes(
        &self,
        _url: &str,
        _max_bytes: u64,
    ) -> universal_updater_core::Result<Vec<u8>> {
        Ok(Vec::new())
    }
}

// ---------------------------------------------------------------------------
// SEC-001: Multi-word Authorization headers & expanded credential prefixes
// ---------------------------------------------------------------------------

#[test]
fn sec001_redacts_multiword_auth_headers_and_extra_prefixes() {
    let sample = concat!(
        "Authorization: Bearer tok_bearer_123 ",
        "Authorization: Basic dXNlcjpwYXNz ",
        "Proxy-Authorization: Digest resp_digest_456 ",
        "X-Api-Key: secret_api_key_789 ",
        "api_key=kv_api_key_001&apikey=kv_apikey_002 ",
        "password=hunter2_pass&secret=top_secret_val&client_secret=cs_999"
    );
    let cleaned = sanitize_diagnostic_text(sample, 1024);
    for leaked in [
        "tok_bearer_123",
        "dXNlcjpwYXNz",
        "resp_digest_456",
        "secret_api_key_789",
        "kv_api_key_001",
        "kv_apikey_002",
        "hunter2_pass",
        "top_secret_val",
        "cs_999",
    ] {
        assert!(
            !cleaned.contains(leaked),
            "SEC-001 regression: leaked {leaked:?} in {cleaned}"
        );
    }
}

// ---------------------------------------------------------------------------
// SEC-002: Trailing-dot FQDN & 0.0.0.0/8 SSRF bypasses
// ---------------------------------------------------------------------------

#[test]
fn sec002_blocks_trailing_dot_metadata_and_zero_network_ssrf() {
    let policy = UrlPolicy::strict_https();
    for blocked in [
        "https://metadata.google.internal./computeMetadata/v1/",
        "https://metadata.goog./v1/",
        "https://instance-data./latest/meta-data/",
        "https://0.0.0.0/manifest.json",
        "https://0.0.0.1/manifest.json",
        "https://0.123.45.67/manifest.json",
        "https://[::ffff:0.0.0.1]/manifest.json",
        "https://[::ffff:169.254.169.254]/latest/meta-data/",
    ] {
        assert!(
            policy.validate_url(blocked).is_err(),
            "SEC-002 regression: expected URL to be rejected: {blocked}"
        );
    }

    // Allowlist matches normalized trailing-dot hostname consistently.
    let allow = UrlPolicy::strict_https().with_allowed_hosts(["updates.example.com"]);
    assert!(
        allow
            .validate_url("https://updates.example.com./m.json")
            .is_ok()
    );
    assert!(
        allow
            .validate_url("https://evil.example.com./m.json")
            .is_err()
    );
}

// ---------------------------------------------------------------------------
// SEC-003: Updater facade downgrade ordering, fallback cleanup, concurrency
// ---------------------------------------------------------------------------

#[tokio::test]
async fn sec003_updater_downgrade_does_not_mutate_manifest_or_anti_replay() {
    let dir = unique_temp_dir("updater-downgrade");
    let (sk, keys) = test_key(10, "k10");
    let now = Utc::now();
    let updater = Updater::builder(
        "com.example.phase10",
        Version::parse("2.0.0").unwrap(),
        test_target(),
        &dir,
    )
    .with_trusted_keys(keys)
    .build()
    .unwrap();

    let downgrade_json = signed_manifest_json(&sk, "k10", "1.5.0", 5, now);
    let err = updater
        .check_with_manifest(&downgrade_json, now)
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::DowngradeRejected { .. }));
    assert!(
        updater.verified_manifest().await.is_none(),
        "rejected downgrade must not populate active_manifest"
    );
    assert_eq!(
        updater
            .export_anti_replay_state()
            .await
            .last_verified_sequence,
        0,
        "rejected downgrade must not advance anti-replay sequence"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn sec003_updater_fallback_clears_stale_active_manifest() {
    let dir = unique_temp_dir("updater-fallback");
    let (sk, keys) = test_key(11, "k11");
    let now = Utc::now();
    let cached = ReleaseInfo {
        provider_id: "slow".to_owned(),
        tag: "v2.5.0".to_owned(),
        version: Version::parse("2.5.0").unwrap(),
        name: None,
        release_notes: None,
        is_prerelease: false,
        published_at: now,
        html_url: None,
        assets: vec![],
        selected_asset: None,
        manifest_asset: None,
    };
    let policy = UpdatePolicy {
        on_offline: NetworkFailurePolicy::UseCachedRelease,
        ..UpdatePolicy::default()
    };
    let updater = Updater::builder(
        "com.example.phase10",
        Version::parse("1.0.0").unwrap(),
        test_target(),
        &dir,
    )
    .with_trusted_keys(keys)
    .with_policy(policy)
    .with_cached_release(cached.clone())
    .with_provider(Arc::new(SlowDummyProvider {
        release: cached,
        delay: Duration::from_millis(10),
    }))
    .build()
    .unwrap();

    let valid_json = signed_manifest_json(&sk, "k11", "2.1.0", 1, now);
    updater.check_with_manifest(&valid_json, now).await.unwrap();
    assert!(updater.verified_manifest().await.is_some());

    updater.set_offline(true).await;
    let outcome = updater.check_with_provider("slow", now).await.unwrap();
    assert!(outcome.from_cache);
    assert!(
        outcome.verified_manifest.is_none() && updater.verified_manifest().await.is_none(),
        "offline fallback must clear stale verified manifest"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn sec003_updater_serializes_concurrent_checks() {
    let dir = unique_temp_dir("updater-conc");
    let (_, keys) = test_key(12, "k12");
    let release = ReleaseInfo {
        provider_id: "slow".to_owned(),
        tag: "v2.0.0".to_owned(),
        version: Version::parse("2.0.0").unwrap(),
        name: None,
        release_notes: None,
        is_prerelease: false,
        published_at: Utc::now(),
        html_url: None,
        assets: vec![],
        selected_asset: None,
        manifest_asset: None,
    };
    let updater = Arc::new(
        Updater::builder(
            "com.example.phase10",
            Version::parse("1.0.0").unwrap(),
            test_target(),
            &dir,
        )
        .with_trusted_keys(keys)
        .with_provider(Arc::new(SlowDummyProvider {
            release,
            delay: Duration::from_millis(150),
        }))
        .build()
        .unwrap(),
    );

    let u1 = updater.clone();
    let u2 = updater.clone();
    let (r1, r2) = tokio::join!(u1.check_for_updates(), u2.check_for_updates());
    assert!(
        matches!(r1, Err(UpdaterError::OperationInProgress(_)))
            || matches!(r2, Err(UpdaterError::OperationInProgress(_))),
        "concurrent Updater checks must reject overlap with OperationInProgress"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// SEC-004: UpdateOrchestrator downgrade hygiene
// ---------------------------------------------------------------------------

#[tokio::test]
async fn sec004_orchestrator_downgrade_does_not_retain_manifest_or_advance_anti_replay() {
    let dir = unique_temp_dir("orch-downgrade");
    let (sk, keys) = test_key(13, "k13");
    let now = Utc::now();
    let orchestrator = UpdateOrchestrator::builder(
        "com.example.phase10",
        Version::parse("3.0.0").unwrap(),
        test_target(),
        &dir,
    )
    .with_trusted_keys(keys)
    .with_event_queue_capacity(usize::MAX)
    .build()
    .unwrap();

    let downgrade_json = signed_manifest_json(&sk, "k13", "2.0.0", 9, now);
    let err = orchestrator
        .check_with_manifest(&downgrade_json, now)
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::DowngradeRejected { .. }));
    assert_eq!(orchestrator.state().await, UpdateState::Failed);
    assert!(orchestrator.verified_manifest().await.is_none());
    assert_eq!(
        orchestrator
            .export_anti_replay_state()
            .await
            .last_verified_sequence,
        0
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// SEC-006: Forbidden auth headers & ProviderHttpClient bounds
// ---------------------------------------------------------------------------

#[test]
fn sec006_blocks_proxy_headers_and_invalid_provider_http_bounds() {
    for header in [
        "x-forwarded-for",
        "referer",
        "origin",
        "te",
        "upgrade",
        "expect",
    ] {
        let auth = ProviderAuth::CustomHeader {
            name: header.to_owned(),
            value: "value".to_owned(),
        };
        assert!(
            auth.validate().is_err(),
            "SEC-006 regression: forbidden header '{header}' must be rejected"
        );
    }

    assert!(
        GitLabReleasesProvider::new(
            GitLabReleasesConfig::new("group/proj").with_timeout(Duration::ZERO)
        )
        .is_err()
    );
    assert!(
        GitLabReleasesProvider::new(GitLabReleasesConfig::new("group/proj").with_retry_policy(
            RetryPolicy {
                max_retries: MAX_RETRIES_LIMIT + 1,
                ..RetryPolicy::default()
            }
        ))
        .is_err()
    );
    assert!(
        GitLabReleasesProvider::new(GitLabReleasesConfig::new("group/proj").with_retry_policy(
            RetryPolicy {
                max_delay: MAX_RETRY_DELAY + Duration::from_secs(1),
                ..RetryPolicy::default()
            }
        ))
        .is_err()
    );
}

// ---------------------------------------------------------------------------
// SEC-007: Duplicate JSON keys in providers & .part.meta recovery cap
// ---------------------------------------------------------------------------

#[test]
fn sec007_provider_parsers_reject_duplicate_json_keys() {
    let target = test_target();
    let policy = UrlPolicy::strict_https();
    let base = url::Url::parse("https://updates.example.com/feed.json").unwrap();

    let gh_dup = br#"{"tag_name":"v1.0.0","tag_name":"v9.9.9","published_at":"2026-06-01T00:00:00Z","assets":[]}"#;
    assert!(parse_github_release_json(gh_dup, &target, &policy).is_err());

    let gl_dup =
        br#"[{"tag_name":"v1.0.0","tag_name":"v9.9.9","released_at":"2026-06-01T00:00:00Z"}]"#;
    assert!(parse_gitlab_releases_json(gl_dup, &target, &policy).is_err());

    let gen_dup = br#"{"version":"1.0.0","version":"9.9.9","published_at":"2026-06-01T00:00:00Z","assets":[]}"#;
    assert!(parse_generic_feed_json(gen_dup, &base, &target, &policy).is_err());
}

#[tokio::test]
async fn sec007_recoverable_downloads_rejects_duplicate_keys_and_caps_entries() {
    let dir = unique_temp_dir("meta-cap");
    let now = Utc::now().to_rfc3339();

    // Duplicate-key sidecar must be ignored safely.
    let dup_part = dir.join("dup.part");
    let dup_meta = dir.join("dup.part.meta");
    std::fs::write(&dup_part, b"abc").unwrap();
    let dup_json = format!(
        r#"{{"url":"https://updates.example.com/a","url":"https://evil.example.com/b","filename":"a.bin","part_filename":"dup.part","expected_sha256":"{}","downloaded_bytes":3,"status":"paused","updated_at":"{now}"}}"#,
        sha256_hex(b"abc")
    );
    std::fs::write(&dup_meta, dup_json).unwrap();
    let found_dup = discover_recoverable_downloads(&dir).await.unwrap();
    assert!(found_dup.is_empty());

    // Cap enforcement (> 256 valid entries).
    let _ = std::fs::remove_file(&dup_meta);
    let _ = std::fs::remove_file(&dup_part);
    let dummy_sha = sha256_hex(b"x");
    for i in 0..270 {
        let part_name = format!("item-{i}.part");
        let meta_name = format!("item-{i}.part.meta");
        std::fs::write(dir.join(&part_name), b"x").unwrap();
        let meta = serde_json::json!({
            "download_id": format!("dl-{i}"),
            "url": "https://updates.example.com/item.bin",
            "filename": format!("item-{i}.bin"),
            "part_filename": part_name,
            "expected_sha256": dummy_sha,
            "expected_size": 10,
            "etag": null,
            "last_modified": null,
            "downloaded_bytes": 1,
            "status": "paused",
            "updated_at": now,
        });
        std::fs::write(dir.join(&meta_name), serde_json::to_vec(&meta).unwrap()).unwrap();
    }
    let capped = discover_recoverable_downloads(&dir).await.unwrap();
    assert!(
        capped.len() <= 256,
        "SEC-007 regression: expected <= 256 recoverable entries, got {}",
        capped.len()
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// SEC-013: Diagnostic sanitization & GitLab project bounds/BiDi
// ---------------------------------------------------------------------------

#[test]
fn sec013_sanitizes_provider_tag_diagnostics_and_rejects_bad_gitlab_project() {
    let target = test_target();
    let policy = UrlPolicy::strict_https();
    let base = url::Url::parse("https://updates.example.com/feed.json").unwrap();
    let dirty_feed = br#"{"version":"1.2.3","tag":"v1.2.3\u001b[31m\u202E","assets":[]}"#;
    let err = parse_generic_feed_json(dirty_feed, &base, &target, &policy).unwrap_err();
    let msg = err.to_string();
    assert!(!msg.contains('\x1b') && !msg.contains('\u{202E}'));

    let too_long = "a".repeat(257);
    assert!(GitLabReleasesProvider::public_project(too_long).is_err());
    assert!(GitLabReleasesProvider::public_project("org/proj\u{202E}name").is_err());
}
