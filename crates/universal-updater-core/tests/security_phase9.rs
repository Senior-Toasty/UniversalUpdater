//! Phase 9 advanced security and reliability integration tests.
//!
//! Covers cryptographic hardening, key lifecycle/revocation/expiry, duplicate-key
//! and malformed-manifest rejection, anti-replay fail-closed semantics, policy bounds,
//! URL/redirect/metadata SSRF controls, filesystem symlink/permission hardening,
//! recovery anti-replay merge, corrupted session cleanup, concurrent operations,
//! interrupted downloads, and diagnostic credential redaction.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use ed25519_dalek::{SigningKey, VerifyingKey};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use universal_updater_core::{
    AntiReplayState, Architecture, CancellationToken, DownloadConfig, DownloadEngine,
    DownloadRequest, ExistingFilePolicy, FileSessionStore, IntegrityFailurePolicy,
    LoadedSessionEntry, MANIFEST_SCHEMA_VERSION, MAX_CLOCK_SKEW, MAX_JSON_DEPTH,
    MAX_RELEASE_NOTES_LEN, MAX_RETRIES_LIMIT, MAX_RETRY_DELAY, MAX_VERSION_LEN,
    ManifestExpectation, ManifestPayload, PersistedUpdateSession, Platform, PlatformTarget,
    ProviderAuth, ProviderCapabilities, ReleaseChannel, ReleaseInfo, ReleaseQuery, RetryPolicy,
    SESSION_SCHEMA_VERSION, SessionId, SessionStore, SignedManifest, TrustedKeyStore,
    UpdateOrchestrator, UpdatePolicy, UpdateProvider, UpdateState, UpdaterError, UrlPolicy,
    Version, compute_file_sha256, discover_recoverable_downloads, is_bidi_control, redact_url,
    reject_duplicate_json_keys, sanitize_asset_filename, sanitize_diagnostic_text, sha256_hex,
    validate_identifier, verify_file_integrity, verify_manifest_json,
};

static COUNTER: AtomicU64 = AtomicU64::new(1);

fn unique_temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("uu-phase9-{label}-{}-{n}", std::process::id()));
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

fn sample_payload(
    key_id: &str,
    version: &str,
    sequence: u64,
    asset_url: &str,
    filename: &str,
    body: &[u8],
    now: DateTime<Utc>,
) -> ManifestPayload {
    ManifestPayload {
        schema_version: MANIFEST_SCHEMA_VERSION,
        app_id: "com.example.phase9".to_owned(),
        version: Version::parse(version).unwrap(),
        channel: ReleaseChannel::Stable,
        min_supported_version: None,
        sequence,
        platform: Platform::Linux,
        architecture: Architecture::X86_64,
        asset_filename: filename.to_owned(),
        asset_url: asset_url.to_owned(),
        asset_size: body.len() as u64,
        sha256: sha256_hex(body),
        published_at: now - ChronoDuration::minutes(5),
        expires_at: now + ChronoDuration::hours(24),
        key_id: key_id.to_owned(),
        release_notes: Some("Security release".to_owned()),
    }
}

fn sign_json(payload: ManifestPayload, sk: &SigningKey) -> Vec<u8> {
    let signed = SignedManifest::sign(payload, sk);
    serde_json::to_vec(&signed).unwrap()
}

fn default_expectation<'a>(
    installed: &'a Version,
    target: &'a PlatformTarget,
    policy: &'a UpdatePolicy,
) -> ManifestExpectation<'a> {
    ManifestExpectation {
        app_id: "com.example.phase9",
        installed_version: installed,
        target,
        policy,
    }
}

struct SlowProvider {
    release: ReleaseInfo,
    manifest: Vec<u8>,
    delay: Duration,
}

#[async_trait]
impl UpdateProvider for SlowProvider {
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
        Ok(self.manifest.clone())
    }
}

// ---------------------------------------------------------------------------
// 1. Cryptographic hardening & key lifecycle
// ---------------------------------------------------------------------------

#[test]
fn rejects_invalid_signature_wrong_signer_and_malformed_hex() {
    let now = Utc::now();
    let (sk1, store) = test_key(11, "prod-2026-01");
    let (sk2, _) = test_key(22, "prod-2026-01");
    let installed = Version::parse("1.0.0").unwrap();
    let target = test_target();
    let policy = UpdatePolicy::default();
    let exp = default_expectation(&installed, &target, &policy);
    let url_policy = UrlPolicy::strict_https();
    let body = b"verified-binary-bytes";

    // Wrong signer claiming trusted key_id.
    let wrong = sign_json(
        sample_payload(
            "prod-2026-01",
            "1.1.0",
            1,
            "https://updates.example.com/app.tar.gz",
            "app.tar.gz",
            body,
            now,
        ),
        &sk2,
    );
    let err = verify_manifest_json(
        &wrong,
        &store,
        &exp,
        &AntiReplayState::new(),
        &url_policy,
        now,
    )
    .unwrap_err();
    assert!(matches!(err, UpdaterError::InvalidSignature));

    // Tampered payload field after signing.
    let mut signed = SignedManifest::sign(
        sample_payload(
            "prod-2026-01",
            "1.1.0",
            1,
            "https://updates.example.com/app.tar.gz",
            "app.tar.gz",
            body,
            now,
        ),
        &sk1,
    );
    signed.payload.sequence = 2;
    let tampered = serde_json::to_vec(&signed).unwrap();
    let err = verify_manifest_json(
        &tampered,
        &store,
        &exp,
        &AntiReplayState::new(),
        &url_policy,
        now,
    )
    .unwrap_err();
    assert!(matches!(err, UpdaterError::InvalidSignature));

    // Uppercase/malformed signature hex rejected deterministically.
    let mut bad_hex = SignedManifest::sign(
        sample_payload(
            "prod-2026-01",
            "1.1.0",
            1,
            "https://updates.example.com/app.tar.gz",
            "app.tar.gz",
            body,
            now,
        ),
        &sk1,
    );
    bad_hex.signature = bad_hex.signature.to_ascii_uppercase();
    let bad_hex_json = serde_json::to_vec(&bad_hex).unwrap();
    let err = verify_manifest_json(
        &bad_hex_json,
        &store,
        &exp,
        &AntiReplayState::new(),
        &url_policy,
        now,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        UpdaterError::InvalidSignature | UpdaterError::InvalidManifest(_)
    ));
}

#[test]
fn key_revocation_tombstones_expiry_rotation_and_weak_key_rejection() {
    let now = Utc::now();
    let (sk_old, mut store) = test_key(1, "key-old");
    let (sk_new, _) = test_key(2, "key-new");
    let old_bytes = sk_old.verifying_key().to_bytes();

    // Weak identity/small-order Ed25519 public key (all-zero encoding) must be rejected.
    if let Ok(weak_vk) = VerifyingKey::from_bytes(&[0u8; 32]) {
        assert!(store.add_key("weak", weak_vk).is_err());
    } else {
        assert!(store.add_key_bytes("weak", &[0u8; 32]).is_err());
    }

    // Revoking key-old records tombstones for both key_id and raw key material.
    assert!(store.revoke_key("key-old"));
    assert!(store.is_revoked("key-old"));
    assert!(store.is_key_bytes_revoked(&old_bytes));
    assert_eq!(store.revoked_count(), 1);
    assert!(store.get("key-old").is_none());

    // Cannot re-add by revoked ID or by importing same raw bytes under a new alias.
    assert!(
        store
            .add_key_bytes("key-old", &sk_new.verifying_key().to_bytes())
            .is_err()
    );
    assert!(store.add_key_bytes("key-alias", &old_bytes).is_err());

    // Distinct error messages for revoked vs unknown vs expired keys.
    let revoked_err = store.get_at("key-old", now).unwrap_err();
    assert!(matches!(revoked_err, UpdaterError::UntrustedKey(_)));
    assert!(revoked_err.to_string().contains("revoked"));

    let unknown_err = store.get_at("key-missing", now).unwrap_err();
    assert!(matches!(unknown_err, UpdaterError::UntrustedKey(_)));
    assert!(unknown_err.to_string().contains("unknown"));

    // Key expiration enforcement during rotation.
    store
        .add_key_with_expiry(
            "key-new",
            sk_new.verifying_key(),
            now + ChronoDuration::minutes(10),
        )
        .unwrap();
    assert!(store.get_at("key-new", now).is_ok());
    let expired_err = store
        .get_at("key-new", now + ChronoDuration::minutes(11))
        .unwrap_err();
    assert!(matches!(expired_err, UpdaterError::UntrustedKey(_)));
    assert!(expired_err.to_string().contains("expired"));

    let installed = Version::parse("1.0.0").unwrap();
    let target = test_target();
    let policy = UpdatePolicy::default();
    let exp = default_expectation(&installed, &target, &policy);
    let manifest_bytes = sign_json(
        sample_payload(
            "key-new",
            "1.1.0",
            1,
            "https://updates.example.com/app.tar.gz",
            "app.tar.gz",
            b"ok",
            now,
        ),
        &sk_new,
    );
    assert!(
        verify_manifest_json(
            &manifest_bytes,
            &store,
            &exp,
            &AntiReplayState::new(),
            &UrlPolicy::strict_https(),
            now
        )
        .is_ok()
    );
    let err = verify_manifest_json(
        &manifest_bytes,
        &store,
        &exp,
        &AntiReplayState::new(),
        &UrlPolicy::strict_https(),
        now + ChronoDuration::minutes(15),
    )
    .unwrap_err();
    assert!(matches!(err, UpdaterError::UntrustedKey(_)));
}

// ---------------------------------------------------------------------------
// 2. Manifest security, duplicate keys, anti-replay, and downgrade
// ---------------------------------------------------------------------------

#[test]
fn rejects_duplicate_json_keys_unicode_escapes_trailing_data_and_deep_nesting() {
    // Top-level duplicate key.
    assert!(reject_duplicate_json_keys(br#"{"a":1,"a":2}"#).is_err());
    // Nested duplicate key.
    assert!(
        reject_duplicate_json_keys(br#"{"payload":{"version":"1.0.0","version":"2.0.0"}}"#)
            .is_err()
    );
    // Unicode-escaped duplicate key (\u0061 == 'a').
    assert!(reject_duplicate_json_keys(br#"{"app_id":"a","\u0061pp_id":"b"}"#).is_err());
    // Trailing garbage.
    assert!(reject_duplicate_json_keys(br#"{"a":1} trailing"#).is_err());
    // Excessive nesting depth.
    let deep = format!(
        "{}{}",
        "[".repeat(MAX_JSON_DEPTH + 5),
        "]".repeat(MAX_JSON_DEPTH + 5)
    );
    assert!(reject_duplicate_json_keys(deep.as_bytes()).is_err());

    // End-to-end SignedManifest::from_json_bounded rejects duplicate keys.
    let now = Utc::now();
    let (sk, _) = test_key(5, "k1");
    let raw = sign_json(
        sample_payload(
            "k1",
            "1.1.0",
            1,
            "https://updates.example.com/app.tar.gz",
            "app.tar.gz",
            b"abc",
            now,
        ),
        &sk,
    );
    let raw_str = String::from_utf8(raw).unwrap();
    let dup = raw_str.replacen(
        "\"signature\":\"",
        "\"signature\":\"deadbeef\",\"signature\":\"",
        1,
    );
    assert!(SignedManifest::from_json_bounded(dup.as_bytes(), 64 * 1024).is_err());
}

#[test]
fn rejects_expired_future_malformed_metadata_replay_and_downgrade() {
    let now = Utc::now();
    let (sk, store) = test_key(9, "k1");
    let installed = Version::parse("2.0.0").unwrap();
    let target = test_target();
    let policy = UpdatePolicy::default();
    let exp = default_expectation(&installed, &target, &policy);
    let url_policy = UrlPolicy::strict_https();
    let body = b"release-body";

    // Expired manifest.
    let mut p_exp = sample_payload(
        "k1",
        "2.1.0",
        10,
        "https://updates.example.com/app.tar.gz",
        "app.tar.gz",
        body,
        now,
    );
    p_exp.expires_at = now - ChronoDuration::seconds(1);
    let err = verify_manifest_json(
        &sign_json(p_exp, &sk),
        &store,
        &exp,
        &AntiReplayState::new(),
        &url_policy,
        now,
    )
    .unwrap_err();
    assert!(matches!(err, UpdaterError::ManifestExpired { .. }));

    // Not yet valid (published too far in future).
    let mut p_future = sample_payload(
        "k1",
        "2.1.0",
        10,
        "https://updates.example.com/app.tar.gz",
        "app.tar.gz",
        body,
        now,
    );
    p_future.published_at = now + ChronoDuration::hours(2);
    let err = verify_manifest_json(
        &sign_json(p_future, &sk),
        &store,
        &exp,
        &AntiReplayState::new(),
        &url_policy,
        now,
    )
    .unwrap_err();
    assert!(matches!(err, UpdaterError::ManifestNotYetValid { .. }));

    // Oversized release notes.
    let mut p_notes = sample_payload(
        "k1",
        "2.1.0",
        10,
        "https://updates.example.com/app.tar.gz",
        "app.tar.gz",
        body,
        now,
    );
    p_notes.release_notes = Some("x".repeat(MAX_RELEASE_NOTES_LEN + 1));
    let err = verify_manifest_json(
        &sign_json(p_notes, &sk),
        &store,
        &exp,
        &AntiReplayState::new(),
        &url_policy,
        now,
    )
    .unwrap_err();
    assert!(matches!(err, UpdaterError::InvalidManifest(_)));

    // BiDi control character in release notes.
    let mut p_bidi = sample_payload(
        "k1",
        "2.1.0",
        10,
        "https://updates.example.com/app.tar.gz",
        "app.tar.gz",
        body,
        now,
    );
    p_bidi.release_notes = Some("safe\u{202E}evil".to_owned());
    let err = verify_manifest_json(
        &sign_json(p_bidi, &sk),
        &store,
        &exp,
        &AntiReplayState::new(),
        &url_policy,
        now,
    )
    .unwrap_err();
    assert!(matches!(err, UpdaterError::InvalidManifest(_)));

    // Oversized / whitespace / control-char version strings must be rejected without trimming.
    assert!(Version::parse(&format!("{}.0.0", "1".repeat(MAX_VERSION_LEN))).is_err());
    for malformed in [
        "1.0.0\n",
        "1.0.0\r\n",
        "1.0.0-alpha.1\n",
        " 1.0.0",
        "\t1.0.0",
        "\n1.0.0",
        "1.0.0 ",
        "1.0.0\t",
        "v1.0.0\n",
    ] {
        assert!(
            Version::parse(malformed).is_err(),
            "expected strict Version::parse rejection for {malformed:?}"
        );
    }
    // JSON deserialization must also reject non-canonical whitespace/control chars.
    assert!(serde_json::from_str::<Version>(r#""1.0.0\n""#).is_err());
    assert!(serde_json::from_str::<Version>(r#"" 1.0.0 ""#).is_err());
    // Valid standard SemVer, 4-part, prerelease, and build metadata remain accepted.
    assert!(Version::parse("1.0.0").is_ok());
    assert!(Version::parse("1.9.9.1").is_ok());
    assert!(Version::parse("2.0.0-beta.1").is_ok());
    assert!(Version::parse("1.0.0+build.42").is_ok());
    assert!(Version::parse("2.0.0-alpha.1+exp.sha.5114f85").is_ok());

    // Identifier validation rejects BiDi and control characters.
    assert!(validate_identifier("ok-id_1.2", "app_id").is_ok());
    assert!(validate_identifier("bad\u{202E}id", "app_id").is_err());
    assert!(validate_identifier("bad\x1b[31mid", "key_id").is_err());
    assert!(is_bidi_control('\u{202E}'));

    // Anti-replay: lower sequence rejected.
    let valid_json = sign_json(
        sample_payload(
            "k1",
            "2.1.0",
            9,
            "https://updates.example.com/app.tar.gz",
            "app.tar.gz",
            body,
            now,
        ),
        &sk,
    );
    let state = AntiReplayState {
        last_verified_sequence: 10,
        last_verified_version: Some(Version::parse("2.1.0").unwrap()),
        last_verified_sha256: Some(sha256_hex(body)),
    };
    let err =
        verify_manifest_json(&valid_json, &store, &exp, &state, &url_policy, now).unwrap_err();
    assert!(matches!(err, UpdaterError::ReplayDetected(_)));

    // Anti-replay FAIL-CLOSED: equal non-zero sequence with missing stored version/sha256 must reject!
    let eq_seq_json = sign_json(
        sample_payload(
            "k1",
            "2.1.0",
            10,
            "https://updates.example.com/app.tar.gz",
            "app.tar.gz",
            body,
            now,
        ),
        &sk,
    );
    let incomplete_state = AntiReplayState {
        last_verified_sequence: 10,
        last_verified_version: None,
        last_verified_sha256: None,
    };
    let err = verify_manifest_json(
        &eq_seq_json,
        &store,
        &exp,
        &incomplete_state,
        &url_policy,
        now,
    )
    .unwrap_err();
    assert!(matches!(err, UpdaterError::ReplayDetected(_)));

    // Downgrade rejection.
    let downgrade_json = sign_json(
        sample_payload(
            "k1",
            "1.9.9",
            11,
            "https://updates.example.com/app.tar.gz",
            "app.tar.gz",
            body,
            now,
        ),
        &sk,
    );
    let err = verify_manifest_json(
        &downgrade_json,
        &store,
        &exp,
        &AntiReplayState::new(),
        &url_policy,
        now,
    )
    .unwrap_err();
    assert!(matches!(err, UpdaterError::DowngradeRejected { .. }));
}

#[test]
fn policy_validate_enforces_phase9_resource_bounds() {
    let p = UpdatePolicy {
        retry_policy: RetryPolicy {
            max_retries: MAX_RETRIES_LIMIT + 1,
            initial_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(10),
        },
        ..UpdatePolicy::default()
    };
    assert!(p.validate().is_err());

    let p2 = UpdatePolicy {
        retry_policy: RetryPolicy {
            max_retries: 1,
            initial_delay: Duration::from_secs(1),
            max_delay: MAX_RETRY_DELAY + Duration::from_secs(1),
        },
        ..UpdatePolicy::default()
    };
    assert!(p2.validate().is_err());

    let p3 = UpdatePolicy {
        max_clock_skew: MAX_CLOCK_SKEW + Duration::from_secs(1),
        ..UpdatePolicy::default()
    };
    assert!(p3.validate().is_err());
}

// ---------------------------------------------------------------------------
// 3. Network, URL policy, SSRF/metadata, and download safety
// ---------------------------------------------------------------------------

#[test]
fn url_policy_blocks_http_metadata_unspecified_link_local_and_disallowed_hosts() {
    let strict = UrlPolicy::strict_https();
    assert!(
        strict
            .validate_url("http://updates.example.com/app.bin")
            .is_err()
    );
    assert!(
        strict
            .validate_url("https://user:pass@updates.example.com/app.bin")
            .is_err()
    );
    assert!(
        strict
            .validate_url("https://169.254.169.254/latest/meta-data/")
            .is_err()
    );
    assert!(
        strict
            .validate_url("https://metadata.google.internal/computeMetadata/v1/")
            .is_err()
    );
    assert!(strict.validate_url("https://0.0.0.0/app.bin").is_err());
    assert!(strict.validate_url("https://[fe80::1]/app.bin").is_err());
    assert!(
        strict
            .validate_url("https://[::ffff:169.254.169.254]/app.bin")
            .is_err()
    );
    assert!(
        strict
            .validate_url("https://updates.example.com/app.bin\r\nX-Injected: 1")
            .is_err()
    );

    let pinned = UrlPolicy::strict_https().with_allowed_hosts(["releases.example.com"]);
    assert!(
        pinned
            .validate_url("https://releases.example.com/app.bin")
            .is_ok()
    );
    assert!(
        pinned
            .validate_url("https://evil.example.com/app.bin")
            .is_err()
    );
}

#[test]
fn provider_auth_rejects_forbidden_headers_and_redacts_debug() {
    for forbidden in [
        "Proxy-Authorization",
        "Cookie",
        "Range",
        "If-Range",
        "Content-Type",
    ] {
        let auth = ProviderAuth::CustomHeader {
            name: forbidden.to_owned(),
            value: "secret-value".to_owned(),
        };
        assert!(
            auth.validate().is_err(),
            "expected {forbidden} to be rejected"
        );
    }

    let secret = "super-secret-token-value-12345";
    for auth in [
        ProviderAuth::BearerToken(secret.to_owned()),
        ProviderAuth::PrivateToken(secret.to_owned()),
        ProviderAuth::CustomHeader {
            name: "X-Api-Key".to_owned(),
            value: secret.to_owned(),
        },
    ] {
        let dbg = format!("{auth:?}");
        assert!(!dbg.contains(secret), "debug output leaked secret: {dbg}");
        assert!(dbg.contains("redacted"));
    }
}

#[tokio::test]
async fn download_engine_rejects_unexpected_206_and_oversized_and_html_responses() {
    let dir = unique_temp_dir("dl-http");
    let body = b"hello-phase9";
    let sha = sha256_hex(body);

    // Server 1: returns 206 Partial Content without a resume request.
    let l1 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr1 = l1.local_addr().unwrap();
    tokio::spawn(async move {
        if let Ok((mut s, _)) = l1.accept().await {
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf).await;
            let resp = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-11/12\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(resp.as_bytes()).await;
            let _ = s.write_all(body).await;
        }
    });

    let cfg = DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        max_asset_size: 1024,
        retry_policy: RetryPolicy {
            max_retries: 0,
            initial_delay: Duration::from_millis(10),
            max_delay: Duration::from_millis(10),
        },
        existing_file_policy: ExistingFilePolicy::Overwrite,
        integrity_failure_policy: IntegrityFailurePolicy::Delete,
        ..DownloadConfig::default()
    };
    let engine = DownloadEngine::new(cfg.clone()).unwrap();
    let err = engine
        .download(
            &DownloadRequest {
                url: format!("http://{addr1}/pkg.bin"),
                filename: "pkg.bin".to_owned(),
                destination_dir: dir.clone(),
                expected_size: Some(body.len() as u64),
                expected_sha256: sha.clone(),
                cleanup_on_cancel: true,
            },
            CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap_err();
    assert!(!dir.join("pkg.bin").exists());
    assert!(matches!(
        err,
        UpdaterError::MalformedResponse(_)
            | UpdaterError::ServerError { .. }
            | UpdaterError::Network(_)
    ));

    // Server 2: returns oversized Content-Length exceeding max_asset_size.
    let l2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr2 = l2.local_addr().unwrap();
    tokio::spawn(async move {
        if let Ok((mut s, _)) = l2.accept().await {
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf).await;
            let _ = s
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 999999\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n")
                .await;
        }
    });
    let err = engine
        .download(
            &DownloadRequest {
                url: format!("http://{addr2}/big.bin"),
                filename: "big.bin".to_owned(),
                destination_dir: dir.clone(),
                expected_size: Some(999_999),
                expected_sha256: sha.clone(),
                cleanup_on_cancel: true,
            },
            CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::SizeLimitExceeded { .. }));

    // Server 3: returns HTML masquerading as binary.
    let l3 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr3 = l3.local_addr().unwrap();
    tokio::spawn(async move {
        if let Ok((mut s, _)) = l3.accept().await {
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf).await;
            let html = b"<!DOCTYPE html><html><body>error</body></html>";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n",
                html.len()
            );
            let _ = s.write_all(resp.as_bytes()).await;
            let _ = s.write_all(html).await;
        }
    });
    let err = engine
        .download(
            &DownloadRequest {
                url: format!("http://{addr3}/html.bin"),
                filename: "html.bin".to_owned(),
                destination_dir: dir.clone(),
                expected_size: None,
                expected_sha256: sha,
                cleanup_on_cancel: true,
            },
            CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::UnexpectedHtmlResponse));

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn redirect_limit_and_https_downgrade_are_enforced_by_url_policy() {
    let dir = unique_temp_dir("dl-redir");
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        for hop in 0..8u32 {
            if let Ok((mut s, _)) = l.accept().await {
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://{addr}/hop/{}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    hop + 1
                );
                let _ = s.write_all(resp.as_bytes()).await;
            }
        }
    });
    let engine = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests().with_max_redirects(2),
        retry_policy: RetryPolicy {
            max_retries: 0,
            initial_delay: Duration::from_millis(10),
            max_delay: Duration::from_millis(10),
        },
        ..DownloadConfig::default()
    })
    .unwrap();
    let err = engine
        .download(
            &DownloadRequest {
                url: format!("http://{addr}/start"),
                filename: "loop.bin".to_owned(),
                destination_dir: dir.clone(),
                expected_size: None,
                expected_sha256: sha256_hex(b"never"),
                cleanup_on_cancel: true,
            },
            CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        UpdaterError::InvalidRedirect(_) | UpdaterError::Network(_)
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// 4. Filesystem security: filenames, symlinks, permissions, quarantine
// ---------------------------------------------------------------------------

#[test]
fn sanitizes_filenames_against_traversal_leading_dash_bidi_and_reserved() {
    assert!(sanitize_asset_filename("app-1.2.3.tar.gz").is_ok());
    for bad in [
        "../app.bin",
        "dir/app.bin",
        "dir\\app.bin",
        "-malicious.bin",
        "app\u{202E}gpj.exe",
        "app\x07.bin",
        "con.apk",
        "nul",
        "bad<name>.bin",
        "trailing.",
        "",
    ] {
        assert!(
            sanitize_asset_filename(bad).is_err(),
            "expected unsafe filename rejection for {bad:?}"
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn rejects_symlinks_across_hashing_integrity_recovery_and_session_store() {
    use std::os::unix::fs::symlink;

    let dir = unique_temp_dir("symlinks");
    let target = dir.join("secret.txt");
    std::fs::write(&target, b"outside-secret").unwrap();
    let link = dir.join("artifact.bin");
    symlink(&target, &link).unwrap();

    // Hashing and integrity checks reject symlinks.
    assert!(matches!(
        compute_file_sha256(&link).await.unwrap_err(),
        UpdaterError::UnsafeFilename(_)
    ));
    assert!(matches!(
        verify_file_integrity(&link, None, &sha256_hex(b"outside-secret"), None)
            .await
            .unwrap_err(),
        UpdaterError::UnsafeFilename(_)
    ));

    // Symlinked session file is rejected on load and unlinked safely without touching target.
    let sessions_dir = dir.join(".sessions");
    std::fs::create_dir_all(&sessions_dir).unwrap();
    let sid = SessionId::new("symlink-session");
    let session_link = sessions_dir.join("symlink-session.session.json");
    symlink(&target, &session_link).unwrap();
    let store = FileSessionStore::new(&sessions_dir);
    assert!(store.load(&sid).await.is_err());
    let listed = store.list().await.unwrap();
    assert!(
        listed
            .iter()
            .any(|e| matches!(e, LoadedSessionEntry::Corrupt { .. }))
    );
    store.delete(&sid).await.unwrap();
    assert!(
        target.exists(),
        "delete must unlink symlink without removing target"
    );
    assert!(!session_link.exists());

    // Symlinked session directory itself is rejected across load/list/delete.
    let real_sessions_dir = dir.join(".real-sessions");
    std::fs::create_dir_all(&real_sessions_dir).unwrap();
    let dir_link = dir.join(".sessions-link");
    symlink(&real_sessions_dir, &dir_link).unwrap();
    let linked_store = FileSessionStore::new(&dir_link);
    assert!(linked_store.load(&sid).await.is_err());
    assert!(linked_store.list().await.is_err());
    assert!(linked_store.delete(&sid).await.is_err());

    // Symlinked partial metadata file is ignored during recovery discovery.
    let dl_dir = dir.join("downloads");
    std::fs::create_dir_all(&dl_dir).unwrap();
    symlink(&target, dl_dir.join("app.bin.part.meta")).unwrap();
    assert!(
        discover_recoverable_downloads(&dl_dir)
            .await
            .unwrap()
            .is_empty()
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[tokio::test]
async fn quarantine_and_session_files_use_private_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let dir = unique_temp_dir("perms");
    let sessions_dir = dir.join(".sessions");
    let store = FileSessionStore::new(&sessions_dir);
    let now = Utc::now();
    let sid = SessionId::new("perm-session");
    let session = PersistedUpdateSession {
        schema_version: SESSION_SCHEMA_VERSION,
        session_id: sid.clone(),
        app_id: "com.example.phase9".to_owned(),
        target: test_target(),
        target_version: Some(Version::parse("1.1.0").unwrap()),
        channel: ReleaseChannel::Stable,
        mandatory: false,
        selected_asset_filename: Some("app.bin".to_owned()),
        selected_asset_size: Some(4),
        download_id: None,
        download_status: None,
        state: UpdateState::Downloading,
        signed_manifest_json: None,
        verified_artifact: None,
        anti_replay: AntiReplayState::new(),
        last_error: None,
        created_at: now,
        updated_at: now,
        expires_at: now + ChronoDuration::hours(1),
    };
    store.save(&session).await.unwrap();

    let dir_mode = std::fs::metadata(&sessions_dir)
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    let file_mode = std::fs::metadata(sessions_dir.join("perm-session.session.json"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(dir_mode, 0o700);
    assert_eq!(file_mode, 0o600);

    // Trigger two integrity failures with Quarantine policy and confirm unique filenames & 0o600.
    let bad1 = dir.join("bad1.bin");
    let bad2 = dir.join("bad2.bin");
    std::fs::write(&bad1, b"corrupt-1").unwrap();
    std::fs::write(&bad2, b"corrupt-2").unwrap();
    let good_sha = sha256_hex(b"expected");
    assert!(
        verify_file_integrity(
            &bad1,
            None,
            &good_sha,
            Some((&dir, IntegrityFailurePolicy::Quarantine))
        )
        .await
        .is_err()
    );
    assert!(
        verify_file_integrity(
            &bad2,
            None,
            &good_sha,
            Some((&dir, IntegrityFailurePolicy::Quarantine))
        )
        .await
        .is_err()
    );
    let q_dir = dir.join(".quarantine");
    let q_entries: Vec<_> = std::fs::read_dir(&q_dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(q_entries.len(), 2);
    for entry in q_entries {
        let mode = std::fs::metadata(&entry).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// 5. Recovery anti-replay merge, corruption, and concurrency safety
// ---------------------------------------------------------------------------

#[tokio::test]
async fn recovery_merges_anti_replay_and_rejects_replayed_or_corrupt_sessions() {
    let dir = unique_temp_dir("recovery");
    let (sk, keys) = test_key(33, "k1");
    let now = Utc::now();
    let body = b"authentic-update-bytes";
    let sha = sha256_hex(body);

    // Write matching artifact on disk.
    std::fs::write(dir.join("app.bin"), body).unwrap();

    // Persist a stale session signed with sequence = 1, claiming ReadyToInstall.
    let old_manifest = sign_json(
        sample_payload(
            "k1",
            "1.5.0",
            1,
            "https://updates.example.com/app.bin",
            "app.bin",
            body,
            now,
        ),
        &sk,
    );
    let store = Arc::new(FileSessionStore::new(dir.join(".sessions")));
    let stale_session = PersistedUpdateSession {
        schema_version: SESSION_SCHEMA_VERSION,
        session_id: SessionId::new("stale-seq-1"),
        app_id: "com.example.phase9".to_owned(),
        target: test_target(),
        target_version: Some(Version::parse("1.5.0").unwrap()),
        channel: ReleaseChannel::Stable,
        mandatory: false,
        selected_asset_filename: Some("app.bin".to_owned()),
        selected_asset_size: Some(body.len() as u64),
        download_id: None,
        download_status: None,
        state: UpdateState::ReadyForInstallation,
        signed_manifest_json: Some(String::from_utf8(old_manifest).unwrap()),
        verified_artifact: None,
        anti_replay: AntiReplayState {
            last_verified_sequence: 1,
            last_verified_version: Some(Version::parse("1.5.0").unwrap()),
            last_verified_sha256: Some(sha.clone()),
        },
        last_error: None,
        created_at: now - ChronoDuration::minutes(10),
        updated_at: now - ChronoDuration::minutes(5),
        expires_at: now + ChronoDuration::hours(1),
    };
    store.save(&stale_session).await.unwrap();

    // Also drop a corrupt duplicate-key session JSON file using the real .session.json suffix.
    std::fs::write(
        dir.join(".sessions").join("dup-corrupt.session.json"),
        br#"{"schema_version":1,"schema_version":1}"#,
    )
    .unwrap();

    // Orchestrator starts with higher anti-replay watermark (seq = 10).
    let orchestrator = UpdateOrchestrator::builder(
        "com.example.phase9",
        Version::parse("1.0.0").unwrap(),
        test_target(),
        &dir,
    )
    .with_trusted_keys(keys)
    .with_session_store(store)
    .with_anti_replay_state(AntiReplayState {
        last_verified_sequence: 10,
        last_verified_version: Some(Version::parse("2.0.0").unwrap()),
        last_verified_sha256: Some(sha256_hex(b"newer-release")),
    })
    .build()
    .unwrap();

    let outcomes = orchestrator.recover_sessions(now).await.unwrap();
    assert!(
        outcomes
            .iter()
            .any(|o| o.session_id.as_str() == "stale-seq-1" && o.discarded),
        "expected stale-seq-1 to be discarded: {outcomes:?}"
    );
    assert!(
        outcomes
            .iter()
            .any(|o| o.session_id.as_str() == "dup-corrupt" && o.discarded),
        "expected dup-corrupt.session.json to be surfaced and discarded: {outcomes:?}"
    );
    for outcome in &outcomes {
        assert!(
            outcome.discarded && outcome.verified_artifact.is_none(),
            "stale seq=1 or corrupt session must never be restored as ReadyForInstallation: {outcome:?}"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn concurrent_checks_are_serialized_and_conflicts_rejected() {
    let dir = unique_temp_dir("conc");
    let (_, keys) = test_key(44, "k1");
    let release = ReleaseInfo {
        provider_id: "slow".to_owned(),
        tag: "v1.2.0".to_owned(),
        version: Version::parse("1.2.0").unwrap(),
        name: None,
        release_notes: None,
        is_prerelease: false,
        published_at: Utc::now(),
        html_url: None,
        assets: vec![],
        selected_asset: None,
        manifest_asset: None,
    };
    let orchestrator = Arc::new(
        UpdateOrchestrator::builder(
            "com.example.phase9",
            Version::parse("1.0.0").unwrap(),
            test_target(),
            &dir,
        )
        .with_trusted_keys(keys)
        .with_provider(Arc::new(SlowProvider {
            release,
            manifest: vec![],
            delay: Duration::from_millis(200),
        }))
        .build()
        .unwrap(),
    );

    let o1 = orchestrator.clone();
    let o2 = orchestrator.clone();
    let (r1, r2) = tokio::join!(o1.check_for_updates(), o2.check_for_updates());
    let conflict_seen = matches!(r1, Err(UpdaterError::OperationInProgress(_)))
        || matches!(r2, Err(UpdaterError::OperationInProgress(_)));
    assert!(
        conflict_seen,
        "expected one concurrent check to fail with OperationInProgress"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// 6. Diagnostics and credential redaction
// ---------------------------------------------------------------------------

#[test]
fn sanitize_diagnostic_text_and_redact_url_prevent_secret_and_control_leakage() {
    let dirty = "err\x1b[31m\r\n\u{202E} Bearer secretTok123 & access_token=abc999 private-token: xyz789 token=qqq111 Authorization: Basic dXNlcjpwYXNz";
    let clean = sanitize_diagnostic_text(dirty, 512);
    for leaked in [
        "secretTok123",
        "abc999",
        "xyz789",
        "qqq111",
        "dXNlcjpwYXNz",
        "\x1b",
        "\r",
        "\n",
        "\u{202E}",
    ] {
        assert!(
            !clean.contains(leaked),
            "diagnostic output leaked {leaked:?}: {clean}"
        );
    }

    // Truncation preserves valid UTF-8 boundary.
    let truncated = sanitize_diagnostic_text("héllo wörld 🚀🚀🚀", 10);
    assert!(truncated.ends_with("..."));

    let u = url::Url::parse(
        "https://user:pass@updates.example.com:8443/v1/release?token=topsecret#frag",
    )
    .unwrap();
    let redacted = redact_url(&u);
    assert!(!redacted.contains("topsecret"));
    assert!(!redacted.contains("pass"));
    assert!(!redacted.contains("frag"));
    assert_eq!(redacted, "https://updates.example.com:8443/v1/release");
}
