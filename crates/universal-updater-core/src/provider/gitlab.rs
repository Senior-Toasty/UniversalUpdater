//! GitLab Releases REST API (v4) provider supporting public and authenticated
//! projects, pagination (`X-Next-Page`), rate-limit handling, and self-hosted
//! GitLab instances.

use std::collections::BTreeSet;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use url::Url;

use crate::error::{Result, UpdaterError};
use crate::platform::PlatformTarget;
use crate::policy::RetryPolicy;
use crate::provider::http::{
    ProviderAuth, ProviderHttpClient, encode_path_segment, is_tag_prerelease, pick_best_release,
    sanitize_and_collect_assets, sort_releases_newest_first,
};
use crate::provider::{
    DEFAULT_USER_AGENT, ProviderCapabilities, ReleaseAsset, ReleaseInfo, ReleaseQuery,
    UpdateProvider,
};
use crate::security::{
    UrlPolicy, is_bidi_control, reject_duplicate_json_keys, sanitize_diagnostic_text,
};
use crate::version::Version;

/// Default GitLab.com REST API v4 base URL.
pub const DEFAULT_GITLAB_API_BASE_URL: &str = "https://gitlab.com/api/v4";

/// Default maximum pages traversed during GitLab release pagination.
pub const DEFAULT_GITLAB_MAX_PAGES: usize = 5;

/// Default page size requested from GitLab Releases API (`1..=100`).
pub const DEFAULT_GITLAB_PER_PAGE: u32 = 20;

/// Configuration builder for [`GitLabReleasesProvider`].
#[derive(Debug, Clone)]
pub struct GitLabReleasesConfig {
    /// Numeric project ID (e.g., `"123456"`) or full path (e.g., `"group/subgroup/app"`).
    pub project: String,
    /// GitLab API v4 base URL (defaults to `https://gitlab.com/api/v4`).
    pub api_base_url: String,
    /// Optional runtime authentication (never sent cross-origin; redacted in `Debug`).
    pub auth: ProviderAuth,
    /// User-Agent header sent with API requests.
    pub user_agent: String,
    /// Per-request HTTP timeout.
    pub timeout: Duration,
    /// Retry policy for transient network, server, and rate-limit errors.
    pub retry_policy: RetryPolicy,
    /// URL validation policy (strict HTTPS by default).
    pub url_policy: UrlPolicy,
    /// Candidate filenames recognized as signed update manifests.
    pub manifest_filenames: Vec<String>,
    /// Number of releases requested per API page (`1..=100`).
    pub per_page: u32,
    /// Maximum pagination pages traversed to bound network usage (`1..=20`).
    pub max_pages: usize,
}

impl GitLabReleasesConfig {
    /// Creates a default public GitLab project configuration.
    pub fn new(project: impl Into<String>) -> Self {
        Self {
            project: project.into(),
            api_base_url: DEFAULT_GITLAB_API_BASE_URL.to_owned(),
            auth: ProviderAuth::None,
            user_agent: DEFAULT_USER_AGENT.to_owned(),
            timeout: Duration::from_secs(30),
            retry_policy: RetryPolicy::default(),
            url_policy: UrlPolicy::strict_https(),
            manifest_filenames: vec![
                "update-manifest.json".to_owned(),
                "manifest.json".to_owned(),
            ],
            per_page: DEFAULT_GITLAB_PER_PAGE,
            max_pages: DEFAULT_GITLAB_MAX_PAGES,
        }
    }

    /// Configures a GitLab personal/project/group access token (`PRIVATE-TOKEN` header).
    #[must_use]
    pub fn with_private_token(mut self, token: impl Into<String>) -> Self {
        let token = token.into();
        if !token.trim().is_empty() {
            self.auth = ProviderAuth::PrivateToken(token);
        }
        self
    }

    /// Configures an OAuth / job / bearer token (`Authorization: Bearer`).
    #[must_use]
    pub fn with_bearer_token(mut self, token: impl Into<String>) -> Self {
        let token = token.into();
        if !token.trim().is_empty() {
            self.auth = ProviderAuth::BearerToken(token);
        }
        self
    }

    /// Sets an explicit [`ProviderAuth`] value.
    #[must_use]
    pub fn with_auth(mut self, auth: ProviderAuth) -> Self {
        self.auth = auth;
        self
    }

    /// Overrides the GitLab API base URL (for self-hosted GitLab instances or local tests).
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

    /// Sets releases fetched per page (clamped to `1..=100`).
    #[must_use]
    pub fn with_per_page(mut self, per_page: u32) -> Self {
        self.per_page = per_page.clamp(1, 100);
        self
    }

    /// Sets maximum pagination pages traversed (clamped to `1..=20`).
    #[must_use]
    pub fn with_max_pages(mut self, max_pages: usize) -> Self {
        self.max_pages = max_pages.clamp(1, 20);
        self
    }
}

/// Update provider backed by the GitLab Releases REST API v4.
#[derive(Debug, Clone)]
pub struct GitLabReleasesProvider {
    id: String,
    encoded_project: String,
    api_base: Url,
    manifest_filenames: Vec<String>,
    per_page: u32,
    max_pages: usize,
    http: ProviderHttpClient,
}

impl GitLabReleasesProvider {
    /// Creates a new [`GitLabReleasesProvider`] after validating project and URL settings.
    pub fn new(config: GitLabReleasesConfig) -> Result<Self> {
        let project = config.project.trim();
        if project.is_empty()
            || project.len() > 256
            || project.starts_with('/')
            || project.ends_with('/')
            || project.contains("//")
            || project.contains("..")
            || project.contains('\\')
            || project.contains('?')
            || project.contains('#')
            || project
                .chars()
                .any(|c| c.is_control() || is_bidi_control(c))
        {
            return Err(UpdaterError::InvalidConfig(
                "invalid GitLab project ID or path".to_owned(),
            ));
        }

        let api_base = config.url_policy.validate_url(&config.api_base_url)?;
        let http = ProviderHttpClient::new(
            api_base.clone(),
            config.auth,
            config.user_agent,
            config.timeout,
            config.retry_policy,
            config.url_policy,
        )?;

        Ok(Self {
            id: "gitlab".to_owned(),
            encoded_project: encode_path_segment(project),
            api_base,
            manifest_filenames: config.manifest_filenames,
            per_page: config.per_page.clamp(1, 100),
            max_pages: config.max_pages.clamp(1, 20),
            http,
        })
    }

    /// Convenience constructor for a public GitLab.com project.
    pub fn public_project(project: impl Into<String>) -> Result<Self> {
        Self::new(GitLabReleasesConfig::new(project))
    }

    /// Overrides the provider identifier (useful when registering multiple projects).
    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    fn releases_page_url(&self, page: u32) -> Result<Url> {
        let base = self.api_base.as_str().trim_end_matches('/');
        let raw = format!(
            "{base}/projects/{}/releases?per_page={}&page={page}",
            self.encoded_project, self.per_page
        );
        self.http.url_policy().validate_url(&raw)
    }
}

#[async_trait]
impl UpdateProvider for GitLabReleasesProvider {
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
        let releases = self.list_releases(query).await?;
        pick_best_release(releases, allow_prerelease).ok_or_else(|| {
            UpdaterError::ReleaseNotFound("no eligible GitLab releases found".to_owned())
        })
    }

    async fn list_releases(&self, query: &ReleaseQuery) -> Result<Vec<ReleaseInfo>> {
        let allow_prerelease = query.include_prerelease && query.channel.allows_prerelease();
        let mut all_releases = Vec::new();
        let mut seen_pages = BTreeSet::new();
        let mut page = 1u32;

        for _ in 0..self.max_pages {
            if !seen_pages.insert(page) {
                break;
            }
            let url = self.releases_page_url(page)?;
            let resp = self
                .http
                .get_bounded_with_headers(&url, "application/json", query.max_response_bytes)
                .await?;
            let parsed = parse_gitlab_releases_json_with_id(
                &resp.bytes,
                &self.id,
                &query.target,
                self.http.url_policy(),
                &self.manifest_filenames,
            )?;

            for release in parsed {
                if !allow_prerelease && release.is_prerelease {
                    continue;
                }
                all_releases.push(release);
            }

            let next_page = resp
                .headers
                .get("x-next-page")
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != "0")
                .and_then(|s| s.parse::<u32>().ok());
            match next_page {
                Some(next) if !seen_pages.contains(&next) => page = next,
                _ => break,
            }
        }

        sort_releases_newest_first(&mut all_releases);
        Ok(all_releases)
    }

    async fn fetch_manifest_bytes(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>> {
        let parsed = self.http.url_policy().validate_url(url)?;
        self.http
            .get_bounded_bytes(&parsed, "application/json", max_bytes)
            .await
    }
}

/// Parses a GitLab Releases API array payload from JSON bytes (for deterministic
/// fixture testing without network access).
pub fn parse_gitlab_releases_json(
    raw: &[u8],
    target: &PlatformTarget,
    url_policy: &UrlPolicy,
) -> Result<Vec<ReleaseInfo>> {
    let manifest_names = vec![
        "update-manifest.json".to_owned(),
        "manifest.json".to_owned(),
    ];
    parse_gitlab_releases_json_with_id(raw, "gitlab", target, url_policy, &manifest_names)
}

fn parse_gitlab_releases_json_with_id(
    raw: &[u8],
    provider_id: &str,
    target: &PlatformTarget,
    url_policy: &UrlPolicy,
    manifest_filenames: &[String],
) -> Result<Vec<ReleaseInfo>> {
    reject_duplicate_json_keys(raw).map_err(|e| {
        UpdaterError::MalformedResponse(format!("invalid GitLab releases JSON structure: {e}"))
    })?;
    let dtos: Vec<GitLabReleaseDto> = serde_json::from_slice(raw).map_err(|e| {
        UpdaterError::MalformedResponse(format!("invalid GitLab releases JSON: {e}"))
    })?;

    let mut out = Vec::with_capacity(dtos.len());
    for dto in dtos {
        let Ok(version) = Version::parse_tag(&dto.tag_name) else {
            tracing::warn!(
                tag = %sanitize_diagnostic_text(&dto.tag_name, 64),
                "skipping GitLab release with invalid version tag"
            );
            continue;
        };
        let Some(published_at) = dto.released_at.or(dto.created_at) else {
            tracing::warn!(
                tag = %sanitize_diagnostic_text(&dto.tag_name, 64),
                "skipping GitLab release missing timestamp"
            );
            continue;
        };

        let html_url = dto
            .links
            .and_then(|l| l.self_url)
            .filter(|u| url_policy.validate_url(u).is_ok());

        let raw_assets = dto
            .assets
            .map(|a| a.links)
            .unwrap_or_default()
            .into_iter()
            .map(|link| {
                let download_url = link.direct_asset_url.unwrap_or(link.url);
                ReleaseAsset {
                    name: link.name,
                    download_url,
                    // GitLab release link records omit byte size; authoritative size
                    // comes from the signed manifest verified by universal-updater-core.
                    size: 0,
                    content_type: link.link_type,
                    unsigned_digest: None,
                }
            })
            .collect();

        let (assets, selected_asset, manifest_asset) = sanitize_and_collect_assets(
            raw_assets,
            target,
            url_policy,
            manifest_filenames,
            "gitlab",
        );

        let is_prerelease = dto.upcoming_release || is_tag_prerelease(&dto.tag_name);

        out.push(ReleaseInfo {
            provider_id: provider_id.to_owned(),
            tag: dto.tag_name,
            version,
            name: dto.name,
            release_notes: dto.description,
            is_prerelease,
            published_at,
            html_url,
            assets,
            selected_asset,
            manifest_asset,
        });
    }

    Ok(out)
}

#[derive(Debug, Deserialize)]
struct GitLabReleaseDto {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    released_at: Option<DateTime<Utc>>,
    #[serde(default)]
    created_at: Option<DateTime<Utc>>,
    #[serde(default)]
    upcoming_release: bool,
    #[serde(default, rename = "_links")]
    links: Option<GitLabLinksDto>,
    #[serde(default)]
    assets: Option<GitLabAssetsDto>,
}

#[derive(Debug, Deserialize)]
struct GitLabLinksDto {
    #[serde(default, rename = "self")]
    self_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GitLabAssetsDto {
    #[serde(default)]
    links: Vec<GitLabAssetLinkDto>,
}

#[derive(Debug, Deserialize)]
struct GitLabAssetLinkDto {
    name: String,
    url: String,
    #[serde(default)]
    direct_asset_url: Option<String>,
    #[serde(default)]
    link_type: Option<String>,
}
