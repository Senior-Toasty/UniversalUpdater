//! Security primitives: URL validation, path sanitization, trusted keys, and SHA-256.

use std::collections::BTreeMap;
use std::path::Path;

use ed25519_dalek::VerifyingKey;
use reqwest::redirect;
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;
use url::Url;

use crate::error::{Result, UpdaterError};

/// Maximum number of HTTP redirects allowed for API and asset downloads.
pub const MAX_REDIRECTS: usize = 5;

/// Policy controlling which remote URLs the updater accepts.
#[derive(Debug, Clone)]
pub struct UrlPolicy {
    https_only: bool,
    max_redirects: usize,
    #[cfg(any(test, feature = "test-insecure-http"))]
    allow_loopback_http: bool,
}

impl Default for UrlPolicy {
    fn default() -> Self {
        Self::strict_https()
    }
}

impl UrlPolicy {
    /// Strict production policy: HTTPS only, no embedded credentials, bounded redirects.
    #[must_use]
    pub fn strict_https() -> Self {
        Self {
            https_only: true,
            max_redirects: MAX_REDIRECTS,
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
            allow_loopback_http: true,
        }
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

    /// Validates a URL string against this policy and returns the parsed [`Url`].
    pub fn validate_url(&self, raw: &str) -> Result<Url> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(UpdaterError::InvalidUrl("URL is empty".to_owned()));
        }
        if trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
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
                "unsupported URL scheme '{scheme}'"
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

/// Returns `true` if both URLs share the exact same scheme, host, and effective port.
#[must_use]
pub fn is_same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str().map(str::to_ascii_lowercase) == b.host_str().map(str::to_ascii_lowercase)
        && a.port_or_known_default() == b.port_or_known_default()
}

/// Returns a safe representation of a URL without query parameters or fragments.
#[must_use]
pub fn redact_url(url: &Url) -> String {
    let mut out = format!(
        "{}://{}",
        url.scheme(),
        url.host_str().unwrap_or("<unknown>")
    );
    if let Some(port) = url.port() {
        out.push(':');
        out.push_str(&port.to_string());
    }
    out.push_str(url.path());
    out
}

#[cfg(any(test, feature = "test-insecure-http"))]
fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "::1" | "[::1]" | "localhost")
}

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Validates that `name` is a safe single filename component with no path traversal.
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
    if name.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(UpdaterError::UnsafeFilename(
            "filename contains control characters".to_owned(),
        ));
    }
    if name.contains(':') || name.contains('\0') {
        return Err(UpdaterError::UnsafeFilename(
            "filename contains forbidden characters".to_owned(),
        ));
    }

    let stem = name.split('.').next().unwrap_or(name).to_ascii_lowercase();
    if WINDOWS_RESERVED_NAMES.contains(&stem.as_str()) {
        return Err(UpdaterError::UnsafeFilename(format!(
            "filename '{name}' uses a reserved device name"
        )));
    }

    Ok(name.to_owned())
}

/// Manages trusted Ed25519 public verifying keys with support for key rotation and revocation.
#[derive(Debug, Clone, Default)]
pub struct TrustedKeyStore {
    keys: BTreeMap<String, VerifyingKey>,
}

impl TrustedKeyStore {
    /// Creates an empty trusted key store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds or replaces a trusted public key identified by `key_id`.
    pub fn add_key(&mut self, key_id: impl Into<String>, key: VerifyingKey) -> Result<()> {
        let id = key_id.into();
        if id.trim().is_empty() {
            return Err(UpdaterError::InvalidConfig(
                "signing key_id must not be empty".to_owned(),
            ));
        }
        self.keys.insert(id, key);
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

    /// Revokes (removes) a key identifier so future manifests signed with it are rejected.
    pub fn revoke_key(&mut self, key_id: &str) -> bool {
        self.keys.remove(key_id).is_some()
    }

    /// Looks up a trusted verifying key by identifier.
    #[must_use]
    pub fn get(&self, key_id: &str) -> Option<&VerifyingKey> {
        self.keys.get(key_id)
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

/// Streams a file from disk and computes its lowercase hex-encoded SHA-256 digest.
pub async fn compute_file_sha256(path: &Path) -> Result<String> {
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
        diff |= x ^ y;
    }
    diff == 0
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
