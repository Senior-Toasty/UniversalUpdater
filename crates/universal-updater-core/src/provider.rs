//! Update provider abstraction and GitHub Releases implementation.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use reqwest::header::{ACCEPT, HeaderMap, HeaderValue, RETRY_AFTER, USER_AGENT};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::{Result, UpdaterError};
use crate::platform::{PlatformTarget, select_asset_for_target};
use crate::policy::{DEFAULT_MAX_METADATA_SIZE, ReleaseChannel};
use crate::security::{UrlPolicy, is_same_origin, sanitize_asset_filename};
use crate::version::Version;

/// Default GitHub REST API base URL.
pub const DEFAULT_GITHUB_API_BASE_URL: &str = "https://api.github.com";

/// Default User-Agent sent to the GitHub API (required by GitHub).
pub const DEFAULT_USER_AGENT: &str = "UniversalUpdater/0.1";

/// Capabilities advertised by an [`UpdateProvider`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProviderCapabilities {
    /// Supports querying prerelease builds separately from latest stable.
    pub supports_prereleases: bool,
    /// Supports HTTP byte-range resume downloads.
    pub supports_range_resume: bool,
    /// Supports fetching signed manifest JSON sidecar assets.
    pub supports_signed_manifests: bool,
}

/// Metadata describing a downloadable release asset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseAsset {
    /// Original filename reported by the provider.
    pub name: String,
    /// Validated download URL.
    pub download_url: String,
    /// Declared byte size.
    pub size: u64,
    /// Optional MIME content type.
    pub content_type: Option<String>,
    /// Optional unsigned digest advertised by the provider (informational ONLY;
    /// never trusted in place of a signed manifest hash).
    pub unsigned_digest: Option<String>,
}

/// Normalized release metadata returned by any [`UpdateProvider`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseInfo {
    /// Provider identifier that supplied this release (e.g., `"github"`).
    pub provider_id: String,
    /// Raw release tag (e.g., `"v1.2.3"`).
    pub tag: String,
    /// Parsed strict semantic version.
    pub version: Version,
    /// Release display name / title if supplied.
    pub name: Option<String>,
    /// Release notes / changelog body.
    pub release_notes: Option<String>,
    /// Whether the release is marked as a prerelease.
    pub is_prerelease: bool,
    /// Publication timestamp.
    pub published_at: DateTime<Utc>,
    /// Optional human-readable release webpage URL.
    pub html_url: Option<String>,
    /// All valid assets attached to this release.
    pub assets: Vec<ReleaseAsset>,
    /// Best-effort asset selected for the queried [`PlatformTarget`].
    pub selected_asset: Option<ReleaseAsset>,
    /// Optional signed manifest asset discovered in the release.
    pub manifest_asset: Option<ReleaseAsset>,
}

/// Query parameters passed to [`UpdateProvider::fetch_latest_release`].
#[derive(Debug, Clone)]
pub struct ReleaseQuery {
    /// Desired release channel.
    pub channel: ReleaseChannel,
    /// Explicitly allow prerelease builds (must also be allowed by channel).
    pub include_prerelease: bool,
    /// Target device platform and CPU architecture.
    pub target: PlatformTarget,
    /// Upper bound on JSON metadata response size in bytes.
    pub max_response_bytes: u64,
}

impl ReleaseQuery {
    /// Creates a query using the specified channel and target.
    #[must_use]
    pub fn new(channel: ReleaseChannel, target: PlatformTarget) -> Self {
        Self {
            channel,
            include_prerelease: channel.allows_prerelease(),
            target,
            max_response_bytes: DEFAULT_MAX_METADATA_SIZE,
        }
    }
}

/// Trait implemented by release metadata providers (GitHub Releases, custom servers, etc.).
#[async_trait]
pub trait UpdateProvider: Send + Sync {
    /// Unique stable identifier for this provider (e.g., `"github"`).
    fn id(&self) -> &str;

    /// Capabilities supported by this provider.
    fn capabilities(&self) -> ProviderCapabilities;

    /// Fetches the newest eligible release for the given [`ReleaseQuery`].
    async fn fetch_latest_release(&self, query: &ReleaseQuery) -> Result<ReleaseInfo>;

    /// Fetches raw bytes of a signed manifest JSON document from a validated URL.
    ///
    /// Authentication tokens, if configured, are only sent to the provider's own origin.
    async fn fetch_manifest_bytes(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>>;
}

/// Configuration builder for [`GitHubReleasesProvider`].
#[derive(Debug, Clone)]
pub struct GitHubReleasesConfig {
    /// Repository owner or organization.
    pub owner: String,
    /// Repository name.
    pub repo: String,
    /// GitHub API base URL (defaults to `https://api.github.com`).
    pub api_base_url: String,
    /// Optional personal access token (not required for public repositories).
    /// Only sent to `api_base_url`'s exact origin — never to download CDNs.
    pub access_token: Option<String>,
    /// User-Agent header sent with API requests.
    pub user_agent: String,
    /// Per-request timeout.
    pub timeout: Duration,
    /// URL validation policy (strict HTTPS by default).
    pub url_policy: UrlPolicy,
    /// Candidate filenames recognized as signed update manifests.
    pub manifest_filenames: Vec<String>,
}

impl GitHubReleasesConfig {
    /// Creates a default public repository configuration.
    pub fn new(owner: impl Into<String>, repo: impl Into<String>) -> Self {
        Self {
            owner: owner.into(),
            repo: repo.into(),
            api_base_url: DEFAULT_GITHUB_API_BASE_URL.to_owned(),
            access_token: None,
            user_agent: DEFAULT_USER_AGENT.to_owned(),
            timeout: Duration::from_secs(30),
            url_policy: UrlPolicy::strict_https(),
            manifest_filenames: vec![
                "update-manifest.json".to_owned(),
                "manifest.json".to_owned(),
            ],
        }
    }

    /// Sets an optional bearer token (only sent to the API origin).
    #[must_use]
    pub fn with_access_token(mut self, token: impl Into<String>) -> Self {
        let token = token.into();
        if !token.trim().is_empty() {
            self.access_token = Some(token);
        }
        self
    }

    /// Overrides the API base URL (for GitHub Enterprise or local tests).
    #[must_use]
    pub fn with_api_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.api_base_url = base_url.into();
        self
    }

    /// Overrides the URL validation policy.
    #[must_use]
    pub fn with_url_policy(mut self, url_policy: UrlPolicy) -> Self {
        self.url_policy = url_policy;
        self
    }

    /// Overrides the HTTP request timeout.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

/// Update provider backed by the GitHub Releases REST API.
#[derive(Debug, Clone)]
pub struct GitHubReleasesProvider {
    id: String,
    owner: String,
    repo: String,
    api_base: Url,
    access_token: Option<String>,
    user_agent: String,
    url_policy: UrlPolicy,
    manifest_filenames: Vec<String>,
    client: reqwest::Client,
}

impl GitHubReleasesProvider {
    /// Creates a new [`GitHubReleasesProvider`] after validating repository identifiers
    /// and the API base URL.
    pub fn new(config: GitHubReleasesConfig) -> Result<Self> {
        validate_repo_segment(&config.owner, "owner")?;
        validate_repo_segment(&config.repo, "repo")?;

        let api_base = config.url_policy.validate_url(&config.api_base_url)?;
        if config.user_agent.trim().is_empty() {
            return Err(UpdaterError::InvalidConfig(
                "user_agent must not be empty".to_owned(),
            ));
        }

        let client = reqwest::Client::builder()
            .timeout(config.timeout)
            .redirect(config.url_policy.build_redirect_policy())
            .build()
            .map_err(|e| {
                UpdaterError::InvalidConfig(format!("failed to build HTTP client: {e}"))
            })?;

        Ok(Self {
            id: "github".to_owned(),
            owner: config.owner,
            repo: config.repo,
            api_base,
            access_token: config.access_token,
            user_agent: config.user_agent,
            url_policy: config.url_policy,
            manifest_filenames: config.manifest_filenames,
            client,
        })
    }

    /// Convenience constructor for a public GitHub repository with no token.
    pub fn public_repo(owner: impl Into<String>, repo: impl Into<String>) -> Result<Self> {
        Self::new(GitHubReleasesConfig::new(owner, repo))
    }

    /// Overrides the provider identifier (useful when registering multiple repos).
    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    fn build_endpoint(&self, path: &str) -> Result<Url> {
        let base = self.api_base.as_str().trim_end_matches('/');
        let raw = format!("{base}/repos/{}/{}{path}", self.owner, self.repo);
        self.url_policy.validate_url(&raw)
    }

    fn build_request(&self, url: &Url, accept: &str) -> reqwest::RequestBuilder {
        let mut req = self
            .client
            .get(url.clone())
            .header(USER_AGENT, &self.user_agent)
            .header(ACCEPT, accept);

        // Send credentials ONLY to the exact configured API origin.
        if is_same_origin(url, &self.api_base)
            && let Some(ref token) = self.access_token
        {
            req = req.bearer_auth(token);
        }
        req
    }

    async fn get_bounded_bytes(&self, url: &Url, accept: &str, max_bytes: u64) -> Result<Vec<u8>> {
        let response = self
            .build_request(url, accept)
            .send()
            .await
            .map_err(map_reqwest_error)?;

        let final_url = response.url().clone();
        self.url_policy.validate_parsed(&final_url)?;

        let status = response.status();
        if !status.is_success() {
            return Err(classify_http_status(status.as_u16(), response.headers()));
        }

        if let Some(len) = response.content_length()
            && len > max_bytes
        {
            return Err(UpdaterError::SizeLimitExceeded {
                actual: len,
                limit: max_bytes,
            });
        }

        let mut body = Vec::new();
        let mut resp = response;
        while let Some(chunk) = resp.chunk().await.map_err(map_reqwest_error)? {
            let next_len = body.len().saturating_add(chunk.len()) as u64;
            if next_len > max_bytes {
                return Err(UpdaterError::SizeLimitExceeded {
                    actual: next_len,
                    limit: max_bytes,
                });
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }

    fn convert_release(
        &self,
        raw: GitHubReleaseDto,
        target: &PlatformTarget,
    ) -> Result<ReleaseInfo> {
        let version = Version::parse_tag(&raw.tag_name)?;
        let published_at = raw.published_at.ok_or_else(|| {
            UpdaterError::MalformedResponse(format!(
                "release '{}' is missing published_at timestamp",
                raw.tag_name
            ))
        })?;

        if let Some(ref html_url) = raw.html_url {
            self.url_policy.validate_url(html_url)?;
        }

        let mut assets = Vec::with_capacity(raw.assets.len());
        let mut manifest_asset = None;

        for a in raw.assets {
            // Reject unsafe filenames or non-HTTPS download URLs rather than surfacing them.
            if sanitize_asset_filename(&a.name).is_err() {
                tracing::warn!(asset = %a.name, "skipping GitHub asset with unsafe filename");
                continue;
            }
            if self
                .url_policy
                .validate_url(&a.browser_download_url)
                .is_err()
            {
                tracing::warn!(asset = %a.name, "skipping GitHub asset with invalid download URL");
                continue;
            }

            let asset = ReleaseAsset {
                name: a.name,
                download_url: a.browser_download_url,
                size: a.size,
                content_type: a.content_type,
                unsigned_digest: a.digest,
            };

            if manifest_asset.is_none()
                && self
                    .manifest_filenames
                    .iter()
                    .any(|m| m.eq_ignore_ascii_case(&asset.name))
            {
                manifest_asset = Some(asset.clone());
            }

            assets.push(asset);
        }

        let selected_asset = select_asset_for_target(&assets, target).cloned();
        let is_prerelease = raw.prerelease || is_tag_prerelease(&raw.tag_name);

        Ok(ReleaseInfo {
            provider_id: self.id.clone(),
            tag: raw.tag_name,
            version,
            name: raw.name,
            release_notes: raw.body,
            is_prerelease,
            published_at,
            html_url: raw.html_url,
            assets,
            selected_asset,
            manifest_asset,
        })
    }
}

#[async_trait]
impl UpdateProvider for GitHubReleasesProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_prereleases: true,
            supports_range_resume: true,
            supports_signed_manifests: true,
        }
    }

    async fn fetch_latest_release(&self, query: &ReleaseQuery) -> Result<ReleaseInfo> {
        let allow_prerelease = query.include_prerelease && query.channel.allows_prerelease();

        if !allow_prerelease {
            let url = self.build_endpoint("/releases/latest")?;
            let bytes = self
                .get_bounded_bytes(
                    &url,
                    "application/vnd.github+json",
                    query.max_response_bytes,
                )
                .await?;
            let dto: GitHubReleaseDto = serde_json::from_slice(&bytes).map_err(|e| {
                UpdaterError::MalformedResponse(format!("invalid release JSON: {e}"))
            })?;

            if dto.draft || dto.prerelease {
                return Err(UpdaterError::ReleaseNotFound(
                    "latest release is draft or prerelease".to_owned(),
                ));
            }
            return self.convert_release(dto, &query.target);
        }

        let url = self.build_endpoint("/releases?per_page=30")?;
        let bytes = self
            .get_bounded_bytes(
                &url,
                "application/vnd.github+json",
                query.max_response_bytes,
            )
            .await?;
        let list: Vec<GitHubReleaseDto> = serde_json::from_slice(&bytes)
            .map_err(|e| UpdaterError::MalformedResponse(format!("invalid releases JSON: {e}")))?;

        let mut best: Option<ReleaseInfo> = None;
        for dto in list {
            if dto.draft {
                continue;
            }
            let Ok(release) = self.convert_release(dto, &query.target) else {
                continue;
            };
            match best {
                None => best = Some(release),
                Some(ref current) => {
                    // Prefer strictly higher semver; on equal version prefer stable over prerelease.
                    if release.version > current.version
                        || (release.version == current.version
                            && current.is_prerelease
                            && !release.is_prerelease)
                    {
                        best = Some(release);
                    }
                }
            }
        }

        best.ok_or_else(|| {
            UpdaterError::ReleaseNotFound("no valid releases found in repository".to_owned())
        })
    }

    async fn fetch_manifest_bytes(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>> {
        let parsed = self.url_policy.validate_url(url)?;
        self.get_bounded_bytes(&parsed, "application/json", max_bytes)
            .await
    }
}

/// Parses a GitHub API release payload from JSON bytes (exposed for deterministic
/// fixture parsing and testing without network access).
pub fn parse_github_release_json(
    raw: &[u8],
    target: &PlatformTarget,
    url_policy: &UrlPolicy,
) -> Result<ReleaseInfo> {
    let dto: GitHubReleaseDto = serde_json::from_slice(raw)
        .map_err(|e| UpdaterError::MalformedResponse(format!("invalid release JSON: {e}")))?;
    if dto.draft {
        return Err(UpdaterError::ReleaseNotFound(
            "release is a draft".to_owned(),
        ));
    }
    let version = Version::parse_tag(&dto.tag_name)?;
    let published_at = dto.published_at.ok_or_else(|| {
        UpdaterError::MalformedResponse("release missing published_at".to_owned())
    })?;
    if let Some(ref html_url) = dto.html_url {
        url_policy.validate_url(html_url)?;
    }
    let mut assets = Vec::with_capacity(dto.assets.len());
    let mut manifest_asset = None;
    for a in dto.assets {
        if sanitize_asset_filename(&a.name).is_err() {
            continue;
        }
        if url_policy.validate_url(&a.browser_download_url).is_err() {
            continue;
        }
        let asset = ReleaseAsset {
            name: a.name,
            download_url: a.browser_download_url,
            size: a.size,
            content_type: a.content_type,
            unsigned_digest: a.digest,
        };
        if manifest_asset.is_none()
            && (asset.name.eq_ignore_ascii_case("update-manifest.json")
                || asset.name.eq_ignore_ascii_case("manifest.json"))
        {
            manifest_asset = Some(asset.clone());
        }
        assets.push(asset);
    }
    let selected_asset = select_asset_for_target(&assets, target).cloned();
    Ok(ReleaseInfo {
        provider_id: "github".to_owned(),
        tag: dto.tag_name.clone(),
        version,
        name: dto.name,
        release_notes: dto.body,
        is_prerelease: dto.prerelease || is_tag_prerelease(&dto.tag_name),
        published_at,
        html_url: dto.html_url,
        assets,
        selected_asset,
        manifest_asset,
    })
}

fn is_tag_prerelease(tag: &str) -> bool {
    Version::parse_tag(tag).is_ok_and(|v| v.is_prerelease())
}

#[derive(Debug, Deserialize)]
struct GitHubReleaseDto {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    published_at: Option<DateTime<Utc>>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubAssetDto>,
}

#[derive(Debug, Deserialize)]
struct GitHubAssetDto {
    name: String,
    browser_download_url: String,
    size: u64,
    #[serde(default)]
    content_type: Option<String>,
    #[serde(default)]
    digest: Option<String>,
}

fn validate_repo_segment(segment: &str, field: &str) -> Result<()> {
    if segment.is_empty()
        || segment.len() > 100
        || !segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        || segment == "."
        || segment == ".."
    {
        return Err(UpdaterError::InvalidConfig(format!(
            "invalid GitHub repository {field}"
        )));
    }
    Ok(())
}

/// Classifies an HTTP status code and rate-limit headers into a typed [`UpdaterError`].
pub(crate) fn classify_http_status(status: u16, headers: &HeaderMap) -> UpdaterError {
    if status == 429 || (status == 403 && is_rate_limit_headers(headers)) {
        return UpdaterError::RateLimited {
            retry_after: parse_retry_after(headers),
        };
    }
    match status {
        404 => UpdaterError::ReleaseNotFound("HTTP 404 Not Found".to_owned()),
        408 => UpdaterError::Timeout("HTTP 408 Request Timeout".to_owned()),
        500..=599 => UpdaterError::ServerError {
            status,
            message: format!("upstream server returned HTTP {status}"),
        },
        400..=499 => UpdaterError::ClientError {
            status,
            message: format!("upstream rejected request with HTTP {status}"),
        },
        _ => UpdaterError::ServerError {
            status,
            message: format!("unexpected HTTP status {status}"),
        },
    }
}

fn is_rate_limit_headers(headers: &HeaderMap) -> bool {
    let remaining_zero = headers
        .get("x-ratelimit-remaining")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim() == "0");
    remaining_zero || headers.contains_key(RETRY_AFTER)
}

pub(crate) fn parse_retry_after(headers: &HeaderMap) -> Option<Duration> {
    if let Some(val) = headers.get(RETRY_AFTER).and_then(parse_retry_after_value) {
        return Some(val);
    }
    if let Some(reset_str) = headers
        .get("x-ratelimit-reset")
        .and_then(|v| v.to_str().ok())
        && let Ok(reset_epoch) = reset_str.trim().parse::<u64>()
        && let Ok(now_epoch) = SystemTime::now().duration_since(UNIX_EPOCH)
    {
        return Some(Duration::from_secs(
            reset_epoch.saturating_sub(now_epoch.as_secs()),
        ));
    }
    None
}

fn parse_retry_after_value(value: &HeaderValue) -> Option<Duration> {
    let s = value.to_str().ok()?.trim();
    let secs = s.parse::<u64>().ok()?;
    Some(Duration::from_secs(secs))
}

pub(crate) fn map_reqwest_error(err: reqwest::Error) -> UpdaterError {
    if err.is_timeout() {
        return UpdaterError::Timeout("HTTP request timed out".to_owned());
    }
    if err.is_redirect() {
        return UpdaterError::InvalidRedirect("redirect policy rejected response".to_owned());
    }
    // Never include err.url() raw string in case of sensitive query parameters.
    if err.is_connect() {
        return UpdaterError::Network("failed to connect to remote host".to_owned());
    }
    if err.is_body() || err.is_decode() {
        return UpdaterError::Network("failed while reading response body".to_owned());
    }
    UpdaterError::Network("HTTP transport failure".to_owned())
}
