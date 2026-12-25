//! Update provider abstraction and implementations (GitHub Releases, GitLab
//! Releases, Generic HTTPS feeds/manifests, and Self-Hosted release servers).

mod generic_https;
mod github;
mod gitlab;
mod http;
mod self_hosted;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::platform::PlatformTarget;
use crate::policy::{DEFAULT_MAX_METADATA_SIZE, ReleaseChannel};
use crate::version::Version;

pub use generic_https::{
    GenericHttpsConfig, GenericHttpsProvider, GenericMetadataFormat, parse_generic_feed_json,
};
pub use github::{
    DEFAULT_GITHUB_API_BASE_URL, GitHubReleasesConfig, GitHubReleasesProvider,
    parse_github_release_json,
};
pub use gitlab::{
    DEFAULT_GITLAB_API_BASE_URL, DEFAULT_GITLAB_MAX_PAGES, DEFAULT_GITLAB_PER_PAGE,
    GitLabReleasesConfig, GitLabReleasesProvider, parse_gitlab_releases_json,
};
pub use http::ProviderAuth;
pub(crate) use http::{classify_http_status, map_reqwest_error};
pub use self_hosted::{SelfHostedProvider, SelfHostedProviderConfig};

/// Default User-Agent sent to release provider APIs.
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
    /// Provider identifier that supplied this release (e.g., `"github"`, `"gitlab"`, `"https"`).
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

/// Query parameters passed to [`UpdateProvider::fetch_latest_release`] and
/// [`UpdateProvider::list_releases`].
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

/// Trait implemented by release metadata providers (GitHub Releases, GitLab Releases,
/// Generic HTTPS feeds, Self-Hosted servers, and custom adapters).
#[async_trait]
pub trait UpdateProvider: Send + Sync {
    /// Unique stable identifier for this provider (e.g., `"github"`, `"gitlab"`, `"https"`).
    fn id(&self) -> &str;

    /// Capabilities supported by this provider.
    fn capabilities(&self) -> ProviderCapabilities;

    /// Returns `true` when this provider supports enumerating multiple releases
    /// via [`UpdateProvider::list_releases`].
    fn supports_release_listing(&self) -> bool {
        false
    }

    /// Fetches the newest eligible release for the given [`ReleaseQuery`].
    async fn fetch_latest_release(&self, query: &ReleaseQuery) -> Result<ReleaseInfo>;

    /// Lists available eligible releases newest-first for the given [`ReleaseQuery`].
    ///
    /// Providers that do not natively enumerate multiple releases default to
    /// returning a single-element list containing [`UpdateProvider::fetch_latest_release`].
    async fn list_releases(&self, query: &ReleaseQuery) -> Result<Vec<ReleaseInfo>> {
        Ok(vec![self.fetch_latest_release(query).await?])
    }

    /// Fetches raw bytes of a signed manifest JSON document from a validated URL.
    ///
    /// Authentication tokens, if configured, are only sent to the provider's own origin.
    async fn fetch_manifest_bytes(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>>;
}
