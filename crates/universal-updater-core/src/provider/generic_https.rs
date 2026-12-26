//! Generic HTTPS release provider supporting static signed manifests and
//! normalized release metadata feeds.

use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use url::Url;

use crate::error::{Result, UpdaterError};
use crate::manifest::SignedManifest;
use crate::platform::PlatformTarget;
use crate::policy::{ReleaseChannel, RetryPolicy};
use crate::provider::http::{
    ProviderAuth, ProviderHttpClient, is_tag_prerelease, pick_best_release,
    sanitize_and_collect_assets, sort_releases_newest_first,
};
use crate::provider::{
    DEFAULT_USER_AGENT, ProviderCapabilities, ReleaseAsset, ReleaseInfo, ReleaseQuery,
    UpdateProvider,
};
use crate::security::{UrlPolicy, reject_duplicate_json_keys, sanitize_diagnostic_text};
use crate::version::Version;

/// Format served by a [`GenericHttpsProvider`] metadata endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GenericMetadataFormat {
    /// UniversalUpdater JSON release feed (single object, array, or `{ "releases": [...] }`).
    #[default]
    ReleaseFeed,
    /// Direct signed [`SignedManifest`] JSON document.
    ///
    /// Preview metadata is extracted solely to construct [`ReleaseInfo`] with
    /// `manifest_asset` pointing back to this endpoint; the shared core always
    /// re-fetches and cryptographically verifies the manifest through
    /// `verify_manifest_json` before trusting any field.
    SignedManifest,
}

/// Configuration builder for [`GenericHttpsProvider`].
#[derive(Debug, Clone)]
pub struct GenericHttpsConfig {
    /// Provider identifier (defaults to `"https"`).
    pub id: String,
    /// HTTPS URL pointing to the static release feed or signed manifest JSON.
    pub metadata_url: String,
    /// Expected JSON payload format.
    pub format: GenericMetadataFormat,
    /// Optional runtime authentication (same-origin scoped, redacted in `Debug`).
    pub auth: ProviderAuth,
    /// User-Agent header sent on metadata requests.
    pub user_agent: String,
    /// Per-request HTTP timeout.
    pub timeout: Duration,
    /// Retry policy for transient network, server, and rate-limit errors.
    pub retry_policy: RetryPolicy,
    /// URL validation policy (strict HTTPS by default).
    pub url_policy: UrlPolicy,
    /// Candidate filenames recognized as signed update manifests.
    pub manifest_filenames: Vec<String>,
    /// Resolve relative asset/manifest URLs against `metadata_url` before validating.
    pub resolve_relative_urls: bool,
}

impl GenericHttpsConfig {
    /// Creates a new configuration targeting a release feed JSON endpoint.
    pub fn release_feed(metadata_url: impl Into<String>) -> Self {
        Self {
            id: "https".to_owned(),
            metadata_url: metadata_url.into(),
            format: GenericMetadataFormat::ReleaseFeed,
            auth: ProviderAuth::None,
            user_agent: DEFAULT_USER_AGENT.to_owned(),
            timeout: Duration::from_secs(30),
            retry_policy: RetryPolicy::default(),
            url_policy: UrlPolicy::strict_https(),
            manifest_filenames: vec![
                "update-manifest.json".to_owned(),
                "manifest.json".to_owned(),
            ],
            resolve_relative_urls: true,
        }
    }

    /// Creates a new configuration targeting a single static signed manifest URL.
    pub fn signed_manifest(manifest_url: impl Into<String>) -> Self {
        let mut cfg = Self::release_feed(manifest_url);
        cfg.format = GenericMetadataFormat::SignedManifest;
        cfg
    }

    /// Sets a custom provider identifier.
    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    /// Sets optional runtime authentication credentials.
    #[must_use]
    pub fn with_auth(mut self, auth: ProviderAuth) -> Self {
        self.auth = auth;
        self
    }

    /// Sets a bearer token sent only to `metadata_url`'s exact origin.
    #[must_use]
    pub fn with_bearer_token(mut self, token: impl Into<String>) -> Self {
        let token = token.into();
        if !token.trim().is_empty() {
            self.auth = ProviderAuth::BearerToken(token);
        }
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

    /// Controls whether relative asset URLs are resolved against `metadata_url`.
    #[must_use]
    pub fn with_resolve_relative_urls(mut self, resolve: bool) -> Self {
        self.resolve_relative_urls = resolve;
        self
    }
}

/// Generic HTTPS provider for static hosting, object storage, and CDN release feeds.
#[derive(Debug, Clone)]
pub struct GenericHttpsProvider {
    id: String,
    metadata_url: Url,
    format: GenericMetadataFormat,
    manifest_filenames: Vec<String>,
    resolve_relative_urls: bool,
    http: ProviderHttpClient,
}

impl GenericHttpsProvider {
    /// Creates a new [`GenericHttpsProvider`] after validating endpoint URL and auth.
    pub fn new(config: GenericHttpsConfig) -> Result<Self> {
        if config.id.trim().is_empty() {
            return Err(UpdaterError::InvalidConfig(
                "provider id must not be empty".to_owned(),
            ));
        }
        let metadata_url = config.url_policy.validate_url(&config.metadata_url)?;
        let http = ProviderHttpClient::new(
            metadata_url.clone(),
            config.auth,
            config.user_agent,
            config.timeout,
            config.retry_policy,
            config.url_policy,
        )?;

        Ok(Self {
            id: config.id,
            metadata_url,
            format: config.format,
            manifest_filenames: config.manifest_filenames,
            resolve_relative_urls: config.resolve_relative_urls,
            http,
        })
    }

    /// Returns the validated metadata endpoint URL.
    #[must_use]
    pub fn metadata_url(&self) -> &Url {
        &self.metadata_url
    }

    fn decode_payload(&self, bytes: &[u8], target: &PlatformTarget) -> Result<Vec<ReleaseInfo>> {
        match self.format {
            GenericMetadataFormat::ReleaseFeed => parse_generic_feed_json_inner(
                bytes,
                &self.id,
                &self.metadata_url,
                target,
                self.http.url_policy(),
                &self.manifest_filenames,
                self.resolve_relative_urls,
            ),
            GenericMetadataFormat::SignedManifest => {
                let preview =
                    extract_untrusted_preview_from_manifest(bytes, &self.id, &self.metadata_url)?;
                Ok(vec![preview])
            }
        }
    }
}

#[async_trait]
impl UpdateProvider for GenericHttpsProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_prereleases: matches!(self.format, GenericMetadataFormat::ReleaseFeed),
            supports_range_resume: true,
            supports_signed_manifests: true,
        }
    }

    fn supports_release_listing(&self) -> bool {
        matches!(self.format, GenericMetadataFormat::ReleaseFeed)
    }

    async fn fetch_latest_release(&self, query: &ReleaseQuery) -> Result<ReleaseInfo> {
        let allow_prerelease = query.include_prerelease && query.channel.allows_prerelease();
        let releases = self.list_releases(query).await?;
        pick_best_release(releases, allow_prerelease).ok_or_else(|| {
            UpdaterError::ReleaseNotFound("no eligible releases found at HTTPS endpoint".to_owned())
        })
    }

    async fn list_releases(&self, query: &ReleaseQuery) -> Result<Vec<ReleaseInfo>> {
        let allow_prerelease = query.include_prerelease && query.channel.allows_prerelease();
        let bytes = self
            .http
            .get_bounded_bytes(
                &self.metadata_url,
                "application/json",
                query.max_response_bytes,
            )
            .await?;
        let mut releases = self.decode_payload(&bytes, &query.target)?;
        if !allow_prerelease {
            releases.retain(|r| !r.is_prerelease);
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

/// Parses a UniversalUpdater generic JSON release feed (for deterministic fixture
/// testing without network access).
///
/// Accepts `{ "releases": [...] }`, a JSON array `[...]`, or a single release object.
/// Unknown fields (such as attempted policy overrides) are ignored and never trusted.
pub fn parse_generic_feed_json(
    raw: &[u8],
    base_url: &Url,
    target: &PlatformTarget,
    url_policy: &UrlPolicy,
) -> Result<Vec<ReleaseInfo>> {
    let manifest_names = vec![
        "update-manifest.json".to_owned(),
        "manifest.json".to_owned(),
    ];
    parse_generic_feed_json_inner(
        raw,
        "https",
        base_url,
        target,
        url_policy,
        &manifest_names,
        true,
    )
}

fn parse_generic_feed_json_inner(
    raw: &[u8],
    provider_id: &str,
    base_url: &Url,
    target: &PlatformTarget,
    url_policy: &UrlPolicy,
    manifest_filenames: &[String],
    resolve_relative: bool,
) -> Result<Vec<ReleaseInfo>> {
    reject_duplicate_json_keys(raw).map_err(|e| {
        UpdaterError::MalformedResponse(format!("invalid release feed JSON structure: {e}"))
    })?;
    let envelope: GenericFeedEnvelope = serde_json::from_slice(raw)
        .map_err(|e| UpdaterError::MalformedResponse(format!("invalid release feed JSON: {e}")))?;

    let dtos = match envelope {
        GenericFeedEnvelope::Wrapped { releases } => releases,
        GenericFeedEnvelope::List(releases) => releases,
        GenericFeedEnvelope::Single(release) => vec![*release],
    };

    if dtos.is_empty() {
        return Ok(Vec::new());
    }

    let mut out = Vec::with_capacity(dtos.len());
    for dto in dtos {
        let version = Version::parse_tag(&dto.version)?;
        let tag = dto.tag.unwrap_or_else(|| format!("v{version}"));
        let published_at = dto.published_at.ok_or_else(|| {
            UpdaterError::MalformedResponse(format!(
                "release '{}' is missing published_at timestamp",
                sanitize_diagnostic_text(&tag, 64)
            ))
        })?;

        let html_url = match dto.html_url {
            Some(ref raw_url) => {
                let resolved = resolve_url(raw_url, base_url, resolve_relative, url_policy)?;
                Some(resolved)
            }
            None => None,
        };

        let mut raw_assets = Vec::with_capacity(dto.assets.len());
        for asset in dto.assets {
            let Ok(resolved_url) = resolve_url(&asset.url, base_url, resolve_relative, url_policy)
            else {
                continue;
            };
            raw_assets.push(ReleaseAsset {
                name: asset.name,
                download_url: resolved_url,
                size: asset.size,
                content_type: asset.content_type,
                unsigned_digest: asset.sha256,
            });
        }

        let (assets, selected_asset, mut manifest_asset) = sanitize_and_collect_assets(
            raw_assets,
            target,
            url_policy,
            manifest_filenames,
            provider_id,
        );

        if let Some(ref explicit_manifest) = dto.manifest_url {
            let resolved = resolve_url(explicit_manifest, base_url, resolve_relative, url_policy)?;
            manifest_asset = Some(ReleaseAsset {
                name: "update-manifest.json".to_owned(),
                download_url: resolved,
                size: 0,
                content_type: Some("application/json".to_owned()),
                unsigned_digest: None,
            });
        }

        let is_prerelease = dto.prerelease
            || dto.channel.is_some_and(|c| c == ReleaseChannel::Prerelease)
            || version.is_prerelease()
            || is_tag_prerelease(&tag);

        out.push(ReleaseInfo {
            provider_id: provider_id.to_owned(),
            tag,
            version,
            name: dto.name,
            release_notes: dto.release_notes,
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

fn resolve_url(
    raw: &str,
    base: &Url,
    allow_relative: bool,
    url_policy: &UrlPolicy,
) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(UpdaterError::InvalidUrl("asset URL is empty".to_owned()));
    }
    let resolved = if allow_relative && !trimmed.contains("://") {
        base.join(trimmed)
            .map_err(|_| UpdaterError::InvalidUrl("failed to resolve relative URL".to_owned()))?
    } else {
        Url::parse(trimmed)
            .map_err(|_| UpdaterError::InvalidUrl("URL could not be parsed".to_owned()))?
    };
    url_policy.validate_parsed(&resolved)?;
    Ok(resolved.into())
}

/// Extracts strictly untrusted metadata from a signed manifest JSON endpoint so
/// `UpdateOrchestrator` / `Updater` still re-fetches and verifies its Ed25519 signature.
fn extract_untrusted_preview_from_manifest(
    bytes: &[u8],
    provider_id: &str,
    manifest_url: &Url,
) -> Result<ReleaseInfo> {
    let parsed = SignedManifest::from_json_bounded(bytes, crate::policy::DEFAULT_MAX_METADATA_SIZE)
        .map_err(|e| {
            UpdaterError::MalformedResponse(format!("invalid signed manifest JSON: {e}"))
        })?;
    let p = parsed.payload;
    let manifest_asset = ReleaseAsset {
        name: "update-manifest.json".to_owned(),
        download_url: manifest_url.to_string(),
        size: bytes.len() as u64,
        content_type: Some("application/json".to_owned()),
        unsigned_digest: None,
    };
    Ok(ReleaseInfo {
        provider_id: provider_id.to_owned(),
        tag: format!("v{}", p.version),
        version: p.version,
        name: None,
        release_notes: p.release_notes,
        is_prerelease: p.channel.allows_prerelease(),
        published_at: p.published_at,
        html_url: None,
        assets: Vec::new(),
        selected_asset: None,
        manifest_asset: Some(manifest_asset),
    })
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum GenericFeedEnvelope {
    Wrapped { releases: Vec<GenericReleaseDto> },
    List(Vec<GenericReleaseDto>),
    Single(Box<GenericReleaseDto>),
}

#[derive(Debug, Deserialize)]
struct GenericReleaseDto {
    version: String,
    #[serde(default)]
    tag: Option<String>,
    #[serde(default)]
    channel: Option<ReleaseChannel>,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    release_notes: Option<String>,
    #[serde(default)]
    published_at: Option<DateTime<Utc>>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    manifest_url: Option<String>,
    #[serde(default)]
    assets: Vec<GenericAssetDto>,
}

#[derive(Debug, Deserialize)]
struct GenericAssetDto {
    name: String,
    url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    content_type: Option<String>,
    #[serde(default)]
    sha256: Option<String>,
}
