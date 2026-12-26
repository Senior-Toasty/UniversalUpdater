//! Reusable self-hosted release server provider built on [`GenericHttpsProvider`].
//!
//! Uses only documented UniversalUpdater release feed / signed manifest formats
//! and never assumes undocumented third-party APIs.

use std::time::Duration;

use async_trait::async_trait;
use url::Url;

use crate::error::{Result, UpdaterError};
use crate::policy::RetryPolicy;
use crate::provider::generic_https::{
    GenericHttpsConfig, GenericHttpsProvider, GenericMetadataFormat,
};
use crate::provider::http::ProviderAuth;
use crate::provider::{
    DEFAULT_USER_AGENT, ProviderCapabilities, ReleaseInfo, ReleaseQuery, UpdateProvider,
};
use crate::security::{UrlPolicy, is_same_origin};

/// Configuration for a self-hosted release infrastructure endpoint.
#[derive(Debug, Clone)]
pub struct SelfHostedProviderConfig {
    /// Stable provider identifier (defaults to `"self-hosted"`).
    pub id: String,
    /// HTTPS base URL of the self-hosted release server (e.g., `https://updates.example.com`).
    pub api_base_url: String,
    /// Relative path to the release feed JSON (defaults to `"/releases.json"`).
    pub releases_path: String,
    /// Optional explicit signed manifest URL (when using `SignedManifest` format).
    pub manifest_url: Option<String>,
    /// Payload format served by the endpoint.
    pub format: GenericMetadataFormat,
    /// Optional runtime authentication credentials (redacted in `Debug`, same-origin only).
    pub auth: ProviderAuth,
    /// User-Agent header sent with requests.
    pub user_agent: String,
    /// Per-request HTTP timeout.
    pub timeout: Duration,
    /// Retry policy for transient network, server, and rate-limit failures.
    pub retry_policy: RetryPolicy,
    /// URL validation policy (strict HTTPS by default).
    pub url_policy: UrlPolicy,
    /// Candidate filenames recognized as signed update manifests.
    pub manifest_filenames: Vec<String>,
}

impl SelfHostedProviderConfig {
    /// Creates a default self-hosted configuration pointing at `<api_base_url>/releases.json`.
    pub fn new(api_base_url: impl Into<String>) -> Self {
        Self {
            id: "self-hosted".to_owned(),
            api_base_url: api_base_url.into(),
            releases_path: "/releases.json".to_owned(),
            manifest_url: None,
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
        }
    }

    /// Overrides the provider identifier.
    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    /// Sets the relative releases feed path (must start with `/` and stay same-origin).
    #[must_use]
    pub fn with_releases_path(mut self, path: impl Into<String>) -> Self {
        self.releases_path = path.into();
        self
    }

    /// Sets an explicit signed manifest URL and switches format to [`GenericMetadataFormat::SignedManifest`].
    #[must_use]
    pub fn with_manifest_url(mut self, url: impl Into<String>) -> Self {
        self.manifest_url = Some(url.into());
        self.format = GenericMetadataFormat::SignedManifest;
        self
    }

    /// Sets explicit runtime authentication credentials.
    #[must_use]
    pub fn with_auth(mut self, auth: ProviderAuth) -> Self {
        self.auth = auth;
        self
    }

    /// Overrides the URL validation policy.
    #[must_use]
    pub fn with_url_policy(mut self, url_policy: UrlPolicy) -> Self {
        self.url_policy = url_policy;
        self
    }

    /// Overrides the request timeout.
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

/// Update provider backed by configurable self-hosted release infrastructure.
#[derive(Debug, Clone)]
pub struct SelfHostedProvider {
    inner: GenericHttpsProvider,
    api_base: Url,
}

impl SelfHostedProvider {
    /// Validates configuration and constructs a [`SelfHostedProvider`].
    pub fn new(config: SelfHostedProviderConfig) -> Result<Self> {
        let api_base = config.url_policy.validate_url(&config.api_base_url)?;
        let metadata_url = match config.manifest_url {
            Some(ref explicit) => {
                let parsed = config.url_policy.validate_url(explicit)?;
                parsed.to_string()
            }
            None => {
                validate_relative_api_path(&config.releases_path)?;
                let joined = api_base.join(&config.releases_path).map_err(|_| {
                    UpdaterError::InvalidConfig("invalid self-hosted releases_path".to_owned())
                })?;
                config.url_policy.validate_parsed(&joined)?;
                if !is_same_origin(&api_base, &joined) {
                    return Err(UpdaterError::InvalidUrl(
                        "releases_path must remain on the configured api_base_url origin"
                            .to_owned(),
                    ));
                }
                joined.to_string()
            }
        };

        let generic_cfg = GenericHttpsConfig {
            id: config.id,
            metadata_url,
            format: config.format,
            auth: config.auth,
            user_agent: config.user_agent,
            timeout: config.timeout,
            retry_policy: config.retry_policy,
            url_policy: config.url_policy,
            manifest_filenames: config.manifest_filenames,
            resolve_relative_urls: true,
        };
        let inner = GenericHttpsProvider::new(generic_cfg)?;
        Ok(Self { inner, api_base })
    }

    /// Returns the validated base API URL.
    #[must_use]
    pub fn api_base_url(&self) -> &Url {
        &self.api_base
    }

    /// Returns the resolved metadata endpoint URL.
    #[must_use]
    pub fn metadata_url(&self) -> &Url {
        self.inner.metadata_url()
    }
}

fn validate_relative_api_path(path: &str) -> Result<()> {
    let trimmed = path.trim();
    if trimmed.is_empty()
        || !trimmed.starts_with('/')
        || trimmed.starts_with("//")
        || trimmed.contains("://")
        || trimmed.contains("..")
        || trimmed.contains('\\')
        || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return Err(UpdaterError::InvalidConfig(
            "self-hosted releases_path must be a safe relative path starting with '/'".to_owned(),
        ));
    }
    Ok(())
}

#[async_trait]
impl UpdateProvider for SelfHostedProvider {
    fn id(&self) -> &str {
        self.inner.id()
    }

    fn capabilities(&self) -> ProviderCapabilities {
        self.inner.capabilities()
    }

    fn supports_release_listing(&self) -> bool {
        self.inner.supports_release_listing()
    }

    async fn fetch_latest_release(&self, query: &ReleaseQuery) -> Result<ReleaseInfo> {
        self.inner.fetch_latest_release(query).await
    }

    async fn list_releases(&self, query: &ReleaseQuery) -> Result<Vec<ReleaseInfo>> {
        self.inner.list_releases(query).await
    }

    async fn fetch_manifest_bytes(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>> {
        self.inner.fetch_manifest_bytes(url, max_bytes).await
    }
}
