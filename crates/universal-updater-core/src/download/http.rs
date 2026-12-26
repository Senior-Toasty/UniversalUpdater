//! Secure HTTP response validation, range parsing, and HTML error detection.

use reqwest::header::{
    CONTENT_RANGE, CONTENT_TYPE, ETAG, HeaderMap, IF_RANGE, LAST_MODIFIED, RANGE,
};
use url::Url;

use crate::error::{Result, UpdaterError};
use crate::security::{UrlPolicy, sanitize_diagnostic_text};

/// Validated HTTP `Content-Range` response descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ValidatedRange {
    pub(crate) start: u64,
    pub(crate) end: u64,
    pub(crate) total: Option<u64>,
}

/// Validates a `Content-Range` header strictly against `expected_start` and optional `expected_total`.
///
/// Rejects malformed syntax, inverted bounds (`end < start`), mismatched start offsets,
/// integer overflows, and inconsistent total lengths.
pub(crate) fn validate_content_range(
    headers: &HeaderMap,
    expected_start: u64,
    expected_total: Option<u64>,
) -> Result<ValidatedRange> {
    let raw = headers
        .get(CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| {
            UpdaterError::Network("206 Partial Content missing Content-Range header".to_owned())
        })?;

    let parsed = parse_content_range(raw).ok_or_else(|| {
        UpdaterError::Network(format!(
            "malformed Content-Range header: '{}'",
            sanitize_diagnostic_text(raw, 64)
        ))
    })?;

    if parsed.start != expected_start {
        return Err(UpdaterError::Network(format!(
            "Content-Range start {} does not match requested offset {expected_start}",
            parsed.start
        )));
    }

    if let Some(total) = parsed.total {
        if parsed.end >= total {
            return Err(UpdaterError::Network(format!(
                "Content-Range end {} is out of bounds for total {total}",
                parsed.end
            )));
        }
        if let Some(exp) = expected_total
            && total != exp
        {
            return Err(UpdaterError::ContentLengthMismatch {
                expected: exp,
                actual: total,
            });
        }
    }

    Ok(parsed)
}

/// Parses an HTTP `Content-Range: bytes START-END/TOTAL` header.
pub(crate) fn parse_content_range(header: &str) -> Option<ValidatedRange> {
    let rest = header.trim().strip_prefix("bytes ")?;
    let (range_part, total_part) = rest.split_once('/')?;
    let (start_str, end_str) = range_part.split_once('-')?;

    let start = start_str.trim().parse::<u64>().ok()?;
    let end = end_str.trim().parse::<u64>().ok()?;
    if end < start {
        return None;
    }

    let total = if total_part.trim() == "*" {
        None
    } else {
        Some(total_part.trim().parse::<u64>().ok()?)
    };

    Some(ValidatedRange { start, end, total })
}

/// Applies `Range` and `If-Range` headers when resuming from an existing partial file.
pub(crate) fn apply_range_headers(
    mut builder: reqwest::RequestBuilder,
    offset: u64,
    etag: Option<&str>,
    last_modified: Option<&str>,
) -> reqwest::RequestBuilder {
    builder = builder.header(RANGE, format!("bytes={offset}-"));
    if let Some(tag) = etag {
        builder = builder.header(IF_RANGE, tag);
    } else if let Some(lm) = last_modified {
        builder = builder.header(IF_RANGE, lm);
    }
    builder
}

/// Extracts optional `ETag` and `Last-Modified` validators from HTTP headers.
pub(crate) fn extract_validators(headers: &HeaderMap) -> (Option<String>, Option<String>) {
    let etag = headers
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let last_modified = headers
        .get(LAST_MODIFIED)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    (etag, last_modified)
}

/// Returns `true` when the response `Content-Type` indicates an HTML/XHTML page
/// or unexpected text error response where a binary artifact was expected.
pub(crate) fn is_unexpected_html_response(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| {
            let lower = ct.to_ascii_lowercase();
            let media = lower.split(';').next().unwrap_or(&lower).trim();
            matches!(media, "text/html" | "application/xhtml+xml")
        })
}

/// Checks leading body bytes for HTML documents masquerading as binary streams.
pub(crate) fn looks_like_html_body(chunk: &[u8]) -> bool {
    let mut prefix = [0u8; 16];
    let mut len = 0usize;
    for &b in chunk
        .iter()
        .skip_while(|b| b.is_ascii_whitespace())
        .take(16)
    {
        prefix[len] = b.to_ascii_lowercase();
        len += 1;
    }
    let slice = &prefix[..len];
    slice.starts_with(b"<!doctype html") || slice.starts_with(b"<html")
}

/// Validates a final response URL (after redirects) against the configured [`UrlPolicy`].
pub(crate) fn validate_final_url(url_policy: &UrlPolicy, final_url: &Url) -> Result<()> {
    url_policy.validate_parsed(final_url)
}

/// Determines whether a remote validator changed relative to persisted partial metadata.
pub(crate) fn validators_changed(
    saved_etag: Option<&str>,
    saved_last_modified: Option<&str>,
    response_headers: &HeaderMap,
) -> bool {
    let (resp_etag, resp_lm) = extract_validators(response_headers);
    if let (Some(old), Some(new)) = (saved_etag, resp_etag.as_deref()) {
        return old != new;
    }
    if let (Some(old), Some(new)) = (saved_last_modified, resp_lm.as_deref()) {
        return old != new;
    }
    false
}
