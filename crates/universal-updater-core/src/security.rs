//! Security primitives: URL validation, path sanitization, trusted keys,
//! JSON duplicate-key rejection, diagnostic sanitization, and SHA-256.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::net::IpAddr;
use std::path::Path;

use chrono::{DateTime, Utc};
use ed25519_dalek::VerifyingKey;
use reqwest::redirect;
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;
use url::Url;

use crate::error::{Result, UpdaterError};

/// Maximum number of HTTP redirects allowed for API and asset downloads.
pub const MAX_REDIRECTS: usize = 5;

/// Maximum allowed length in bytes for manifest `key_id` or `app_id` identifiers.
pub const MAX_IDENTIFIER_LEN: usize = 128;

/// Maximum nesting depth permitted when scanning JSON for duplicate keys.
pub const MAX_JSON_DEPTH: usize = 64;

/// Policy controlling which remote URLs the updater accepts.
#[derive(Debug, Clone)]
pub struct UrlPolicy {
    https_only: bool,
    max_redirects: usize,
    allowed_hosts: Option<Vec<String>>,
    block_metadata_endpoints: bool,
    #[cfg(any(test, feature = "test-insecure-http"))]
    allow_loopback_http: bool,
}

impl Default for UrlPolicy {
    fn default() -> Self {
        Self::strict_https()
    }
}

impl UrlPolicy {
    /// Strict production policy: HTTPS only, no embedded credentials,
    /// cloud-metadata endpoints blocked, and bounded redirects.
    #[must_use]
    pub fn strict_https() -> Self {
        Self {
            https_only: true,
            max_redirects: MAX_REDIRECTS,
            allowed_hosts: None,
            block_metadata_endpoints: true,
            #[cfg(any(test, feature = "test-insecure-http"))]
            allow_loopback_http: false,
        }
    }

    /// Test-only policy permitting plain HTTP strictly to `127.0.0.1`, `::1`, or `localhost`.
    ///
    /// This constructor is unavailable in normal production builds.
    #[cfg(any(test, feature = "test-insecure-http"))]
    #[must_use]
    pub fn allow_loopback_http_for_tests() -> Self {
        Self {
            https_only: false,
            max_redirects: MAX_REDIRECTS,
            allowed_hosts: None,
            block_metadata_endpoints: true,
            allow_loopback_http: true,
        }
    }

    /// Returns `true` when this policy requires HTTPS for every request and redirect.
    #[must_use]
    pub fn is_https_only(&self) -> bool {
        self.https_only
    }

    /// Returns the maximum number of allowed redirects.
    #[must_use]
    pub fn max_redirects(&self) -> usize {
        self.max_redirects
    }

    /// Overrides the maximum number of allowed redirects (minimum 0).
    #[must_use]
    pub fn with_max_redirects(mut self, max_redirects: usize) -> Self {
        self.max_redirects = max_redirects;
        self
    }

    /// Restricts all validated URLs and redirects to an explicit lowercase host allowlist.
    ///
    /// Passing an empty iterator clears any previously allowed hosts and denies all hosts.
    #[must_use]
    pub fn with_allowed_hosts<I, S>(mut self, hosts: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let normalized = hosts
            .into_iter()
            .map(|h| h.into().trim().to_ascii_lowercase())
            .filter(|h| !h.is_empty())
            .collect();
        self.allowed_hosts = Some(normalized);
        self
    }

    /// Configures whether cloud-metadata and link-local/unspecified endpoints are rejected.
    #[must_use]
    pub fn with_block_metadata_endpoints(mut self, block: bool) -> Self {
        self.block_metadata_endpoints = block;
        self
    }

    /// Validates a URL string against this policy and returns the parsed [`Url`].
    pub fn validate_url(&self, raw: &str) -> Result<Url> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(UpdaterError::InvalidUrl("URL is empty".to_owned()));
        }
        if trimmed.chars().any(|c| c.is_control()) {
            return Err(UpdaterError::InvalidUrl(
                "URL contains control characters".to_owned(),
            ));
        }
        let parsed = Url::parse(trimmed)
            .map_err(|_| UpdaterError::InvalidUrl("URL could not be parsed".to_owned()))?;
        self.validate_parsed(&parsed)?;
        Ok(parsed)
    }

    /// Validates an already-parsed [`Url`] against this policy.
    pub fn validate_parsed(&self, url: &Url) -> Result<()> {
        if !url.username().is_empty() || url.password().is_some() {
            return Err(UpdaterError::InvalidUrl(
                "URL must not contain embedded credentials".to_owned(),
            ));
        }

        let host = url
            .host_str()
            .filter(|h| !h.is_empty())
            .ok_or_else(|| UpdaterError::InvalidUrl("URL must have a valid host".to_owned()))?;
        let host_lower = host.to_ascii_lowercase();
        let host_normalized = host_lower.trim_end_matches('.');

        if self.block_metadata_endpoints
            && is_blocked_metadata_or_unspecified_host(host_normalized)
        {
            return Err(UpdaterError::InvalidUrl(
                "URL host is a forbidden metadata or unspecified endpoint".to_owned(),
            ));
        }

        if let Some(ref allowlist) = self.allowed_hosts
            && !allowlist
                .iter()
                .any(|allowed| allowed.to_ascii_lowercase().trim_end_matches('.') == host_normalized)
        {
            return Err(UpdaterError::InvalidUrl(format!(
                "URL host '{}' is not in the configured allowlist",
                sanitize_diagnostic_text(&host_lower, 128)
            )));
        }

        match url.scheme() {
            "https" => Ok(()),
            "http" => {
                #[cfg(any(test, feature = "test-insecure-http"))]
                if self.allow_loopback_http && is_loopback_host(host) {
                    return Ok(());
                }
                let _ = host;
                let _ = self.https_only;
                Err(UpdaterError::InvalidUrl(
                    "only HTTPS URLs are permitted".to_owned(),
                ))
            }
            scheme => Err(UpdaterError::InvalidUrl(format!(
                "unsupported URL scheme '{}'",
                sanitize_diagnostic_text(scheme, 32)
            ))),
        }
    }

    /// Builds a `reqwest` redirect policy enforcing HTTPS-only, hop validation,
    /// and a strict redirect ceiling.
    #[must_use]
    pub fn build_redirect_policy(&self) -> redirect::Policy {
        let policy = self.clone();
        redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= policy.max_redirects {
                return attempt.error(UpdaterError::InvalidRedirect(format!(
                    "exceeded maximum of {} redirects",
                    policy.max_redirects
                )));
            }
            if let Err(err) = policy.validate_parsed(attempt.url()) {
                return attempt.error(UpdaterError::InvalidRedirect(err.to_string()));
            }
            // Never permit HTTPS -> HTTP downgrade even in test loopback mode.
            if let Some(prev) = attempt.previous().last()
                && prev.scheme() == "https"
                && attempt.url().scheme() != "https"
            {
                return attempt.error(UpdaterError::InvalidRedirect(
                    "HTTPS to non-HTTPS redirect downgrade forbidden".to_owned(),
                ));
            }
            attempt.follow()
        })
    }
}

fn is_blocked_metadata_or_unspecified_host(host_lower: &str) -> bool {
    let bare = host_lower
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host_lower)
        .trim_end_matches('.');

    if matches!(
        bare,
        "metadata.google.internal"
            | "metadata.goog"
            | "instance-data"
            | "169.254.169.254"
            | "169.254.170.2"
            | "100.100.100.200"
    ) {
        return true;
    }

    if let Ok(ip) = bare.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => v4.octets()[0] == 0 || v4.is_link_local() || v4.is_broadcast(),
            IpAddr::V6(v6) => {
                v6.is_unspecified()
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
                    || v6.to_ipv4_mapped().is_some_and(|v4| {
                        v4.octets()[0] == 0 || v4.is_link_local() || v4.is_broadcast()
                    })
            }
        };
    }

    false
}

/// Returns `true` if both URLs share the exact same scheme, host, and effective port.
#[must_use]
pub fn is_same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str().map(str::to_ascii_lowercase) == b.host_str().map(str::to_ascii_lowercase)
        && a.port_or_known_default() == b.port_or_known_default()
}

/// Returns a safe representation of a URL without query parameters, fragments, or credentials.
#[must_use]
pub fn redact_url(url: &Url) -> String {
    let mut out = format!(
        "{}://{}",
        sanitize_diagnostic_text(url.scheme(), 16),
        sanitize_diagnostic_text(url.host_str().unwrap_or("<unknown>"), 128)
    );
    if let Some(port) = url.port() {
        out.push(':');
        out.push_str(&port.to_string());
    }
    out.push_str(&sanitize_diagnostic_text(url.path(), 256));
    out
}

/// Sanitizes untrusted text before emitting it in logs or error diagnostics.
///
/// Strips ASCII/Unicode control characters (including ANSI escapes and newlines),
/// redacts common bearer/token credential patterns, and caps output length on a
/// valid UTF-8 boundary.
#[must_use]
pub fn sanitize_diagnostic_text(raw: &str, max_len: usize) -> String {
    let mut cleaned = String::with_capacity(raw.len().min(max_len));
    let mut byte_count = 0usize;
    let mut truncated = false;

    for ch in raw.chars() {
        let replacement = if ch.is_control() || is_bidi_control(ch) {
            '?'
        } else {
            ch
        };
        let char_len = replacement.len_utf8();
        if byte_count + char_len > max_len {
            truncated = true;
            break;
        }
        cleaned.push(replacement);
        byte_count += char_len;
    }

    let redacted = redact_credential_substrings(&cleaned);
    if truncated {
        format!("{redacted}...")
    } else {
        redacted
    }
}

fn redact_credential_substrings(input: &str) -> String {
    let prefixes = [
        "proxy-authorization:",
        "authorization:",
        "bearer ",
        "basic ",
        "private-token:",
        "private-token=",
        "x-api-key:",
        "x-api-key=",
        "access_token=",
        "client_secret=",
        "api_key=",
        "apikey=",
        "password=",
        "secret=",
        "token=",
    ];
    let mut out = input.to_owned();
    let mut cursor = 0usize;
    loop {
        let lower = out.to_ascii_lowercase();
        if cursor >= lower.len() {
            break;
        }
        let next = prefixes
            .iter()
            .filter_map(|p| lower[cursor..].find(p).map(|rel| (cursor + rel, *p)))
            .min_by_key(|(idx, p)| (*idx, std::cmp::Reverse(p.len())));
        let Some((pos, prefix)) = next else {
            break;
        };
        let plen = prefix.len();
        let mut val_start = pos + plen;
        while val_start < out.len() && out.as_bytes()[val_start].is_ascii_whitespace() {
            val_start += 1;
        }
        let mut val_end = val_start;
        while val_end < out.len() {
            let b = out.as_bytes()[val_end];
            if b.is_ascii_whitespace() || matches!(b, b'&' | b';' | b',' | b'"' | b'\'') {
                break;
            }
            val_end += 1;
        }
        // For multi-word Authorization / Proxy-Authorization headers (e.g., "Basic <cred>"
        // or "Bearer <token>"), redact the credential token following the auth scheme as well.
        if matches!(prefix, "authorization:" | "proxy-authorization:") && val_end > val_start {
            let scheme = out[val_start..val_end].to_ascii_lowercase();
            if matches!(
                scheme.as_str(),
                "bearer" | "basic" | "token" | "digest" | "negotiate"
            ) {
                let mut cred_start = val_end;
                while cred_start < out.len() && out.as_bytes()[cred_start].is_ascii_whitespace() {
                    cred_start += 1;
                }
                let mut cred_end = cred_start;
                while cred_end < out.len() {
                    let b = out.as_bytes()[cred_end];
                    if b.is_ascii_whitespace() || matches!(b, b'&' | b';' | b',' | b'"' | b'\'') {
                        break;
                    }
                    cred_end += 1;
                }
                if cred_end > cred_start {
                    val_end = cred_end;
                }
            }
        }
        if val_end > val_start && &out[val_start..val_end] != "[REDACTED]" {
            out.replace_range(val_start..val_end, "[REDACTED]");
            cursor = val_start + "[REDACTED]".len();
        } else {
            cursor = pos + plen;
        }
    }
    out
}

/// Returns `true` if `ch` is a Unicode Bidirectional override or isolate character.
#[must_use]
pub fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// Validates a non-empty identifier (`app_id`, `key_id`, etc.) for length and character safety.
pub fn validate_identifier(value: &str, field_name: &str) -> Result<()> {
    if value.is_empty() {
        return Err(UpdaterError::InvalidManifest(format!(
            "{field_name} must not be empty"
        )));
    }
    if value.len() > MAX_IDENTIFIER_LEN {
        return Err(UpdaterError::InvalidManifest(format!(
            "{field_name} exceeds {MAX_IDENTIFIER_LEN} bytes"
        )));
    }
    if value != value.trim() {
        return Err(UpdaterError::InvalidManifest(format!(
            "{field_name} must not have leading or trailing whitespace"
        )));
    }
    if value.chars().any(|c| c.is_control() || is_bidi_control(c)) {
        return Err(UpdaterError::InvalidManifest(format!(
            "{field_name} contains forbidden control characters"
        )));
    }
    Ok(())
}

/// Rejects any JSON document containing duplicate object keys at any nesting level
/// or exceeding [`MAX_JSON_DEPTH`].
///
/// Uses `serde_json`'s streaming parser so Unicode escapes (e.g., `"\u0061"` vs `"a"`)
/// are normalized before duplicate comparison and no DOM tree is materialized in memory.
pub fn reject_duplicate_json_keys(raw: &[u8]) -> Result<()> {
    let mut deserializer = serde_json::Deserializer::from_slice(raw);
    let seed = DuplicateKeyGuard { depth: 0 };
    seed.deserialize(&mut deserializer)
        .map_err(|e| UpdaterError::InvalidManifest(format!("JSON structure rejected: {e}")))?;
    deserializer
        .end()
        .map_err(|e| UpdaterError::InvalidManifest(format!("trailing JSON data rejected: {e}")))?;
    Ok(())
}

struct DuplicateKeyGuard {
    depth: usize,
}

impl<'de> DeserializeSeed<'de> for DuplicateKeyGuard {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> std::result::Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        if self.depth > MAX_JSON_DEPTH {
            return Err(de::Error::custom(format!(
                "JSON nesting depth exceeds {MAX_JSON_DEPTH}"
            )));
        }
        deserializer.deserialize_any(DuplicateKeyVisitor { depth: self.depth })
    }
}

struct DuplicateKeyVisitor {
    depth: usize,
}

impl<'de> Visitor<'de> for DuplicateKeyVisitor {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("any valid JSON value without duplicate object keys")
    }

    fn visit_bool<E>(self, _v: bool) -> std::result::Result<(), E> {
        Ok(())
    }

    fn visit_i64<E>(self, _v: i64) -> std::result::Result<(), E> {
        Ok(())
    }

    fn visit_u64<E>(self, _v: u64) -> std::result::Result<(), E> {
        Ok(())
    }

    fn visit_f64<E>(self, _v: f64) -> std::result::Result<(), E> {
        Ok(())
    }

    fn visit_str<E>(self, _v: &str) -> std::result::Result<(), E> {
        Ok(())
    }

    fn visit_string<E>(self, _v: String) -> std::result::Result<(), E> {
        Ok(())
    }

    fn visit_unit<E>(self) -> std::result::Result<(), E> {
        Ok(())
    }

    fn visit_seq<A>(self, mut seq: A) -> std::result::Result<(), A::Error>
    where
        A: SeqAccess<'de>,
    {
        let next_depth = self.depth.saturating_add(1);
        while seq
            .next_element_seed(DuplicateKeyGuard { depth: next_depth })?
            .is_some()
        {}
        Ok(())
    }

    fn visit_map<A>(self, mut map: A) -> std::result::Result<(), A::Error>
    where
        A: MapAccess<'de>,
    {
        let next_depth = self.depth.saturating_add(1);
        let mut seen = BTreeSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !seen.insert(key) {
                return Err(de::Error::custom("duplicate JSON object key rejected"));
            }
            map.next_value_seed(DuplicateKeyGuard { depth: next_depth })?;
        }
        Ok(())
    }
}

#[cfg(any(test, feature = "test-insecure-http"))]
fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "::1" | "[::1]" | "localhost")
}

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Validates that `name` is a safe single filename component with no path traversal,
/// control characters, BiDi overrides, Windows illegal characters, or leading `-`.
pub fn sanitize_asset_filename(name: &str) -> Result<String> {
    if name.is_empty() {
        return Err(UpdaterError::UnsafeFilename("filename is empty".to_owned()));
    }
    if name.len() > 255 {
        return Err(UpdaterError::UnsafeFilename(
            "filename exceeds 255 bytes".to_owned(),
        ));
    }
    if name != name.trim() {
        return Err(UpdaterError::UnsafeFilename(
            "filename must not have leading or trailing whitespace".to_owned(),
        ));
    }
    if name.starts_with('-') {
        return Err(UpdaterError::UnsafeFilename(
            "filename must not start with '-'".to_owned(),
        ));
    }
    if name.ends_with('.') {
        return Err(UpdaterError::UnsafeFilename(
            "filename must not end with '.'".to_owned(),
        ));
    }
    if name == "." || name == ".." || name.contains("..") {
        return Err(UpdaterError::UnsafeFilename(
            "filename contains path traversal sequence".to_owned(),
        ));
    }
    if name.contains('/') || name.contains('\\') {
        return Err(UpdaterError::UnsafeFilename(
            "filename must not contain path separators".to_owned(),
        ));
    }
    if name.chars().any(|c| c.is_control() || is_bidi_control(c)) {
        return Err(UpdaterError::UnsafeFilename(
            "filename contains control or bidi override characters".to_owned(),
        ));
    }
    if name
        .chars()
        .any(|c| matches!(c, ':' | '\0' | '<' | '>' | '"' | '|' | '?' | '*'))
    {
        return Err(UpdaterError::UnsafeFilename(
            "filename contains forbidden characters".to_owned(),
        ));
    }

    let stem = name.split('.').next().unwrap_or(name).to_ascii_lowercase();
    if WINDOWS_RESERVED_NAMES.contains(&stem.as_str()) {
        return Err(UpdaterError::UnsafeFilename(format!(
            "filename '{}' uses a reserved device name",
            sanitize_diagnostic_text(name, 64)
        )));
    }

    Ok(name.to_owned())
}

/// Manages trusted Ed25519 public verifying keys with support for key rotation,
/// permanent revocation tombstones (by ID and raw key material), weak-key rejection,
/// and optional key expiration.
#[derive(Debug, Clone, Default)]
pub struct TrustedKeyStore {
    keys: BTreeMap<String, VerifyingKey>,
    expirations: BTreeMap<String, DateTime<Utc>>,
    revoked_ids: BTreeSet<String>,
    revoked_key_bytes: BTreeSet<[u8; 32]>,
}

impl TrustedKeyStore {
    /// Creates an empty trusted key store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds or replaces a trusted public key identified by `key_id`.
    ///
    /// Rejects empty/malformed IDs, weak (small-order) Ed25519 public keys,
    /// and any ID or raw key material that has previously been revoked.
    pub fn add_key(&mut self, key_id: impl Into<String>, key: VerifyingKey) -> Result<()> {
        let id = key_id.into();
        validate_identifier(&id, "signing key_id")
            .map_err(|e| UpdaterError::InvalidConfig(e.to_string()))?;
        if key.is_weak() {
            return Err(UpdaterError::InvalidConfig(
                "Ed25519 public key is weak (small-order subgroup point)".to_owned(),
            ));
        }
        if self.revoked_ids.contains(&id) {
            return Err(UpdaterError::InvalidConfig(format!(
                "signing key_id '{}' has been revoked",
                sanitize_diagnostic_text(&id, 64)
            )));
        }
        let raw = key.to_bytes();
        if self.revoked_key_bytes.contains(&raw) {
            return Err(UpdaterError::InvalidConfig(
                "Ed25519 public key material has been revoked".to_owned(),
            ));
        }
        self.keys.insert(id, key);
        Ok(())
    }

    /// Adds a trusted public key with an explicit UTC expiration timestamp (`not_after`).
    pub fn add_key_with_expiry(
        &mut self,
        key_id: impl Into<String>,
        key: VerifyingKey,
        not_after: DateTime<Utc>,
    ) -> Result<()> {
        let id = key_id.into();
        self.add_key(id.clone(), key)?;
        self.expirations.insert(id, not_after);
        Ok(())
    }

    /// Adds a trusted public key from a 32-byte raw Ed25519 public key.
    pub fn add_key_bytes(&mut self, key_id: impl Into<String>, raw: &[u8; 32]) -> Result<()> {
        let key = VerifyingKey::from_bytes(raw)
            .map_err(|_| UpdaterError::InvalidConfig("invalid Ed25519 public key".to_owned()))?;
        self.add_key(key_id, key)
    }

    /// Adds a trusted public key from a 64-character hex-encoded Ed25519 public key.
    pub fn add_key_hex(&mut self, key_id: impl Into<String>, hex: &str) -> Result<()> {
        let bytes = decode_hex_fixed::<32>(hex).map_err(|_| {
            UpdaterError::InvalidConfig("public key must be 64 lowercase hex characters".to_owned())
        })?;
        self.add_key_bytes(key_id, &bytes)
    }

    /// Permanently revokes a key identifier (and its raw public key bytes if present)
    /// so future manifests signed with it are rejected and the key cannot be re-added.
    ///
    /// Returns `true` if `key_id` was an active trusted key prior to revocation.
    pub fn revoke_key(&mut self, key_id: &str) -> bool {
        self.revoked_ids.insert(key_id.to_owned());
        self.expirations.remove(key_id);
        if let Some(removed) = self.keys.remove(key_id) {
            self.revoked_key_bytes.insert(removed.to_bytes());
            true
        } else {
            false
        }
    }

    /// Returns `true` if `key_id` has been revoked.
    #[must_use]
    pub fn is_revoked(&self, key_id: &str) -> bool {
        self.revoked_ids.contains(key_id)
    }

    /// Returns `true` if the given raw 32-byte Ed25519 public key has been revoked.
    #[must_use]
    pub fn is_key_bytes_revoked(&self, raw: &[u8; 32]) -> bool {
        self.revoked_key_bytes.contains(raw)
    }

    /// Returns the number of revoked key identifiers recorded in tombstones.
    #[must_use]
    pub fn revoked_count(&self) -> usize {
        self.revoked_ids.len()
    }

    /// Returns the configured UTC expiration timestamp for `key_id`, if any.
    #[must_use]
    pub fn key_expiry(&self, key_id: &str) -> Option<DateTime<Utc>> {
        self.expirations.get(key_id).copied()
    }

    /// Looks up a trusted verifying key by identifier without checking expiration.
    #[must_use]
    pub fn get(&self, key_id: &str) -> Option<&VerifyingKey> {
        if self.revoked_ids.contains(key_id) {
            return None;
        }
        self.keys.get(key_id)
    }

    /// Looks up a trusted verifying key at `now`, returning a distinct
    /// [`UpdaterError::UntrustedKey`] reason for revoked, expired, or unknown keys.
    pub fn get_at(&self, key_id: &str, now: DateTime<Utc>) -> Result<&VerifyingKey> {
        let safe_id = sanitize_diagnostic_text(key_id, 64);
        if self.revoked_ids.contains(key_id) {
            return Err(UpdaterError::UntrustedKey(format!(
                "revoked signing key '{safe_id}'"
            )));
        }
        let key = self
            .keys
            .get(key_id)
            .ok_or_else(|| UpdaterError::UntrustedKey(format!("unknown signing key '{safe_id}'")))?;
        if self.revoked_key_bytes.contains(&key.to_bytes()) {
            return Err(UpdaterError::UntrustedKey(format!(
                "revoked signing key material for '{safe_id}'"
            )));
        }
        if let Some(&not_after) = self.expirations.get(key_id)
            && now >= not_after
        {
            return Err(UpdaterError::UntrustedKey(format!(
                "expired signing key '{safe_id}' (expired at {})",
                not_after.to_rfc3339()
            )));
        }
        Ok(key)
    }

    /// Returns the number of currently trusted active keys.
    #[must_use]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Returns `true` if no keys are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

/// Computes the lowercase hex-encoded SHA-256 digest of an in-memory byte slice.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    encode_hex(&digest)
}

/// Streams a regular (non-symlink) file from disk and computes its lowercase hex-encoded SHA-256 digest.
pub async fn compute_file_sha256(path: &Path) -> Result<String> {
    let meta = tokio::fs::symlink_metadata(path)
        .await
        .map_err(|e| UpdaterError::from_io(e, 0))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(UpdaterError::UnsafeFilename(
            "refusing to hash symlink or non-regular file".to_owned(),
        ));
    }

    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|e| UpdaterError::from_io(e, 0))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];

    loop {
        let read = file
            .read(&mut buf)
            .await
            .map_err(|e| UpdaterError::from_io(e, 0))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }

    Ok(encode_hex(&hasher.finalize()))
}

/// Verifies that `actual_hex` matches `expected_hex` using constant-time byte comparison.
///
/// Both strings must be valid 64-character lowercase hexadecimal SHA-256 digests.
pub fn verify_sha256_hex(expected_hex: &str, actual_hex: &str) -> Result<()> {
    let expected = decode_hex_fixed::<32>(expected_hex).map_err(|_| {
        UpdaterError::InvalidManifest("expected SHA-256 must be 64 lowercase hex chars".to_owned())
    })?;
    let actual =
        decode_hex_fixed::<32>(actual_hex).map_err(|_| UpdaterError::ChecksumMismatch {
            expected: expected_hex.to_owned(),
            actual: actual_hex.to_owned(),
        })?;

    if !constant_time_eq(&expected, &actual) {
        return Err(UpdaterError::ChecksumMismatch {
            expected: expected_hex.to_owned(),
            actual: actual_hex.to_owned(),
        });
    }
    Ok(())
}

/// Constant-time slice equality comparison.
#[must_use]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= std::hint::black_box(x ^ y);
    }
    std::hint::black_box(diff) == 0
}

/// Encodes bytes as lowercase hexadecimal.
#[must_use]
pub fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Strictly decodes an exact-length lowercase hexadecimal string into `[u8; N]`.
pub fn decode_hex_fixed<const N: usize>(hex: &str) -> Result<[u8; N]> {
    if hex.len() != N * 2 {
        return Err(UpdaterError::InvalidManifest(format!(
            "expected {} lowercase hex characters, got {}",
            N * 2,
            hex.len()
        )));
    }
    let bytes = hex.as_bytes();
    let mut out = [0u8; N];
    for i in 0..N {
        let hi = decode_lower_nibble(bytes[i * 2])?;
        let lo = decode_lower_nibble(bytes[i * 2 + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Ok(out)
}

fn decode_lower_nibble(b: u8) -> Result<u8> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        _ => Err(UpdaterError::InvalidManifest(
            "expected lowercase hexadecimal character".to_owned(),
        )),
    }
}
