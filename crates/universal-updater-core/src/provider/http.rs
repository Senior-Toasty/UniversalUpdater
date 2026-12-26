//! Shared HTTP transport, credential scoping/redaction, retry/rate-limit handling,
//! asset sanitization, and release selection helpers shared by all providers.

use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::{
    ACCEPT, HeaderMap, HeaderName, HeaderValue, IF_MODIFIED_SINCE, IF_NONE_MATCH, RETRY_AFTER,
    USER_AGENT,
};
use url::Url;

use crate::error::{Result, UpdaterError};
use crate::platform::{PlatformTarget, select_asset_for_target};
use crate::policy::{MAX_RETRIES_LIMIT, MAX_RETRY_DELAY, RetryPolicy};
use crate::provider::{ReleaseAsset, ReleaseInfo};
use crate::security::{
    UrlPolicy, is_same_origin, sanitize_asset_filename, sanitize_diagnostic_text,
};
use crate::version::Version;

/// Runtime authentication credentials supplied to a release provider.
///
/// Credentials are **only** attached when the destination URL matches the
/// provider's exact configured origin (`scheme + host + port`). Custom [`fmt::Debug`]
/// output always redacts secret values so tokens never appear in logs or errors.
#[derive(Clone, Default)]
pub enum ProviderAuth {
    /// Unauthenticated public access.
    #[default]
    None,
    /// `Authorization: Bearer <token>` header (e.g., GitHub PAT, GitLab OAuth/JWT, API bearer).
    BearerToken(String),
    /// `PRIVATE-TOKEN: <token>` header (GitLab personal/project/group access token).
    PrivateToken(String),
    /// Custom HTTP authentication header (e.g., `X-Api-Key`).
    CustomHeader {
        /// Valid HTTP header name.
        name: String,
        /// Secret header value (marked sensitive and redacted in debug output).
        value: String,
    },
}

impl fmt::Debug for ProviderAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str("ProviderAuth::None"),
            Self::BearerToken(_) => f.write_str("ProviderAuth::BearerToken(<redacted>)"),
            Self::PrivateToken(_) => f.write_str("ProviderAuth::PrivateToken(<redacted>)"),
            Self::CustomHeader { name, .. } => f
                .debug_struct("ProviderAuth::CustomHeader")
                .field("name", name)
                .field("value", &"<redacted>")
                .finish(),
        }
    }
}

const MAX_RETRY_AFTER_SECS: u64 = 3600;
const MAX_BODY_PREALLOC_BYTES: usize = 256 * 1024;

const FORBIDDEN_AUTH_HEADERS: &[&str] = &[
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "accept-encoding",
    "user-agent",
    "proxy-authorization",
    "cookie",
    "content-type",
    "accept",
    "range",
    "if-range",
    "x-forwarded-for",
    "referer",
    "origin",
    "te",
    "upgrade",
    "expect",
];

impl ProviderAuth {
    /// Returns `true` when no credentials are configured.
    #[must_use]
    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    /// Validates that configured authentication headers/tokens are non-empty,
    /// free of control characters, and do not override transport headers.
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::None => Ok(()),
            Self::BearerToken(token) | Self::PrivateToken(token) => validate_secret_value(token),
            Self::CustomHeader { name, value } => {
                let trimmed_name = name.trim();
                if trimmed_name.is_empty() {
                    return Err(UpdaterError::InvalidConfig(
                        "auth header name must not be empty".to_owned(),
                    ));
                }
                if FORBIDDEN_AUTH_HEADERS
                    .iter()
                    .any(|h| h.eq_ignore_ascii_case(trimmed_name))
                {
                    return Err(UpdaterError::InvalidConfig(format!(
                        "header '{trimmed_name}' cannot be overridden by auth configuration"
                    )));
                }
                HeaderName::from_bytes(trimmed_name.as_bytes()).map_err(|_| {
                    UpdaterError::InvalidConfig("invalid HTTP auth header name".to_owned())
                })?;
                validate_secret_value(value)
            }
        }
    }

    fn apply_if_same_origin(
        &self,
        mut req: reqwest::RequestBuilder,
        target_url: &Url,
        auth_origin: &Url,
    ) -> reqwest::RequestBuilder {
        if !is_same_origin(target_url, auth_origin) {
            return req;
        }
        match self {
            Self::None => req,
            Self::BearerToken(token) => {
                if let Ok(mut val) = HeaderValue::from_str(&format!("Bearer {token}")) {
                    val.set_sensitive(true);
                    req = req.header(reqwest::header::AUTHORIZATION, val);
                }
                req
            }
            Self::PrivateToken(token) => {
                if let Ok(mut val) = HeaderValue::from_str(token) {
                    val.set_sensitive(true);
                    req = req.header("PRIVATE-TOKEN", val);
                }
                req
            }
            Self::CustomHeader { name, value } => {
                if let (Ok(hname), Ok(mut hval)) = (
                    HeaderName::from_bytes(name.trim().as_bytes()),
                    HeaderValue::from_str(value),
                ) {
                    hval.set_sensitive(true);
                    req = req.header(hname, hval);
                }
                req
            }
        }
    }
}

fn validate_secret_value(value: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(UpdaterError::InvalidConfig(
            "authentication credential must not be empty".to_owned(),
        ));
    }
    if value.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(UpdaterError::InvalidConfig(
            "authentication credential contains control characters".to_owned(),
        ));
    }
    HeaderValue::from_str(value).map_err(|_| {
        UpdaterError::InvalidConfig("invalid HTTP authentication header value".to_owned())
    })?;
    Ok(())
}

/// Response returned from a bounded HTTP GET request.
pub(crate) struct HttpBytesResponse {
    pub(crate) bytes: Vec<u8>,
    pub(crate) headers: HeaderMap,
}

/// Outcome of a bounded conditional HTTP GET (`If-None-Match` / `If-Modified-Since`).
pub(crate) enum ConditionalGetResponse {
    /// Server returned a full representation (`2xx`).
    Modified(HttpBytesResponse),
    /// Server confirmed the cached representation is unchanged (`304 Not Modified`).
    NotModified {
        /// Response headers from the `304` response (e.g., refreshed `ETag`/`Cache-Control`).
        #[allow(dead_code)]
        headers: HeaderMap,
    },
}

/// Shared HTTP client wrapper enforcing HTTPS, safe redirects with cross-origin
/// credential stripping, bounded response reads, and retry/backoff policies.
#[derive(Debug, Clone)]
pub(crate) struct ProviderHttpClient {
    auth_origin: Url,
    auth: ProviderAuth,
    user_agent: String,
    url_policy: UrlPolicy,
    retry_policy: RetryPolicy,
    client: reqwest::Client,
}

impl ProviderHttpClient {
    pub(crate) fn new(
        auth_origin: Url,
        auth: ProviderAuth,
        user_agent: String,
        timeout: Duration,
        retry_policy: RetryPolicy,
        url_policy: UrlPolicy,
    ) -> Result<Self> {
        auth.validate()?;
        if user_agent.trim().is_empty() {
            return Err(UpdaterError::InvalidConfig(
                "user_agent must not be empty".to_owned(),
            ));
        }
        if user_agent.chars().any(|c| c.is_control()) {
            return Err(UpdaterError::InvalidConfig(
                "user_agent must not contain control characters".to_owned(),
            ));
        }
        HeaderValue::from_str(&user_agent).map_err(|_| {
            UpdaterError::InvalidConfig("user_agent is not a valid HTTP header value".to_owned())
        })?;
        if timeout.is_zero() {
            return Err(UpdaterError::InvalidConfig(
                "HTTP request timeout must be greater than zero".to_owned(),
            ));
        }
        if retry_policy.max_retries > MAX_RETRIES_LIMIT {
            return Err(UpdaterError::InvalidConfig(format!(
                "retry_policy.max_retries must not exceed {MAX_RETRIES_LIMIT}"
            )));
        }
        if retry_policy.max_delay > MAX_RETRY_DELAY {
            return Err(UpdaterError::InvalidConfig(format!(
                "retry_policy.max_delay must not exceed {} seconds",
                MAX_RETRY_DELAY.as_secs()
            )));
        }
        // Handle redirects manually so custom auth headers (PRIVATE-TOKEN, X-Api-Key)
        // are guaranteed to be stripped on any cross-origin redirect hop.
        let connect_timeout = timeout.min(Duration::from_secs(15));
        let client = reqwest::Client::builder()
            .connect_timeout(connect_timeout)
            .timeout(timeout)
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(4)
            .tcp_keepalive(Duration::from_secs(30))
            .min_tls_version(reqwest::tls::Version::TLS_1_2)
            .https_only(url_policy.is_https_only())
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| {
                UpdaterError::InvalidConfig(format!("failed to build HTTP client: {e}"))
            })?;

        Ok(Self {
            auth_origin,
            auth,
            user_agent,
            url_policy,
            retry_policy,
            client,
        })
    }

    pub(crate) fn url_policy(&self) -> &UrlPolicy {
        &self.url_policy
    }

    pub(crate) async fn get_bounded_bytes(
        &self,
        url: &Url,
        accept: &str,
        max_bytes: u64,
    ) -> Result<Vec<u8>> {
        Ok(self
            .get_bounded_with_headers(url, accept, max_bytes)
            .await?
            .bytes)
    }

    pub(crate) async fn get_bounded_with_headers(
        &self,
        url: &Url,
        accept: &str,
        max_bytes: u64,
    ) -> Result<HttpBytesResponse> {
        match self
            .get_conditional_with_headers(url, accept, max_bytes, None, None)
            .await?
        {
            ConditionalGetResponse::Modified(resp) => Ok(resp),
            ConditionalGetResponse::NotModified { .. } => Err(UpdaterError::ServerError {
                status: 304,
                message: "unexpected HTTP 304 Not Modified without conditional validators"
                    .to_owned(),
            }),
        }
    }

    pub(crate) async fn get_conditional_with_headers(
        &self,
        url: &Url,
        accept: &str,
        max_bytes: u64,
        if_none_match: Option<&str>,
        if_modified_since: Option<&str>,
    ) -> Result<ConditionalGetResponse> {
        let max_attempts = self.retry_policy.max_retries.saturating_add(1);
        let mut attempt = 0u32;
        loop {
            match self
                .get_once(url, accept, max_bytes, if_none_match, if_modified_since)
                .await
            {
                Ok(resp) => return Ok(resp),
                Err(err) if err.is_retryable() && attempt + 1 < max_attempts => {
                    let delay = self
                        .retry_policy
                        .delay_for_attempt(attempt, err.retry_after());
                    attempt += 1;
                    tokio::time::sleep(delay).await;
                }
                Err(err) => return Err(err),
            }
        }
    }

    async fn get_once(
        &self,
        url: &Url,
        accept: &str,
        max_bytes: u64,
        if_none_match: Option<&str>,
        if_modified_since: Option<&str>,
    ) -> Result<ConditionalGetResponse> {
        if max_bytes == 0 {
            return Err(UpdaterError::InvalidConfig(
                "max_bytes must be greater than zero".to_owned(),
            ));
        }
        let mut current = url.clone();
        self.url_policy.validate_parsed(&current)?;

        let mut redirects = 0usize;
        let response = loop {
            let mut req = self
                .client
                .get(current.clone())
                .header(USER_AGENT, &self.user_agent)
                .header(ACCEPT, accept);
            if let Some(etag) = if_none_match
                && !etag.is_empty()
                && !etag.bytes().any(|b| b < 0x20 || b == 0x7f)
            {
                req = req.header(IF_NONE_MATCH, etag);
            }
            if let Some(lm) = if_modified_since
                && !lm.is_empty()
                && !lm.bytes().any(|b| b < 0x20 || b == 0x7f)
            {
                req = req.header(IF_MODIFIED_SINCE, lm);
            }
            req = self
                .auth
                .apply_if_same_origin(req, &current, &self.auth_origin);

            let resp = req.send().await.map_err(map_reqwest_error)?;
            let status = resp.status();
            if status.is_redirection() {
                if redirects >= self.url_policy.max_redirects() {
                    return Err(UpdaterError::InvalidRedirect(format!(
                        "exceeded maximum of {} redirects",
                        self.url_policy.max_redirects()
                    )));
                }
                let loc = resp
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| {
                        UpdaterError::InvalidRedirect("redirect missing Location header".to_owned())
                    })?;
                let next = current.join(loc).map_err(|_| {
                    UpdaterError::InvalidRedirect("invalid redirect Location URL".to_owned())
                })?;
                self.url_policy.validate_parsed(&next)?;
                if current.scheme() == "https" && next.scheme() != "https" {
                    return Err(UpdaterError::InvalidRedirect(
                        "HTTPS to non-HTTPS redirect downgrade forbidden".to_owned(),
                    ));
                }
                current = next;
                redirects += 1;
                continue;
            }
            break resp;
        };

        let status = response.status();
        if status == reqwest::StatusCode::NOT_MODIFIED {
            if if_none_match.is_some() || if_modified_since.is_some() {
                return Ok(ConditionalGetResponse::NotModified {
                    headers: response.headers().clone(),
                });
            }
            return Err(classify_http_status(status.as_u16(), response.headers()));
        }
        if !status.is_success() {
            return Err(classify_http_status(status.as_u16(), response.headers()));
        }

        let content_length = response.content_length();
        if let Some(len) = content_length
            && len > max_bytes
        {
            return Err(UpdaterError::SizeLimitExceeded {
                actual: len,
                limit: max_bytes,
            });
        }

        // Safely hint initial capacity without trusting unbounded Content-Length values.
        let initial_cap = content_length
            .map(|len| len.min(max_bytes).min(MAX_BODY_PREALLOC_BYTES as u64) as usize)
            .unwrap_or(0);
        let mut body = Vec::with_capacity(initial_cap);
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

        Ok(ConditionalGetResponse::Modified(HttpBytesResponse {
            bytes: body,
            headers: resp.headers().clone(),
        }))
    }
}

/// Validates a single repository/owner path segment.
pub(crate) fn validate_repo_segment(segment: &str, field: &str) -> Result<()> {
    if segment.is_empty()
        || segment.len() > 100
        || !segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        || segment == "."
        || segment == ".."
    {
        return Err(UpdaterError::InvalidConfig(format!(
            "invalid repository {field}"
        )));
    }
    Ok(())
}

/// Percent-encodes a path segment (RFC 3986 unreserved characters preserved).
///
/// Used for GitLab project paths such as `group/subgroup/project`.
pub(crate) fn encode_path_segment(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len() * 2);
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

/// Returns `true` when `tag` parses as a SemVer prerelease.
pub(crate) fn is_tag_prerelease(tag: &str) -> bool {
    Version::parse_tag(tag).is_ok_and(|v| v.is_prerelease())
}

/// Returns `true` when `filename` matches any configured signed manifest filename.
pub(crate) fn is_manifest_filename(filename: &str, manifest_filenames: &[String]) -> bool {
    manifest_filenames
        .iter()
        .any(|m| m.eq_ignore_ascii_case(filename))
}

/// Filters candidate assets through filename sanitization and [`UrlPolicy`],
/// identifies the optional signed manifest asset, and selects the best target asset.
pub(crate) fn sanitize_and_collect_assets(
    raw_assets: Vec<ReleaseAsset>,
    target: &PlatformTarget,
    url_policy: &UrlPolicy,
    manifest_filenames: &[String],
    provider_label: &str,
) -> (
    Vec<ReleaseAsset>,
    Option<ReleaseAsset>,
    Option<ReleaseAsset>,
) {
    let mut assets = Vec::with_capacity(raw_assets.len());
    let mut manifest_asset = None;

    for asset in raw_assets {
        if sanitize_asset_filename(&asset.name).is_err() {
            tracing::warn!(
                provider = provider_label,
                asset = %sanitize_diagnostic_text(&asset.name, 128),
                "skipping asset with unsafe filename"
            );
            continue;
        }
        if url_policy.validate_url(&asset.download_url).is_err() {
            tracing::warn!(
                provider = provider_label,
                asset = %sanitize_diagnostic_text(&asset.name, 128),
                "skipping asset with invalid download URL"
            );
            continue;
        }
        if manifest_asset.is_none() && is_manifest_filename(&asset.name, manifest_filenames) {
            manifest_asset = Some(asset.clone());
        }
        assets.push(asset);
    }

    let selected_asset = select_asset_for_target(&assets, target).cloned();
    (assets, selected_asset, manifest_asset)
}

/// Selects the newest eligible release from normalized candidates.
///
/// Prefers strictly higher semantic versions; on equal version prefers stable
/// releases over prereleases.
pub(crate) fn pick_best_release(
    releases: Vec<ReleaseInfo>,
    include_prerelease: bool,
) -> Option<ReleaseInfo> {
    let mut best: Option<ReleaseInfo> = None;
    for release in releases {
        if !include_prerelease && release.is_prerelease {
            continue;
        }
        match best {
            None => best = Some(release),
            Some(ref current) => {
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
    best
}

/// Sorts releases newest-first by SemVer, preferring stable over prerelease on ties.
pub(crate) fn sort_releases_newest_first(releases: &mut [ReleaseInfo]) {
    releases.sort_by(|a, b| {
        b.version
            .cmp(&a.version)
            .then_with(|| a.is_prerelease.cmp(&b.is_prerelease))
    });
}

/// Classifies an HTTP status code and rate-limit headers into a typed [`UpdaterError`].
pub(crate) fn classify_http_status(status: u16, headers: &HeaderMap) -> UpdaterError {
    if status == 429 || (status == 403 && is_rate_limit_headers(headers)) {
        return UpdaterError::RateLimited {
            retry_after: parse_retry_after(headers),
        };
    }
    match status {
        401 => UpdaterError::ClientError {
            status,
            message: "authentication failed (HTTP 401 Unauthorized)".to_owned(),
        },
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
        .or_else(|| headers.get("ratelimit-remaining"))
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
        .or_else(|| headers.get("ratelimit-reset"))
        .and_then(|v| v.to_str().ok())
        && let Ok(reset_epoch) = reset_str.trim().parse::<u64>()
        && let Ok(now_epoch) = SystemTime::now().duration_since(UNIX_EPOCH)
    {
        let secs = reset_epoch
            .saturating_sub(now_epoch.as_secs())
            .min(MAX_RETRY_AFTER_SECS);
        return Some(Duration::from_secs(secs));
    }
    None
}

fn parse_retry_after_value(value: &HeaderValue) -> Option<Duration> {
    let s = value.to_str().ok()?.trim();
    let secs = s.parse::<u64>().ok()?.min(MAX_RETRY_AFTER_SECS);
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
