//! Unit, property-based, manifest, policy, state machine, and security tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cmp::Ordering;

use chrono::{DateTime, Duration, Utc};
use ed25519_dalek::SigningKey;
use proptest::prelude::*;
use universal_updater_core::{
    AntiReplayState, Architecture, ErrorKind, MANIFEST_SCHEMA_VERSION, ManifestExpectation,
    ManifestPayload, Platform, PlatformTarget, ReleaseAsset, ReleaseChannel, SignedManifest,
    TrustedKeyStore, UpdateEligibility, UpdatePolicy, UpdateState, UpdateStateMachine,
    UpdaterError, UrlPolicy, Version, parse_github_release_json, sanitize_asset_filename,
    select_asset_for_target, sha256_hex, verify_manifest, verify_manifest_json, verify_sha256_hex,
};

fn test_signing_key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn fixed_now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-06-01T12:00:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

fn sample_payload(key_id: &str, now: DateTime<Utc>) -> ManifestPayload {
    ManifestPayload {
        schema_version: MANIFEST_SCHEMA_VERSION,
        app_id: "com.example.demo".to_owned(),
        version: Version::parse("1.10.0").unwrap(),
        channel: ReleaseChannel::Stable,
        min_supported_version: Some(Version::parse("1.5.0").unwrap()),
        sequence: 10,
        platform: Platform::Android,
        architecture: Architecture::Arm64,
        asset_filename: "demo-1.10.0-arm64.apk".to_owned(),
        asset_url: "https://github.com/org/repo/releases/download/v1.10.0/demo-1.10.0-arm64.apk"
            .to_owned(),
        asset_size: 12_345,
        sha256: sha256_hex(b"verified-binary-payload"),
        published_at: now - Duration::hours(1),
        expires_at: now + Duration::days(7),
        key_id: key_id.to_owned(),
        release_notes: Some("Security and performance fixes".to_owned()),
    }
}

fn make_key_store(key_id: &str, signing_key: &SigningKey) -> TrustedKeyStore {
    let mut store = TrustedKeyStore::new();
    store.add_key(key_id, signing_key.verifying_key()).unwrap();
    store
}

// 1. Semantic version comparisons (including 4-part versions and build metadata)
#[test]
fn semantic_version_ordering_handles_numeric_and_four_part_versions() {
    let ordered = [
        "1.0.0",
        "1.9.9",
        "1.9.9.1",
        "1.9.9.2",
        "1.9.9.10",
        "1.10.0",
        "2.0.0-alpha",
        "2.0.0-alpha.1",
        "2.0.0-alpha.beta",
        "2.0.0-beta",
        "2.0.0-beta.1",
        "2.0.0-beta.2",
        "2.0.0-beta.11",
        "2.0.0-rc.1",
        "2.0.0",
    ];
    let parsed: Vec<Version> = ordered.iter().map(|s| Version::parse(s).unwrap()).collect();

    for i in 0..parsed.len() {
        assert_eq!(parsed[i].cmp(&parsed[i]), Ordering::Equal);
        for j in (i + 1)..parsed.len() {
            assert!(
                parsed[i] < parsed[j],
                "expected {} < {}",
                ordered[i],
                ordered[j]
            );
            assert!(
                parsed[j] > parsed[i],
                "expected {} > {}",
                ordered[j],
                ordered[i]
            );
        }
    }

    // Build metadata does not affect precedence.
    let a = Version::parse("1.2.3+build.1").unwrap();
    let b = Version::parse("1.2.3+build.999").unwrap();
    assert_eq!(a, b);
    assert_eq!(a.cmp(&b), Ordering::Equal);

    // Tag parsing allows leading v/V, strict parse rejects it.
    assert_eq!(
        Version::parse_tag("v1.10.0").unwrap(),
        Version::parse("1.10.0").unwrap()
    );
    assert!(Version::parse("v1.10.0").is_err());

    // 3-part vs explicit .0 4-part equivalence in ordering.
    assert_eq!(
        Version::parse("1.9.9")
            .unwrap()
            .cmp(&Version::parse("1.9.9.0").unwrap()),
        Ordering::Equal
    );
}

// 2. Prerelease comparisons
#[test]
fn prerelease_precedence_and_flags() {
    let beta1 = Version::parse("2.0.0-beta.1").unwrap();
    let beta2 = Version::parse("2.0.0-beta.2").unwrap();
    let beta10 = Version::parse("2.0.0-beta.10").unwrap();
    let stable = Version::parse("2.0.0").unwrap();

    assert!(beta1.is_prerelease());
    assert!(!beta1.is_stable());
    assert!(stable.is_stable());
    assert!(beta1 < beta2);
    assert!(beta2 < beta10);
    assert!(beta10 < stable);
    // Numeric prerelease identifier < alphanumeric prerelease identifier.
    assert!(Version::parse("2.0.0-1").unwrap() < Version::parse("2.0.0-alpha").unwrap());
}

// 3. Invalid versions
#[test]
fn invalid_versions_are_rejected() {
    let invalid = [
        "",
        "   ",
        "1.0.0\n",
        "1.0.0\r\n",
        " 1.0.0",
        "\t1.0.0",
        "1.0.0 ",
        "1.0.0\t",
        "1",
        "1.2",
        "1.2.3.4.5",
        "01.2.3",
        "1.02.3",
        "1.2.03",
        "1.2.3.04",
        "1.2.3-01",
        "1.2.3-",
        "1.2.3+",
        "1.2.3+a+b",
        "1.2.3-alpha..1",
        "1.2.a",
        "-1.2.3",
        "1.2.3 beta",
        "v1.2.3",
        "999999999999999999999999999999.0.0",
    ];
    for s in invalid {
        let err = Version::parse(s).unwrap_err();
        assert_eq!(
            err.kind(),
            ErrorKind::Validation,
            "expected error for '{s}'"
        );
    }
}

// Property-based test for Version ordering & roundtrip serialization.
proptest! {
    #[test]
    fn version_ordering_is_transitive_and_roundtrips(
        ma in 0u64..10, mi in 0u64..20, pa in 0u64..20, rev in proptest::option::of(0u64..5),
        mb in 0u64..10, nib in 0u64..20, pb in 0u64..20,
        mc in 0u64..10, nic in 0u64..20, pc in 0u64..20,
    ) {
        let mut a = Version::new(ma, mi, pa);
        a.revision = rev;
        let b = Version::new(mb, nib, pb);
        let c = Version::new(mc, nic, pc);

        // Display -> parse roundtrip preserves equality.
        let reparsed = Version::parse(&a.to_string()).unwrap();
        prop_assert_eq!(&a, &reparsed);

        // Antisymmetry.
        prop_assert_eq!(a.cmp(&b), b.cmp(&a).reverse());

        // Transitivity.
        if a <= b && b <= c {
            prop_assert!(a <= c);
        }
    }
}

// 4. GitHub release parsing & asset selection
#[test]
fn github_release_json_parses_and_selects_matching_asset() {
    let raw = br#"{
        "tag_name": "v1.10.0",
        "name": "Release 1.10.0",
        "body": "Bug fixes and improvements",
        "draft": false,
        "prerelease": false,
        "published_at": "2026-06-01T10:00:00Z",
        "html_url": "https://github.com/org/repo/releases/tag/v1.10.0",
        "assets": [
            {
                "name": "app-1.10.0-arm64-v8a.apk.sha256",
                "browser_download_url": "https://github.com/org/repo/releases/download/v1.10.0/app-1.10.0-arm64-v8a.apk.sha256",
                "size": 64
            },
            {
                "name": "app-1.10.0-armeabi-v7a.apk",
                "browser_download_url": "https://github.com/org/repo/releases/download/v1.10.0/app-1.10.0-armeabi-v7a.apk",
                "size": 1000
            },
            {
                "name": "app-1.10.0-arm64-v8a.apk",
                "browser_download_url": "https://github.com/org/repo/releases/download/v1.10.0/app-1.10.0-arm64-v8a.apk",
                "size": 2000,
                "content_type": "application/vnd.android.package-archive",
                "digest": "sha256:deadbeef"
            },
            {
                "name": "update-manifest.json",
                "browser_download_url": "https://github.com/org/repo/releases/download/v1.10.0/update-manifest.json",
                "size": 512
            },
            {
                "name": "insecure.apk",
                "browser_download_url": "http://example.com/insecure.apk",
                "size": 123
            }
        ]
    }"#;

    let target = PlatformTarget::new(Platform::Android, Architecture::Arm64);
    let release = parse_github_release_json(raw, &target, &UrlPolicy::strict_https()).unwrap();

    assert_eq!(release.version, Version::parse("1.10.0").unwrap());
    assert!(!release.is_prerelease);
    assert_eq!(
        release.release_notes.as_deref(),
        Some("Bug fixes and improvements")
    );
    // Insecure HTTP asset was stripped.
    assert!(release.assets.iter().all(|a| a.name != "insecure.apk"));
    // Exact arch asset selected, ignoring .sha256 sidecar.
    assert_eq!(
        release.selected_asset.as_ref().map(|a| a.name.as_str()),
        Some("app-1.10.0-arm64-v8a.apk")
    );
    // Manifest sidecar discovered.
    assert_eq!(
        release.manifest_asset.as_ref().map(|a| a.name.as_str()),
        Some("update-manifest.json")
    );

    // Fallback to universal asset when exact arch is absent.
    let assets = vec![ReleaseAsset {
        name: "my-tool-universal.apk".to_owned(),
        download_url: "https://example.com/my-tool-universal.apk".to_owned(),
        size: 100,
        content_type: None,
        unsigned_digest: None,
    }];
    let selected = select_asset_for_target(&assets, &target);
    assert_eq!(
        selected.map(|a| a.name.as_str()),
        Some("my-tool-universal.apk")
    );
}

// 5 & 6. Stable and prerelease policy evaluation
#[test]
fn channel_and_mandatory_update_policies() {
    let now = fixed_now();
    let installed = Version::parse("1.2.0").unwrap();
    let beta = Version::parse("2.0.0-beta.1").unwrap();
    let newer = Version::parse("1.3.0").unwrap();

    let stable_policy = UpdatePolicy {
        channel: ReleaseChannel::Stable,
        ..UpdatePolicy::default()
    };
    assert_eq!(
        stable_policy.evaluate_eligibility(&installed, &beta, true, None, now),
        UpdateEligibility::IneligibleChannel
    );

    let pre_policy = UpdatePolicy {
        channel: ReleaseChannel::Prerelease,
        ..UpdatePolicy::default()
    };
    assert_eq!(
        pre_policy.evaluate_eligibility(&installed, &beta, true, None, now),
        UpdateEligibility::Available { mandatory: false }
    );
    // Stable release is also accepted on prerelease channel (beta moves to stable when caught up).
    assert_eq!(
        pre_policy.evaluate_eligibility(&installed, &newer, false, None, now),
        UpdateEligibility::Available { mandatory: false }
    );

    // Skip and snooze apply to optional updates.
    let skipped_policy = UpdatePolicy {
        skipped_version: Some(newer.clone()),
        ..UpdatePolicy::default()
    };
    assert_eq!(
        skipped_policy.evaluate_eligibility(&installed, &newer, false, None, now),
        UpdateEligibility::Skipped
    );

    let snoozed_policy = UpdatePolicy {
        snoozed_until: Some(now + Duration::days(3)),
        ..UpdatePolicy::default()
    };
    assert!(matches!(
        snoozed_policy.evaluate_eligibility(&installed, &newer, false, None, now),
        UpdateEligibility::Snoozed { .. }
    ));

    // Mandatory update overrides skip, snooze, and mute.
    let mandatory_policy = UpdatePolicy {
        skipped_version: Some(newer.clone()),
        snoozed_until: Some(now + Duration::days(7)),
        prompts_muted: true,
        min_supported_version: Some(Version::parse("1.3.0").unwrap()),
        ..UpdatePolicy::default()
    };
    assert_eq!(
        mandatory_policy.evaluate_eligibility(&installed, &newer, false, None, now),
        UpdateEligibility::Available { mandatory: true }
    );
}

// 7 & 8. Manifest serialization, deterministic signing bytes, key rotation
#[test]
fn manifest_serialization_signature_verification_and_key_rotation() {
    let now = fixed_now();
    let old_key = test_signing_key(1);
    let new_key = test_signing_key(2);
    let payload = sample_payload("key-2026-01", now);
    let signed = SignedManifest::sign(payload.clone(), &old_key);

    let json_a = serde_json::to_vec(&signed).unwrap();
    // Pretty-printed JSON with different whitespace produces identical canonical bytes.
    let json_b = serde_json::to_vec_pretty(&signed).unwrap();
    assert_ne!(json_a, json_b);

    let mut store = make_key_store("key-2026-01", &old_key);
    store
        .add_key("key-2026-02", new_key.verifying_key())
        .unwrap();

    let policy = UpdatePolicy::default();
    let installed = Version::parse("1.9.0").unwrap();
    let target = PlatformTarget::new(Platform::Android, Architecture::Arm64);
    let expectation = ManifestExpectation {
        app_id: "com.example.demo",
        installed_version: &installed,
        target: &target,
        policy: &policy,
    };
    let anti_replay = AntiReplayState::new();

    let v1 = verify_manifest_json(
        &json_a,
        &store,
        &expectation,
        &anti_replay,
        &UrlPolicy::strict_https(),
        now,
    )
    .unwrap();
    let v2 = verify_manifest_json(
        &json_b,
        &store,
        &expectation,
        &anti_replay,
        &UrlPolicy::strict_https(),
        now,
    )
    .unwrap();
    assert_eq!(v1.payload(), v2.payload());

    // Unknown extra field rejected.
    let mut obj: serde_json::Value = serde_json::from_slice(&json_a).unwrap();
    obj["extra_field"] = serde_json::Value::String("sneaky".to_owned());
    let extra_json = serde_json::to_vec(&obj).unwrap();
    assert!(
        verify_manifest_json(
            &extra_json,
            &store,
            &expectation,
            &anti_replay,
            &UrlPolicy::strict_https(),
            now,
        )
        .is_err()
    );

    // Revoking the old key immediately rejects manifests signed with it,
    // while new key manifests still verify cleanly.
    store.revoke_key("key-2026-01");
    assert!(matches!(
        verify_manifest(
            &signed,
            &store,
            &expectation,
            &anti_replay,
            &UrlPolicy::strict_https(),
            now,
        ),
        Err(UpdaterError::UntrustedKey(_))
    ));

    let rotated_payload = sample_payload("key-2026-02", now);
    let rotated_signed = SignedManifest::sign(rotated_payload, &new_key);
    assert!(
        verify_manifest(
            &rotated_signed,
            &store,
            &expectation,
            &anti_replay,
            &UrlPolicy::strict_https(),
            now,
        )
        .is_ok()
    );
}

// 9. Invalid signatures
#[test]
fn tampered_manifest_or_bad_signature_is_rejected() {
    let now = fixed_now();
    let key = test_signing_key(7);
    let other_key = test_signing_key(8);
    let store = make_key_store("prod-1", &key);
    let policy = UpdatePolicy::default();
    let installed = Version::parse("1.0.0").unwrap();
    let target = PlatformTarget::new(Platform::Android, Architecture::Arm64);
    let expectation = ManifestExpectation {
        app_id: "com.example.demo",
        installed_version: &installed,
        target: &target,
        policy: &policy,
    };
    let anti_replay = AntiReplayState::new();

    // Tamper release notes after signing.
    let mut tampered = SignedManifest::sign(sample_payload("prod-1", now), &key);
    tampered.payload.release_notes = Some("Injected malicious changelog".to_owned());
    assert!(matches!(
        verify_manifest(
            &tampered,
            &store,
            &expectation,
            &anti_replay,
            &UrlPolicy::strict_https(),
            now
        ),
        Err(UpdaterError::InvalidSignature)
    ));

    // Signed with wrong private key under a trusted key_id.
    let wrong_signer = SignedManifest::sign(sample_payload("prod-1", now), &other_key);
    assert!(matches!(
        verify_manifest(
            &wrong_signer,
            &store,
            &expectation,
            &anti_replay,
            &UrlPolicy::strict_https(),
            now
        ),
        Err(UpdaterError::InvalidSignature)
    ));

    // Malformed signature hex.
    let mut bad_hex = SignedManifest::sign(sample_payload("prod-1", now), &key);
    bad_hex.signature = "NOT-HEX".to_owned();
    assert!(matches!(
        verify_manifest(
            &bad_hex,
            &store,
            &expectation,
            &anti_replay,
            &UrlPolicy::strict_https(),
            now
        ),
        Err(UpdaterError::InvalidSignature)
    ));
}

// 10. Expired manifests
#[test]
fn expired_and_future_manifests_are_rejected() {
    let now = fixed_now();
    let key = test_signing_key(3);
    let store = make_key_store("prod-1", &key);
    let policy = UpdatePolicy::default();
    let installed = Version::parse("1.0.0").unwrap();
    let target = PlatformTarget::new(Platform::Android, Architecture::Arm64);
    let expectation = ManifestExpectation {
        app_id: "com.example.demo",
        installed_version: &installed,
        target: &target,
        policy: &policy,
    };
    let anti_replay = AntiReplayState::new();

    let mut expired_payload = sample_payload("prod-1", now);
    expired_payload.published_at = now - Duration::days(10);
    expired_payload.expires_at = now - Duration::seconds(1);
    let expired = SignedManifest::sign(expired_payload, &key);
    assert!(matches!(
        verify_manifest(
            &expired,
            &store,
            &expectation,
            &anti_replay,
            &UrlPolicy::strict_https(),
            now
        ),
        Err(UpdaterError::ManifestExpired { .. })
    ));

    let mut future_payload = sample_payload("prod-1", now);
    future_payload.published_at = now + Duration::hours(2);
    future_payload.expires_at = now + Duration::days(7);
    let future = SignedManifest::sign(future_payload, &key);
    assert!(matches!(
        verify_manifest(
            &future,
            &store,
            &expectation,
            &anti_replay,
            &UrlPolicy::strict_https(),
            now
        ),
        Err(UpdaterError::ManifestNotYetValid { .. })
    ));
}

// 11. Replay protection & 17. Downgrade prevention
#[test]
fn replay_and_downgrade_attacks_are_rejected() {
    let now = fixed_now();
    let key = test_signing_key(9);
    let store = make_key_store("prod-1", &key);
    let policy = UpdatePolicy::default();
    let installed = Version::parse("1.9.0").unwrap();
    let target = PlatformTarget::new(Platform::Android, Architecture::Arm64);
    let expectation = ManifestExpectation {
        app_id: "com.example.demo",
        installed_version: &installed,
        target: &target,
        policy: &policy,
    };

    let mut anti_replay = AntiReplayState::new();
    let m10 = SignedManifest::sign(sample_payload("prod-1", now), &key);
    let verified = verify_manifest(
        &m10,
        &store,
        &expectation,
        &anti_replay,
        &UrlPolicy::strict_https(),
        now,
    )
    .unwrap();
    anti_replay.record(&verified);

    // Identical re-check at sequence 10 is idempotent.
    assert!(
        verify_manifest(
            &m10,
            &store,
            &expectation,
            &anti_replay,
            &UrlPolicy::strict_https(),
            now
        )
        .is_ok()
    );

    // Lower sequence is rejected as replay.
    let mut old_seq = sample_payload("prod-1", now);
    old_seq.sequence = 9;
    let m9 = SignedManifest::sign(old_seq, &key);
    assert!(matches!(
        verify_manifest(
            &m9,
            &store,
            &expectation,
            &anti_replay,
            &UrlPolicy::strict_https(),
            now
        ),
        Err(UpdaterError::ReplayDetected(_))
    ));

    // Same sequence with altered SHA-256 is rejected as replay/substitution.
    let mut mutated_same_seq = sample_payload("prod-1", now);
    mutated_same_seq.sha256 = sha256_hex(b"different-artifact");
    let m10_alt = SignedManifest::sign(mutated_same_seq, &key);
    assert!(matches!(
        verify_manifest(
            &m10_alt,
            &store,
            &expectation,
            &anti_replay,
            &UrlPolicy::strict_https(),
            now
        ),
        Err(UpdaterError::ReplayDetected(_))
    ));

    // Higher sequence with older version than installed is rejected as downgrade.
    let mut downgrade_payload = sample_payload("prod-1", now);
    downgrade_payload.sequence = 11;
    downgrade_payload.version = Version::parse("1.8.0").unwrap();
    downgrade_payload.min_supported_version = None;
    let m_down = SignedManifest::sign(downgrade_payload, &key);
    assert!(matches!(
        verify_manifest(
            &m_down,
            &store,
            &expectation,
            &anti_replay,
            &UrlPolicy::strict_https(),
            now
        ),
        Err(UpdaterError::DowngradeRejected { .. })
    ));
}

// 12. SHA-256 verification helper
#[test]
fn sha256_verification_is_strict() {
    let valid = sha256_hex(b"hello world");
    assert_eq!(valid.len(), 64);
    assert!(verify_sha256_hex(&valid, &valid).is_ok());

    let wrong = sha256_hex(b"hello worlD");
    assert!(matches!(
        verify_sha256_hex(&valid, &wrong),
        Err(UpdaterError::ChecksumMismatch { .. })
    ));

    // Uppercase rejected.
    let upper = valid.to_ascii_uppercase();
    assert!(verify_sha256_hex(&valid, &upper).is_err());
}

// 18. State machine transitions
#[test]
fn state_machine_enforces_valid_transitions() {
    let mut sm = UpdateStateMachine::new();
    assert_eq!(sm.current(), UpdateState::Idle);

    // Impossible transition from Idle straight to Verified.
    assert!(matches!(
        sm.transition(UpdateState::Verified),
        Err(UpdaterError::InvalidStateTransition { .. })
    ));
    // Impossible transition from Idle straight to Downloading.
    assert!(sm.transition(UpdateState::Downloading).is_err());

    // Happy path through all core states.
    sm.transition(UpdateState::Checking).unwrap();
    sm.transition(UpdateState::UpdateAvailable).unwrap();
    sm.transition(UpdateState::Downloading).unwrap();
    sm.transition(UpdateState::DownloadPaused).unwrap();
    sm.transition(UpdateState::Downloading).unwrap();
    sm.transition(UpdateState::Downloaded).unwrap();
    sm.transition(UpdateState::Verifying).unwrap();
    sm.transition(UpdateState::Verified).unwrap();
    sm.reset().unwrap();
    assert_eq!(sm.current(), UpdateState::Idle);
    assert_eq!(sm.transition_count(), 9);

    // Verify failure & cancellation paths.
    sm.transition(UpdateState::Checking).unwrap();
    sm.fail(&UpdaterError::Timeout("net timeout".to_owned()))
        .unwrap();
    assert_eq!(sm.current(), UpdateState::Failed);
    assert_eq!(sm.last_error().map(|(k, _)| k), Some(ErrorKind::Timeout));
    sm.transition(UpdateState::Checking).unwrap();
    assert!(sm.last_error().is_none());
    sm.transition(UpdateState::Cancelled).unwrap();
    assert_eq!(sm.current(), UpdateState::Cancelled);
}

// 19. Invalid URLs & path traversal protection
#[test]
fn url_policy_and_filename_sanitization_reject_unsafe_inputs() {
    let policy = UrlPolicy::strict_https();

    let bad_urls = [
        "",
        "http://example.com/update.apk",
        "ftp://example.com/update.apk",
        "javascript:alert(1)",
        "https://user:pass@example.com/update.apk",
        "https://example.com/bad\nheader",
        "not-a-url",
    ];
    for u in bad_urls {
        assert!(
            policy.validate_url(u).is_err(),
            "expected URL rejection for '{u}'"
        );
    }
    assert!(
        policy
            .validate_url("https://api.github.com/repos/a/b/releases/latest")
            .is_ok()
    );

    let bad_names = [
        "",
        ".",
        "..",
        "../app.apk",
        "sub/app.apk",
        "sub\\app.apk",
        "app..apk",
        "app.apk.",
        " app.apk",
        "app.apk ",
        "CON.apk",
        "nul",
        "bad:name.apk",
        "bad\0name.apk",
    ];
    for name in bad_names {
        assert!(
            sanitize_asset_filename(name).is_err(),
            "expected filename rejection for '{name}'"
        );
    }
    assert_eq!(
        sanitize_asset_filename("app-1.10.0_arm64.apk").unwrap(),
        "app-1.10.0_arm64.apk"
    );
}
