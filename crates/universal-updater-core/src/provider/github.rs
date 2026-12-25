//! GitHub Releases REST API provider (reference implementation).

use std::fmt;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use url::Url;

use crate::error::{Result, UpdaterError};
use crate::platform::PlatformTarget;
use crate::policy::RetryPolicy;
use crate::provider::http::{
    ProviderAuth, ProviderHttpClient, is_tag_prerelease, pick_best_release,
    sanitize_and_collect_assets, sort_releases_newest_first, validate_repo_segment,
};
use crate::provider::{
    DEFAULT_USER_AGENT, ProviderCapabilities, ReleaseAsset, ReleaseInfo, ReleaseQuery,
    UpdateProvider,
};
use crate::security::{UrlPolicy, reject_duplicate_json_keys, sanitize_diagnostic_text};
use crate::version::Version;

/// Default GitHub REST API base URL.
pub const DEFAULT_GITHUB_API_BASE_URL: &str = "https://api.github.com";

/// Configuration builder for [`GitHubReleasesProvider`].
#[derive(Clone)]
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
    /// Retry policy for transient network/server/rate-limit errors.
    pub retry_policy: RetryPolicy,
    /// URL validation policy (strict HTTPS by default).
    pub url_policy: UrlPolicy,
    /// Candidate filenames recognized as signed update manifests.
    pub manifest_filenames: Vec<String>,
}

impl fmt::Debug for GitHubReleasesConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitHubReleasesConfig")
            .field("owner", &self.owner)
            .field("repo", &self.repo)
            .field("api_base_url", &self.api_base_url)
            .field(
                "access_token",
                &self.access_token.as_ref().map(|_| "<redacted>"),
            )
            .field("user_agent", &self.user_agent)
            .field("timeout", &self.timeout)
            .field("url_policy", &self.url_policy)
            .field("manifest_filenames", &self.manifest_filenames)
            .finish()
    }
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
            retry_policy: RetryPolicy::default(),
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

    /// Overrides the retry policy.
    #[must_use]
    pub fn with_retry_policy(mut self, retry_policy: RetryPolicy) -> Self {
        self.retry_policy = retry_policy;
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
    manifest_filenames: Vec<String>,
    http: ProviderHttpClient,
}

impl GitHubReleasesProvider {
    /// Creates a new [`GitHubReleasesProvider`] after validating repository identifiers
    /// and the API base URL.
    pub fn new(config: GitHubReleasesConfig) -> Result<Self> {
        validate_repo_segment(&config.owner, "owner")?;
        validate_repo_segment(&config.repo, "repo")?;

        let api_base = config.url_policy.validate_url(&config.api_base_url)?;
        let auth = match config.access_token {
            Some(token) => ProviderAuth::BearerToken(token),
            None => ProviderAuth::None,
        };
        let http = ProviderHttpClient::new(
            api_base.clone(),
            auth,
            config.user_agent,
            config.timeout,
            config.retry_policy,
            config.url_policy,
        )?;

        Ok(Self {
            id: "github".to_owned(),
            owner: config.owner,
            repo: config.repo,
            api_base,
            manifest_filenames: config.manifest_filenames,
            http,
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
        self.http.url_policy().validate_url(&raw)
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
                sanitize_diagnostic_text(&raw.tag_name, 64)
            ))
        })?;

        if let Some(ref html_url) = raw.html_url {
            self.http.url_policy().validate_url(html_url)?;
        }

        let raw_assets = raw
            .assets
            .into_iter()
            .map(|a| ReleaseAsset {
                name: a.name,
                download_url: a.browser_download_url,
                size: a.size,
                content_type: a.content_type,
                unsigned_digest: a.digest,
            })
            .collect();

        let (assets, selected_asset, manifest_asset) = sanitize_and_collect_assets(
            raw_assets,
            target,
            self.http.url_policy(),
            &self.manifest_filenames,
            "github",
        );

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

    fn supports_release_listing(&self) -> bool {
        true
    }

    async fn fetch_latest_release(&self, query: &ReleaseQuery) -> Result<ReleaseInfo> {
        let allow_prerelease = query.include_prerelease && query.channel.allows_prerelease();

        if !allow_prerelease {
            let url = self.build_endpoint("/releases/latest")?;
            let bytes = self
                .http
                .get_bounded_bytes(
                    &url,
                    "application/vnd.github+json",
                    query.max_response_bytes,
                )
                .await?;
            reject_duplicate_json_keys(&bytes).map_err(|e| {
                UpdaterError::MalformedResponse(format!("invalid release JSON structure: {e}"))
            })?;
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

        let releases = self.list_releases(query).await?;
        pick_best_release(releases, true).ok_or_else(|| {
            UpdaterError::ReleaseNotFound("no valid releases found in repository".to_owned())
        })
    }

    async fn list_releases(&self, query: &ReleaseQuery) -> Result<Vec<ReleaseInfo>> {
        let allow_prerelease = query.include_prerelease && query.channel.allows_prerelease();
        let url = self.build_endpoint("/releases?per_page=30")?;
        let bytes = self
            .http
            .get_bounded_bytes(
                &url,
                "application/vnd.github+json",
                query.max_response_bytes,
            )
            .await?;
        reject_duplicate_json_keys(&bytes).map_err(|e| {
            UpdaterError::MalformedResponse(format!("invalid releases JSON structure: {e}"))
        })?;
        let list: Vec<GitHubReleaseDto> = serde_json::from_slice(&bytes)
            .map_err(|e| UpdaterError::MalformedResponse(format!("invalid releases JSON: {e}")))?;

        let mut releases = Vec::new();
        for dto in list {
            if dto.draft {
                continue;
            }
            let Ok(release) = self.convert_release(dto, &query.target) else {
                continue;
            };
            if !allow_prerelease && release.is_prerelease {
                continue;
            }
            releases.push(release);
        }
        sort_releases_newest_first(&mut releases);
        Ok(releases)
    }

    async fn fetch_manifest_bytes(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>> {
        let parsed = self.http.url_policy().validate_url(url)?;
        self.http
            .get_bounded_bytes(&parsed, "application/json", max_bytes)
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
    reject_duplicate_json_keys(raw).map_err(|e| {
        UpdaterError::MalformedResponse(format!("invalid release JSON structure: {e}"))
    })?;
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

    let manifest_names = vec![
        "update-manifest.json".to_owned(),
        "manifest.json".to_owned(),
    ];
    let raw_assets = dto
        .assets
        .into_iter()
        .map(|a| ReleaseAsset {
            name: a.name,
            download_url: a.browser_download_url,
            size: a.size,
            content_type: a.content_type,
            unsigned_digest: a.digest,
        })
        .collect();
    let (assets, selected_asset, manifest_asset) =
        sanitize_and_collect_assets(raw_assets, target, url_policy, &manifest_names, "github");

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
