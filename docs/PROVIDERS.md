# Release Providers Guide (Phase 8)

UniversalUpdater centralizes update logic, version evaluation, URL validation, download integrity, and Ed25519 signed manifest verification inside `universal-updater-core`. Release providers are thin, replaceable metadata adapters implementing the shared `UpdateProvider` trait.

## Architecture

All provider code lives under `crates/universal-updater-core/src/provider/`:

| Module | Responsibility |
| --- | --- |
| `provider/mod.rs` | Public `UpdateProvider` trait, `ProviderCapabilities`, `ReleaseInfo`, `ReleaseAsset`, `ReleaseQuery`, `DEFAULT_USER_AGENT`, and re-exports. |
| `provider/http.rs` | Shared `ProviderAuth` (redacted `Debug`, sensitive headers), `ProviderHttpClient` (strict HTTPS, manual bounded redirect loop stripping all auth headers cross-origin, bounded streaming reads, retry/backoff), HTTP status/rate-limit classification, RFC 3986 path encoding, asset sanitization, and SemVer release selection/sorting. |
| `provider/github.rs` | Reference **GitHub Releases** REST API provider (`GitHubReleasesProvider`). |
| `provider/gitlab.rs` | **GitLab Releases** REST API v4 provider (`GitLabReleasesProvider`) with pagination and self-hosted GitLab support. |
| `provider/generic_https.rs` | **Generic HTTPS** static feed and signed manifest provider (`GenericHttpsProvider`). |
| `provider/self_hosted.rs` | **Self-Hosted** server provider (`SelfHostedProvider`) enforcing same-origin path joining over `GenericHttpsProvider`. |

No provider performs cryptographic verification or duplicates download/install intelligence. Every provider returns normalized `ReleaseInfo`, and `Updater` / `UpdateOrchestrator` run the single shared manifest verification and secure download pipeline.

## Provider Capability Matrix

| Provider | Status | Default ID | Listing (`list_releases`) | Prerelease Filtering | Auth Mechanisms | Signed Manifest Sidecar | Range Resume |
| --- | --- | --- | --- | --- | --- | --- | --- |
| GitHub Releases | **Implemented** | `"github"` | Yes (`per_page=30`) | Yes | Public, `BearerToken` | Yes | Yes |
| GitLab Releases | **Implemented** | `"gitlab"` | Yes (`X-Next-Page`, bounded `max_pages`) | Yes (`upcoming_release` + SemVer) | Public, `PrivateToken`, `BearerToken`, `CustomHeader` | Yes | Yes |
| Generic HTTPS (`ReleaseFeed`) | **Implemented** | `"https"` | Yes (feed list/object) | Yes | Public, `BearerToken`, `CustomHeader` | Yes | Yes |
| Generic HTTPS (`SignedManifest`) | **Implemented** | `"https"` | No (single release) | No | Public, `BearerToken`, `CustomHeader` | Yes (self-referential re-fetch & verify) | Yes |
| Self-Hosted | **Implemented** | `"self-hosted"` | Yes (`ReleaseFeed`) / No (`SignedManifest`) | Matches underlying format | Public, `BearerToken`, `PrivateToken`, `CustomHeader` | Yes | Yes |
| S3 / R2 / GCS / OCI / Custom APIs | Designed / extensible only | Caller-defined | Via `UpdateProvider` | Via `UpdateProvider` | Via `ProviderAuth` / custom | Via `manifest_asset` | Configurable |

> **Note:** S3/OCI/proprietary APIs are intentionally **not** implemented as built-in providers. Hosts serving static JSON feeds or signed manifests over object storage/CDN HTTPS endpoints should use `GenericHttpsProvider` directly, or implement `UpdateProvider` for custom protocols.

## Configuration Reference

### `ProviderAuth`

```rust
pub enum ProviderAuth {
    None,
    BearerToken(String),
    PrivateToken(String),
    CustomHeader { name: String, value: String },
}
```

- Always inject credentials at runtime (environment variables, OS keychain, secret manager). Never hardcode tokens in source control or app binaries.
- `Debug` output always redacts secret values (`<redacted>`).
- `validate()` rejects empty strings, ASCII control characters, invalid HTTP header names/values, and transport header overrides (`host`, `content-length`, `transfer-encoding`, `connection`, `accept-encoding`, `user-agent`).
- HTTP header values are marked sensitive (`HeaderValue::set_sensitive(true)`).

### `GitHubReleasesConfig`

- Default `api_base_url`: `DEFAULT_GITHUB_API_BASE_URL` (`"https://api.github.com"`)
- Key builders: `new(owner, repo)`, `with_access_token(token)`, `with_api_base_url(url)`, `with_url_policy(policy)`, `with_timeout(duration)`, `with_retry_policy(policy)`
- Provider constructors: `GitHubReleasesProvider::public_repo(owner, repo)`, `GitHubReleasesProvider::new(config)`, `.with_id(custom_id)`
- Endpoint behavior:
  - Stable queries use `/repos/{owner}/{repo}/releases/latest`.
  - Prerelease queries and `list_releases` use `/repos/{owner}/{repo}/releases?per_page=30`, skip drafts, and sort newest-first.

### `GitLabReleasesConfig`

- Default `api_base_url`: `DEFAULT_GITLAB_API_BASE_URL` (`"https://gitlab.com/api/v4"`)
- Default `per_page`: `DEFAULT_GITLAB_PER_PAGE` (`20`, clamped `1..=100`)
- Default `max_pages`: `DEFAULT_GITLAB_MAX_PAGES` (`5`, clamped `1..=20`)
- Key builders: `new(project)`, `with_private_token(token)`, `with_bearer_token(token)`, `with_auth(auth)`, `with_api_base_url(url)`, `with_url_policy(policy)`, `with_timeout(duration)`, `with_retry_policy(policy)`, `with_per_page(n)`, `with_max_pages(n)`
- Provider constructors: `GitLabReleasesProvider::public_project(project)`, `GitLabReleasesProvider::new(config)`, `.with_id(custom_id)`
- Endpoint behavior:
  - Accepts numeric project IDs (e.g., `"123456"`) or full paths (e.g., `"group/subgroup/app"`), RFC 3986 percent-encoded. Rejects `..`, `\`, `?`, `#`, and control characters.
  - Traverses `X-Next-Page` pagination headers with `BTreeSet` cycle protection and a hard `max_pages` ceiling.
  - Normalizes `assets.links[]` using `direct_asset_url` when present, falling back to `url`. GitLab release links omit byte size, so `size` is set to `0` (authoritative size comes from the signed manifest). Repository `sources[]` archives are ignored.
  - Treats `upcoming_release: true` or SemVer prerelease tags as prereleases.

### `GenericHttpsConfig`

- Formats: `GenericMetadataFormat::ReleaseFeed` (default) and `GenericMetadataFormat::SignedManifest`
- Key builders: `release_feed(url)`, `signed_manifest(url)`, `with_id(id)`, `with_auth(auth)`, `with_bearer_token(token)`, `with_url_policy(policy)`, `with_timeout(duration)`, `with_retry_policy(policy)`, `with_resolve_relative_urls(bool)`
- Accepted `ReleaseFeed` JSON shapes:
  1. Wrapped object: `{ "releases": [ ... ] }`
  2. JSON array: `[ ... ]`
  3. Single release object: `{ "version": "1.2.3", "published_at": "...", "assets": [ ... ] }`
- Unknown fields (such as attempted policy overrides like `allow_downgrade` or `skip_verification`) are ignored by Serde and never affect `UpdatePolicy`.
- Relative asset and `manifest_url` entries are resolved against `metadata_url` (when `resolve_relative_urls` is `true`) and validated against `UrlPolicy`.
- For `SignedManifest`, `decode_payload` extracts an untrusted preview `ReleaseInfo` whose `manifest_asset` points back to `metadata_url`. `Updater` / `UpdateOrchestrator` still re-fetch the manifest and verify its Ed25519 signature via `verify_manifest_json`.

### `SelfHostedProviderConfig`

- Default `id`: `"self-hosted"`
- Default `releases_path`: `"/releases.json"`
- Key builders: `new(api_base_url)`, `with_id(id)`, `with_releases_path(path)`, `with_manifest_url(url)`, `with_auth(auth)`, `with_url_policy(policy)`, `with_timeout(duration)`, `with_retry_policy(policy)`
- Security validation: `releases_path` must start with `/`, must not start with `//`, must not contain `://`, `..`, `\`, or control characters, and after joining with `api_base_url` must remain on the exact same origin.

## Security Guarantees

1. **Strict HTTPS by default**: `UrlPolicy::strict_https()` rejects non-HTTPS URLs, embedded credentials, and invalid URLs. Certificate validation is never disabled.
2. **Guaranteed cross-origin credential stripping**: `reqwest` automatically strips `Authorization` on cross-origin redirects, but does **not** strip `PRIVATE-TOKEN` or custom headers (e.g., `X-Api-Key`). `ProviderHttpClient` sets `reqwest::redirect::Policy::none()` and runs an explicit bounded redirect loop that constructs a fresh request per hop and only attaches auth headers when `is_same_origin(&current, &auth_origin)` holds. HTTPS-to-HTTP downgrades are rejected.
3. **Bounded response reads**: Both `Content-Length` headers and streamed chunk totals are checked against `max_response_bytes` / `max_bytes`.
4. **Rate-limit & retry handling**: Classifies HTTP `429` and rate-limited `403` responses (both `x-ratelimit-*` and GitLab `ratelimit-*` headers) and honors `Retry-After` using the configured `RetryPolicy`. `401` returns a clear authentication failure without leaking tokens or URLs.
5. **Single verification pipeline**: Provider-supplied digests (`unsigned_digest`, `sha256`), tags, and filenames are informational/untrusted. Authoritative integrity, version, anti-replay, and rollback decisions come solely from verified Ed25519 manifests and `UpdatePolicy`.
6. **Non-breaking provider API**: `ProviderCapabilities` preserves its original three fields, and `UpdateProvider::supports_release_listing` / `list_releases` provide default implementations for backwards compatibility with existing custom providers.

## Integration Examples

### Registering and Switching Providers

```rust
use std::sync::Arc;
use universal_updater_core::{
    GenericHttpsConfig, GenericHttpsProvider, GitHubReleasesProvider, GitLabReleasesConfig,
    GitLabReleasesProvider, SelfHostedProvider, SelfHostedProviderConfig, UpdateOrchestrator,
};

// Reference GitHub provider
let github = Arc::new(GitHubReleasesProvider::public_repo("org", "app")?);

// GitLab project (public or self-hosted with runtime token)
let gitlab = Arc::new(GitLabReleasesProvider::new(
    GitLabReleasesConfig::new("group/subgroup/app")
        .with_api_base_url("https://gitlab.example.com/api/v4")
        .with_private_token(std::env::var("GITLAB_TOKEN")?),
)?);

// Generic HTTPS static release feed (e.g., CDN / object storage)
let https_feed = Arc::new(GenericHttpsProvider::new(
    GenericHttpsConfig::release_feed("https://cdn.example.com/updates/releases.json"),
)?);

// Self-hosted server serving a signed manifest directly
let self_hosted = Arc::new(SelfHostedProvider::new(
    SelfHostedProviderConfig::new("https://updates.example.com")
        .with_manifest_url("https://updates.example.com/stable/update-manifest.json"),
)?);

let orchestrator = UpdateOrchestrator::builder(app_id, current_version, target, download_dir)
    .with_provider(github)
    .with_provider(gitlab)
    .with_provider(https_feed)
    .with_provider(self_hosted)
    .with_trusted_keys(key_store)
    .build()?;

let registered = orchestrator.list_providers().await;
let releases = orchestrator.list_releases(Some("gitlab")).await?;
let latest = orchestrator.fetch_release_metadata(Some("self-hosted")).await?;
orchestrator.select_default_provider("https").await?;
```

The same additive async helper methods are available on `Updater`:

- `async fn list_providers(&self) -> Vec<String>`
- `async fn select_default_provider(&self, provider_id: &str) -> Result<()>`
- `async fn list_releases(&self, provider_id: Option<&str>) -> Result<Vec<ReleaseInfo>>`
- `async fn fetch_release_metadata(&self, provider_id: Option<&str>) -> Result<ReleaseInfo>`

## Testing

Phase 8 integration and security tests live in `crates/universal-updater-core/tests/providers_phase8.rs` (using `test-insecure-http` and `signing` dev-dependency features against local loopback mock HTTP servers):

- Credential redaction (`Debug`), forbidden/control-char auth validation, invalid project IDs/paths, and HTTPS enforcement.
- GitLab authenticated pagination (`X-Next-Page`), prerelease filtering, and cross-origin redirect stripping of `PRIVATE-TOKEN`.
- HTTP `429` retry honoring `Retry-After`, HTTP `401` auth rejection, malformed JSON rejection, relative URL resolution, and immunity to untrusted policy-override fields.
- Self-hosted signed manifest E2E verification: valid manifest acceptance, rogue signature `ErrorKind::Security` rejection, hash mismatch `ErrorKind::Integrity` rejection, and cross-provider normalized version consistency across GitHub, GitLab, and Generic HTTPS.

Run in CI or a Rust-equipped environment:

```bash
cargo test --workspace --all-targets
cargo test -p universal-updater-core --test providers_phase8
```
