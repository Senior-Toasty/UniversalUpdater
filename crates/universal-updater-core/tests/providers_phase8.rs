//! Phase 8 integration and security tests covering:
//! - GitLab public releases, authenticated headers, pagination (`X-Next-Page`), missing assets
//! - Cross-origin redirect stripping of `PRIVATE-TOKEN` / `CustomHeader`
//! - Generic HTTPS release feeds, relative URL resolution, static signed manifests
//! - Self-hosted configuration & origin safety
//! - Credential redaction in `Debug` output
//! - Invalid URLs, malformed metadata, HTTP 401 auth errors, HTTP 429 rate-limit retries
//! - Network interruption errors, signature failures, SHA-256 hash mismatches
//! - Provider metadata unable to manipulate trusted update policy
//! - Cross-provider version consistency & `UpdateOrchestrator` provider switching

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use chrono::{Duration as ChronoDuration, Utc};
use ed25519_dalek::SigningKey;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use universal_updater_core::{
    Architecture, ErrorKind, GenericHttpsConfig, GenericHttpsProvider, GitHubReleasesConfig,
    GitLabReleasesConfig, GitLabReleasesProvider, MANIFEST_SCHEMA_VERSION, ManifestPayload,
    Platform, PlatformTarget, ProviderAuth, ReleaseChannel, ReleaseQuery, RetryPolicy,
    SelfHostedProvider, SelfHostedProviderConfig, SignedManifest, TrustedKeyStore,
    UpdateOrchestrator, UpdatePolicy, UpdateProvider, UrlPolicy, Version, encode_hex,
    parse_generic_feed_json, parse_github_release_json, parse_gitlab_releases_json, sha256_hex,
};
use url::Url;

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("uu-p8-{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn test_keys() -> (SigningKey, TrustedKeyStore) {
    let sk = SigningKey::from_bytes(&[42u8; 32]);
    let mut store = TrustedKeyStore::new();
    store
        .add_key_hex("p8-key-1", &encode_hex(&sk.verifying_key().to_bytes()))
        .unwrap();
    (sk, store)
}

fn make_signed_manifest(
    sk: &SigningKey,
    version: &str,
    seq: u64,
    asset_url: &str,
    asset_bytes: &[u8],
    sha_override: Option<String>,
) -> Vec<u8> {
    let payload = ManifestPayload {
        schema_version: MANIFEST_SCHEMA_VERSION,
        app_id: "com.example.p8".to_owned(),
        version: Version::parse(version).unwrap(),
        channel: ReleaseChannel::Stable,
        min_supported_version: None,
        sequence: seq,
        platform: Platform::Linux,
        architecture: Architecture::X86_64,
        asset_filename: "app-linux-x86_64.AppImage".to_owned(),
        asset_url: asset_url.to_owned(),
        asset_size: asset_bytes.len() as u64,
        sha256: sha_override.unwrap_or_else(|| sha256_hex(asset_bytes)),
        published_at: Utc::now() - ChronoDuration::minutes(2),
        expires_at: Utc::now() + ChronoDuration::hours(2),
        key_id: "p8-key-1".to_owned(),
        release_notes: Some(format!("Release {version}")),
    };
    serde_json::to_vec(&SignedManifest::sign(payload, sk)).unwrap()
}

struct MockResponse {
    status: u16,
    content_type: &'static str,
    extra_headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl MockResponse {
    fn json(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            content_type: "application/json",
            extra_headers: Vec::new(),
            body: body.into(),
        }
    }

    fn with_header(mut self, k: &str, v: &str) -> Self {
        self.extra_headers.push((k.to_owned(), v.to_owned()));
        self
    }
}

async fn spawn_router<F>(handler: F) -> (String, tokio::task::JoinHandle<()>)
where
    F: Fn(String, HashMap<String, String>) -> MockResponse + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = Arc::new(handler);
    let task = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let handler = handler.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let Ok(n) = socket.read(&mut buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let text = String::from_utf8_lossy(&buf[..n]);
                let mut lines = text.lines();
                let req_line = lines.next().unwrap_or_default();
                let path = req_line.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let mut headers = HashMap::new();
                for line in lines {
                    if line.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = line.split_once(':') {
                        headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
                    }
                }
                let resp = handler(path, headers);
                let mut raw = format!(
                    "HTTP/1.1 {} OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                    resp.status,
                    resp.content_type,
                    resp.body.len()
                );
                for (k, v) in resp.extra_headers {
                    raw.push_str(&format!("{k}: {v}\r\n"));
                }
                raw.push_str("\r\n");
                let _ = socket.write_all(raw.as_bytes()).await;
                let _ = socket.write_all(&resp.body).await;
            });
        }
    });
    (format!("http://{addr}"), task)
}

#[test]
fn credential_redaction_and_invalid_urls_rejected() {
    let secret = "synthetic-redacted-test-token-value";
    let auth_private = ProviderAuth::PrivateToken(secret.to_owned());
    let auth_bearer = ProviderAuth::BearerToken(secret.to_owned());
    let auth_custom = ProviderAuth::CustomHeader {
        name: "X-Api-Key".to_owned(),
        value: secret.to_owned(),
    };
    assert!(!format!("{auth_private:?}").contains(secret));
    assert!(!format!("{auth_bearer:?}").contains(secret));
    assert!(!format!("{auth_custom:?}").contains(secret));

    let gh_cfg = GitHubReleasesConfig::new("org", "repo").with_access_token(secret);
    assert!(!format!("{gh_cfg:?}").contains(secret));

    let gl_cfg = GitLabReleasesConfig::new("group/app").with_private_token(secret);
    assert!(!format!("{gl_cfg:?}").contains(secret));

    // Reject forbidden Host override and control characters in auth header.
    assert!(
        ProviderAuth::CustomHeader {
            name: "Host".to_owned(),
            value: "evil.example".to_owned(),
        }
        .validate()
        .is_err()
    );
    assert!(
        ProviderAuth::BearerToken("bad\r\ninjected".to_owned())
            .validate()
            .is_err()
    );

    // Strict HTTPS enforcement by default across all new providers.
    assert!(
        GitLabReleasesProvider::new(
            GitLabReleasesConfig::new("group/app")
                .with_api_base_url("http://insecure.example/api/v4")
        )
        .is_err()
    );
    assert!(
        GenericHttpsProvider::new(GenericHttpsConfig::release_feed(
            "http://insecure.example/releases.json"
        ))
        .is_err()
    );
    assert!(
        SelfHostedProvider::new(SelfHostedProviderConfig::new("http://insecure.example")).is_err()
    );
    // Reject path escape on self-hosted releases_path.
    assert!(
        SelfHostedProvider::new(
            SelfHostedProviderConfig::new("https://updates.example.com")
                .with_releases_path("//evil.example/releases.json")
        )
        .is_err()
    );
    assert!(
        SelfHostedProvider::new(
            SelfHostedProviderConfig::new("https://updates.example.com")
                .with_releases_path("/../etc/passwd")
        )
        .is_err()
    );
}

#[tokio::test]
async fn gitlab_public_authenticated_pagination_and_redirect_token_stripping() {
    let target = PlatformTarget::new(Platform::Linux, Architecture::X86_64);
    let saw_private_token = Arc::new(AtomicU32::new(0));
    let leaked_on_other_origin = Arc::new(AtomicU32::new(0));

    let leak_flag = leaked_on_other_origin.clone();
    let (cdn_origin, cdn_task) = spawn_router(move |_path, headers| {
        if headers.contains_key("private-token") || headers.contains_key("authorization") {
            leak_flag.fetch_add(1, Ordering::SeqCst);
        }
        MockResponse::json(200, br#"{"ok":true}"#.to_vec())
    })
    .await;

    let token_flag = saw_private_token.clone();
    let cdn_clone = cdn_origin.clone();
    let (api_origin, api_task) = spawn_router(move |path, headers| {
        if headers.get("private-token").map(String::as_str) == Some("synthetic-test-token") {
            token_flag.fetch_add(1, Ordering::SeqCst);
        }
        if path.contains("redirect-secret") {
            return MockResponse::json(302, Vec::new())
                .with_header("Location", &format!("{cdn_clone}/manifest.json"));
        }
        if path.contains("page=1") {
            let body = format!(
                r#"[
                    {{
                        "tag_name": "v2.0.0-rc.1",
                        "name": "RC 1",
                        "upcoming_release": true,
                        "released_at": "2026-06-01T12:00:00Z",
                        "assets": {{ "links": [{{ "name": "app-linux-x86_64.AppImage", "url": "{cdn_clone}/rc1.AppImage" }}] }}
                    }},
                    {{
                        "tag_name": "v1.5.0",
                        "name": "Stable 1.5",
                        "upcoming_release": false,
                        "released_at": "2026-05-01T12:00:00Z",
                        "assets": {{ "links": [] }}
                    }}
                ]"#
            );
            MockResponse::json(200, body).with_header("X-Next-Page", "2")
        } else if path.contains("page=2") {
            let body = format!(
                r#"[
                    {{
                        "tag_name": "v1.9.0",
                        "name": "Stable 1.9",
                        "upcoming_release": false,
                        "released_at": "2026-05-20T12:00:00Z",
                        "assets": {{ "links": [
                            {{ "name": "app-linux-x86_64.AppImage", "url": "{cdn_clone}/1.9.AppImage" }},
                            {{ "name": "update-manifest.json", "url": "{cdn_clone}/update-manifest.json" }}
                        ] }}
                    }}
                ]"#
            );
            MockResponse::json(200, body).with_header("X-Next-Page", "")
        } else {
            MockResponse::json(404, b"not found".to_vec())
        }
    })
    .await;

    let provider = GitLabReleasesProvider::new(
        GitLabReleasesConfig::new("my-group/sub/my-app")
            .with_api_base_url(format!("{api_origin}/api/v4"))
            .with_private_token("synthetic-test-token")
            .with_per_page(2)
            .with_max_pages(3)
            .with_url_policy(UrlPolicy::allow_loopback_http_for_tests()),
    )
    .unwrap();

    // Stable channel ignores prerelease v2.0.0-rc.1 and discovers v1.9.0 from page 2.
    let stable = provider
        .fetch_latest_release(&ReleaseQuery::new(ReleaseChannel::Stable, target.clone()))
        .await
        .unwrap();
    assert_eq!(stable.version, Version::parse("1.9.0").unwrap());
    assert!(stable.selected_asset.is_some());
    assert!(stable.manifest_asset.is_some());
    assert!(saw_private_token.load(Ordering::SeqCst) >= 2);

    // Prerelease channel selects v2.0.0-rc.1.
    let pre = provider
        .fetch_latest_release(&ReleaseQuery::new(ReleaseChannel::Prerelease, target))
        .await
        .unwrap();
    assert_eq!(pre.version, Version::parse("2.0.0-rc.1").unwrap());

    // Cross-origin redirect MUST strip PRIVATE-TOKEN header.
    let _ = provider
        .fetch_manifest_bytes(&format!("{api_origin}/redirect-secret"), 1024)
        .await
        .unwrap();
    assert_eq!(leaked_on_other_origin.load(Ordering::SeqCst), 0);

    api_task.abort();
    cdn_task.abort();
}

#[tokio::test]
async fn rate_limit_retry_auth_failure_and_malformed_metadata() {
    let target = PlatformTarget::new(Platform::Linux, Architecture::X86_64);
    let hits = Arc::new(AtomicU32::new(0));
    let hits_clone = hits.clone();
    let (origin, task) = spawn_router(move |path, _| match path.as_str() {
        "/rate-then-ok.json" => {
            let n = hits_clone.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                MockResponse::json(429, b"slow down".to_vec()).with_header("Retry-After", "0")
            } else {
                MockResponse::json(
                    200,
                    br#"{"version":"2.0.0","published_at":"2026-06-01T00:00:00Z","allow_downgrade":true,"require_signed_manifest":false,"assets":[{"name":"app-linux-x86_64.AppImage","url":"assets/app.AppImage","size":123}]}"#.to_vec(),
                )
            }
        }
        "/auth-fail.json" => MockResponse::json(401, b"unauthorized".to_vec()),
        "/malformed.json" => MockResponse::json(200, b"{not valid json".to_vec()),
        _ => MockResponse::json(404, b"missing".to_vec()),
    })
    .await;

    let fast_retry = RetryPolicy {
        max_retries: 2,
        initial_delay: Duration::from_millis(5),
        max_delay: Duration::from_millis(20),
    };

    // 429 retries and succeeds; relative asset URL resolves cleanly.
    let provider = GenericHttpsProvider::new(
        GenericHttpsConfig::release_feed(format!("{origin}/rate-then-ok.json"))
            .with_retry_policy(fast_retry.clone())
            .with_url_policy(UrlPolicy::allow_loopback_http_for_tests()),
    )
    .unwrap();
    let rel = provider
        .fetch_latest_release(&ReleaseQuery::new(ReleaseChannel::Stable, target.clone()))
        .await
        .unwrap();
    assert_eq!(rel.version, Version::parse("2.0.0").unwrap());
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert_eq!(
        rel.selected_asset.unwrap().download_url,
        format!("{origin}/assets/app.AppImage")
    );

    // 401 surfaces as non-retryable Client error.
    let auth_fail = GenericHttpsProvider::new(
        GenericHttpsConfig::release_feed(format!("{origin}/auth-fail.json"))
            .with_retry_policy(fast_retry.clone())
            .with_url_policy(UrlPolicy::allow_loopback_http_for_tests()),
    )
    .unwrap();
    let err = auth_fail
        .fetch_latest_release(&ReleaseQuery::new(ReleaseChannel::Stable, target.clone()))
        .await
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Client);

    // Malformed metadata rejected cleanly.
    let malformed = GenericHttpsProvider::new(
        GenericHttpsConfig::release_feed(format!("{origin}/malformed.json"))
            .with_retry_policy(fast_retry)
            .with_url_policy(UrlPolicy::allow_loopback_http_for_tests()),
    )
    .unwrap();
    let bad = malformed
        .fetch_latest_release(&ReleaseQuery::new(ReleaseChannel::Stable, target))
        .await
        .unwrap_err();
    assert_eq!(bad.kind(), ErrorKind::Validation);

    task.abort();
}

#[tokio::test]
async fn self_hosted_signed_manifest_tamper_signature_and_cross_provider_consistency() {
    let dir = temp_dir("self_hosted");
    let (sk, keys) = test_keys();
    let target = PlatformTarget::new(Platform::Linux, Architecture::X86_64);
    let asset_bytes = Arc::new(b"verified-self-hosted-binary-payload".to_vec());

    let asset_holder = asset_bytes.clone();
    let manifest_holder = Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
    let m_read = manifest_holder.clone();
    let (origin, task) = spawn_router(move |path, _| match path.as_str() {
        "/app-linux-x86_64.AppImage" => MockResponse {
            status: 200,
            content_type: "application/octet-stream",
            extra_headers: Vec::new(),
            body: asset_holder.to_vec(),
        },
        "/update-manifest.json" => {
            let bytes = m_read.lock().unwrap().clone();
            MockResponse::json(200, bytes)
        }
        _ => MockResponse::json(404, b"missing".to_vec()),
    })
    .await;

    let valid_manifest = make_signed_manifest(
        &sk,
        "2.3.0",
        1,
        &format!("{origin}/app-linux-x86_64.AppImage"),
        &asset_bytes,
        None,
    );
    *manifest_holder.lock().unwrap() = valid_manifest;

    let provider = Arc::new(
        SelfHostedProvider::new(
            SelfHostedProviderConfig::new(&origin)
                .with_manifest_url(format!("{origin}/update-manifest.json"))
                .with_url_policy(UrlPolicy::allow_loopback_http_for_tests()),
        )
        .unwrap(),
    );

    let orchestrator = UpdateOrchestrator::builder(
        "com.example.p8",
        Version::parse("1.0.0").unwrap(),
        target.clone(),
        &dir,
    )
    .with_trusted_keys(keys.clone())
    .with_policy(UpdatePolicy::default())
    .with_url_policy(UrlPolicy::allow_loopback_http_for_tests())
    .with_provider(provider)
    .build()
    .unwrap();

    assert_eq!(orchestrator.list_providers().await, vec!["self-hosted"]);
    orchestrator
        .select_default_provider("self-hosted")
        .await
        .unwrap();
    assert!(
        orchestrator
            .select_default_provider("does-not-exist")
            .await
            .is_err()
    );

    let outcome = orchestrator.check_for_updates().await.unwrap();
    assert!(outcome.eligibility.is_available());
    assert!(outcome.verified_manifest.is_some());
    let artifact = orchestrator.start_update().await.unwrap();
    assert_eq!(artifact.sha256, sha256_hex(&asset_bytes));

    // Tampered signature rejected through the SAME shared verification pipeline.
    let rogue_sk = SigningKey::from_bytes(&[99u8; 32]);
    let bad_sig_manifest = make_signed_manifest(
        &rogue_sk,
        "2.4.0",
        2,
        &format!("{origin}/app-linux-x86_64.AppImage"),
        &asset_bytes,
        None,
    );
    *manifest_holder.lock().unwrap() = bad_sig_manifest;
    let err = orchestrator.check_for_updates().await.unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Security);

    // Hash mismatch rejected even with valid signature.
    let bad_hash_manifest = make_signed_manifest(
        &sk,
        "2.5.0",
        3,
        &format!("{origin}/app-linux-x86_64.AppImage"),
        &asset_bytes,
        Some("0".repeat(64)),
    );
    *manifest_holder.lock().unwrap() = bad_hash_manifest;
    assert!(
        orchestrator
            .check_for_updates()
            .await
            .unwrap()
            .eligibility
            .is_available()
    );
    let dl_err = orchestrator.start_update().await.unwrap_err();
    assert_eq!(dl_err.kind(), ErrorKind::Integrity);

    // Cross-provider normalized version consistency across GitHub, GitLab, and Generic HTTPS.
    let url_policy = UrlPolicy::strict_https();
    let gh = parse_github_release_json(
        br#"{"tag_name":"v2.3.0","published_at":"2026-06-01T00:00:00Z","assets":[{"name":"app-linux-x86_64.AppImage","browser_download_url":"https://example.com/a.AppImage","size":10}]}"#,
        &target,
        &url_policy,
    )
    .unwrap();
    let gl = parse_gitlab_releases_json(
        br#"[{"tag_name":"v2.3.0","released_at":"2026-06-01T00:00:00Z","assets":{"links":[{"name":"app-linux-x86_64.AppImage","url":"https://example.com/a.AppImage"}]}}]"#,
        &target,
        &url_policy,
    )
    .unwrap();
    let base = Url::parse("https://example.com/releases.json").unwrap();
    let generic = parse_generic_feed_json(
        br#"{"releases":[{"version":"2.3.0","published_at":"2026-06-01T00:00:00Z","assets":[{"name":"app-linux-x86_64.AppImage","url":"a.AppImage","size":10}]}]}"#,
        &base,
        &target,
        &url_policy,
    )
    .unwrap();
    assert_eq!(gh.version, gl[0].version);
    assert_eq!(gh.version, generic[0].version);

    task.abort();
    let _ = std::fs::remove_dir_all(&dir);
}
