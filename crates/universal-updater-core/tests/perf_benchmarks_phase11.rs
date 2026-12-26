//! Phase 11 repeatable performance benchmark harness and optimization regression checks.
//!
//! Zero external benchmark crates are required. Execute timing benchmarks in release mode on
//! a host with Rust installed:
//! ```text
//! cargo test --release -p universal-updater-core --test perf_benchmarks_phase11 -- --ignored --nocapture
//! ```
//! Fast functional regression checks (non-ignored) run automatically during `cargo test`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::hint::black_box;
use std::io::Write;
use std::time::Instant;

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use ed25519_dalek::SigningKey;
use universal_updater_core::{
    AntiReplayState, Architecture, MANIFEST_SCHEMA_VERSION, ManifestExpectation, ManifestPayload,
    Platform, PlatformTarget, ReleaseChannel, SignedManifest, TrustedKeyStore, UpdatePolicy,
    UrlPolicy, Version, compute_file_sha256, reject_duplicate_json_keys, sanitize_diagnostic_text,
    sha256_hex, verify_manifest_json,
};

struct BenchFixture {
    manifest_json: Vec<u8>,
    trust_store: TrustedKeyStore,
    installed_version: Version,
    target: PlatformTarget,
    policy: UpdatePolicy,
    anti_replay: AntiReplayState,
    url_policy: UrlPolicy,
    now: DateTime<Utc>,
}

impl BenchFixture {
    fn build(seed: u8, key_id: &str, release_notes: Option<String>) -> Self {
        let sk = SigningKey::from_bytes(&[seed; 32]);
        let mut trust_store = TrustedKeyStore::new();
        trust_store
            .add_key_bytes(key_id, &sk.verifying_key().to_bytes())
            .unwrap();

        let now = Utc::now();
        let payload_bytes = b"universal-updater-phase11-benchmark-artifact";
        let payload = ManifestPayload {
            schema_version: MANIFEST_SCHEMA_VERSION,
            app_id: "com.example.phase11".to_owned(),
            version: Version::parse("2.4.1").unwrap(),
            channel: ReleaseChannel::Stable,
            min_supported_version: Some(Version::parse("1.0.0").unwrap()),
            sequence: 42,
            platform: Platform::Linux,
            architecture: Architecture::X86_64,
            asset_filename: "app-2.4.1-x86_64.tar.gz".to_owned(),
            asset_url: "https://updates.example.com/releases/app-2.4.1-x86_64.tar.gz".to_owned(),
            asset_size: payload_bytes.len() as u64,
            sha256: sha256_hex(payload_bytes),
            published_at: now - ChronoDuration::minutes(2),
            expires_at: now + ChronoDuration::hours(24),
            key_id: key_id.to_owned(),
            release_notes,
        };
        let manifest_json = serde_json::to_vec(&SignedManifest::sign(payload, &sk)).unwrap();
        let policy = UpdatePolicy {
            channel: ReleaseChannel::Stable,
            min_supported_version: Some(Version::parse("1.0.0").unwrap()),
            allow_downgrade: false,
            require_signed_manifest: true,
            ..UpdatePolicy::default()
        };
        Self {
            manifest_json,
            trust_store,
            installed_version: Version::parse("2.3.0").unwrap(),
            target: PlatformTarget::new(Platform::Linux, Architecture::X86_64),
            policy,
            anti_replay: AntiReplayState::default(),
            url_policy: UrlPolicy::default(),
            now,
        }
    }

    fn expectation(&self) -> ManifestExpectation<'_> {
        ManifestExpectation {
            app_id: "com.example.phase11",
            installed_version: &self.installed_version,
            target: &self.target,
            policy: &self.policy,
        }
    }
}

#[test]
fn diagnostic_redaction_preserves_multi_secret_scrubbing() {
    let input = "Authorization: Bearer secret-tok-123 Proxy-Authorization: Basic dXNlcjpwYXNz \
                 url=https://example.com?token=abc&API_KEY=xyz PRIVATE-TOKEN: glpat-999";
    let sanitized = sanitize_diagnostic_text(input, 512);
    assert!(!sanitized.contains("secret-tok-123"));
    assert!(!sanitized.contains("dXNlcjpwYXNz"));
    assert!(!sanitized.contains("abc"));
    assert!(!sanitized.contains("xyz"));
    assert!(!sanitized.contains("glpat-999"));
    assert!(sanitized.contains("[REDACTED]"));
}

#[test]
fn canonical_signing_bytes_handles_long_release_notes_deterministically() {
    let notes = "Changelog line.\n".repeat(512);
    let fixture = BenchFixture::build(7, "bench-key-1", Some(notes.clone()));
    let verified = verify_manifest_json(
        &fixture.manifest_json,
        &fixture.trust_store,
        &fixture.expectation(),
        &fixture.anti_replay,
        &fixture.url_policy,
        fixture.now,
    )
    .unwrap();
    assert_eq!(
        verified.payload().release_notes.as_deref(),
        Some(notes.as_str())
    );
    let first = verified.payload().canonical_signing_bytes();
    let second = verified.payload().canonical_signing_bytes();
    assert_eq!(first, second);
    assert!(first.len() > notes.len());
}

#[test]
#[ignore = "run explicitly with --release -- --ignored --nocapture"]
fn bench_version_parse_and_compare() {
    let versions = ["1.2.3", "2.0.0-rc.1", "10.20.30+build.456", "2.0.0"];
    let iterations = 50_000usize;
    let start = Instant::now();
    let mut ordered_sum = 0usize;
    for _ in 0..iterations {
        let a = Version::parse(black_box(versions[0])).unwrap();
        let b = Version::parse(black_box(versions[1])).unwrap();
        let c = Version::parse(black_box(versions[2])).unwrap();
        let d = Version::parse(black_box(versions[3])).unwrap();
        ordered_sum += usize::from(a < b) + usize::from(b < d) + usize::from(d < c);
    }
    let elapsed = start.elapsed();
    black_box(ordered_sum);
    let ops = (iterations * 4) as f64;
    let ns_per_op = elapsed.as_nanos() as f64 / ops;
    println!("bench_version_parse_and_compare: {elapsed:?} ({ns_per_op:.1} ns/parse)");
}

#[test]
#[ignore = "run explicitly with --release -- --ignored --nocapture"]
fn bench_manifest_parse_canonical_and_verify() {
    let notes = "Security and performance release notes entry.\n".repeat(128);
    let fixture = BenchFixture::build(11, "bench-key-2", Some(notes));
    let expectation = fixture.expectation();
    let iterations = 5_000usize;

    let start_dup = Instant::now();
    for _ in 0..iterations {
        reject_duplicate_json_keys(black_box(&fixture.manifest_json)).unwrap();
    }
    let dup_elapsed = start_dup.elapsed();

    let start_verify = Instant::now();
    for _ in 0..iterations {
        let verified = verify_manifest_json(
            black_box(&fixture.manifest_json),
            black_box(&fixture.trust_store),
            black_box(&expectation),
            black_box(&fixture.anti_replay),
            black_box(&fixture.url_policy),
            black_box(fixture.now),
        )
        .unwrap();
        black_box(verified);
    }
    let verify_elapsed = start_verify.elapsed();

    println!(
        "bench_reject_duplicate_json_keys: {dup_elapsed:?} ({:.1} us/op)",
        dup_elapsed.as_secs_f64() * 1_000_000.0 / iterations as f64
    );
    println!(
        "bench_verify_manifest_json (parse + dup-check + canonical + Ed25519): {verify_elapsed:?} ({:.1} us/op)",
        verify_elapsed.as_secs_f64() * 1_000_000.0 / iterations as f64
    );
}

#[test]
#[ignore = "run explicitly with --release -- --ignored --nocapture"]
fn bench_diagnostic_redaction() {
    let input = "HTTP request failed: Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig \
                 Proxy-Authorization: Basic c2VjcmV0OnBhc3M= \
                 redirect=https://cdn.example.com/pkg?access_token=tok123&x-api-key=key456";
    let iterations = 20_000usize;
    let start = Instant::now();
    let mut total_len = 0usize;
    for _ in 0..iterations {
        total_len += sanitize_diagnostic_text(black_box(input), 512).len();
    }
    let elapsed = start.elapsed();
    black_box(total_len);
    println!(
        "bench_diagnostic_redaction: {elapsed:?} ({:.2} us/op)",
        elapsed.as_secs_f64() * 1_000_000.0 / iterations as f64
    );
}

#[tokio::test]
#[ignore = "run explicitly with --release -- --ignored --nocapture"]
async fn bench_streaming_file_sha256_16mib() {
    let size_bytes: usize = 16 * 1024 * 1024;
    let path = std::env::temp_dir().join(format!("uu-phase11-sha256-{}.bin", std::process::id()));
    let chunk = vec![0xA5u8; 64 * 1024];
    {
        let mut file = std::fs::File::create(&path).unwrap();
        let mut written = 0usize;
        while written < size_bytes {
            file.write_all(&chunk).unwrap();
            written += chunk.len();
        }
        file.flush().unwrap();
    }

    let start = Instant::now();
    let digest = compute_file_sha256(&path).await.unwrap();
    let elapsed = start.elapsed();
    let _ = std::fs::remove_file(&path);
    assert_eq!(digest.len(), 64);

    let mib_per_sec = (size_bytes as f64 / (1024.0 * 1024.0)) / elapsed.as_secs_f64().max(1e-9);
    println!("bench_streaming_file_sha256_16mib: {elapsed:?} ({mib_per_sec:.1} MiB/s)");
}
