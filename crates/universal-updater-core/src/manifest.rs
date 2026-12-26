//! Versioned signed update manifest with deterministic Ed25519 verification.
//!
//! Signature verification uses a length-prefixed, domain-separated canonical
//! binary encoding of [`ManifestPayload`] rather than JSON text, avoiding all
//! ambiguity from key ordering, whitespace, or escaping.
//!
//! The signature and signing key identifier are always verified against a
//! [`TrustedKeyStore`] **before** any manifest field is trusted for decisions,
//! downloads, or anti-replay state updates.

use chrono::{DateTime, Utc};
use ed25519_dalek::Signature;
use serde::{Deserialize, Serialize};

use crate::error::{Result, UpdaterError};
use crate::platform::{Architecture, Platform, PlatformTarget};
use crate::policy::{ReleaseChannel, UpdatePolicy};
use crate::security::{
    TrustedKeyStore, UrlPolicy, decode_hex_fixed, is_bidi_control, reject_duplicate_json_keys,
    sanitize_asset_filename, sanitize_diagnostic_text, validate_identifier,
};
use crate::version::Version;

/// Current supported manifest schema version.
pub const MANIFEST_SCHEMA_VERSION: u32 = 1;

/// Maximum length in bytes allowed for optional signed `release_notes`.
pub const MAX_RELEASE_NOTES_LEN: usize = 64 * 1024;

/// Domain-separation prefix included at the start of every canonical signing payload.
const SIGNING_DOMAIN_SEPARATOR: &[u8] = b"UNIVERSALUPDATER-MANIFEST-V1\0";

/// Signed payload describing a single platform/architecture release artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestPayload {
    /// Manifest format version (must equal [`MANIFEST_SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// Application identifier (e.g., `com.example.app`).
    pub app_id: String,
    /// Strict semantic release version.
    pub version: Version,
    /// Release channel for this artifact.
    pub channel: ReleaseChannel,
    /// Optional minimum supported version; older installed versions must update.
    pub min_supported_version: Option<Version>,
    /// Monotonically increasing anti-replay sequence number.
    pub sequence: u64,
    /// Target platform.
    pub platform: Platform,
    /// Target CPU architecture.
    pub architecture: Architecture,
    /// Safe single filename for the downloadable asset.
    pub asset_filename: String,
    /// HTTPS download URL for the asset.
    pub asset_url: String,
    /// Exact expected byte size of the asset.
    pub asset_size: u64,
    /// Expected lowercase hex SHA-256 digest of the asset (64 hex chars).
    pub sha256: String,
    /// Publication timestamp (RFC 3339 / UTC).
    pub published_at: DateTime<Utc>,
    /// Expiration timestamp (RFC 3339 / UTC). Must be strictly after `published_at`.
    pub expires_at: DateTime<Utc>,
    /// Trusted signing key identifier used to produce the signature.
    pub key_id: String,
    /// Optional signed release notes / changelog text.
    #[serde(default)]
    pub release_notes: Option<String>,
}

impl ManifestPayload {
    /// Produces the deterministic, domain-separated binary bytes that are signed
    /// and verified with Ed25519.
    ///
    /// Every field is encoded in a fixed order with explicit big-endian lengths
    /// and option presence tags so serialization is unambiguous across languages.
    #[must_use]
    pub fn canonical_signing_bytes(&self) -> Vec<u8> {
        let initial_cap =
            512usize.saturating_add(self.release_notes.as_ref().map_or(0, String::len));
        let mut buf = Vec::with_capacity(initial_cap);
        buf.extend_from_slice(SIGNING_DOMAIN_SEPARATOR);
        put_u32(&mut buf, self.schema_version);
        put_str(&mut buf, &self.app_id);
        put_str(&mut buf, &self.version.to_string());
        put_str(&mut buf, self.channel.as_str());
        put_opt_str(
            &mut buf,
            self.min_supported_version
                .as_ref()
                .map(ToString::to_string)
                .as_deref(),
        );
        put_u64(&mut buf, self.sequence);
        put_str(&mut buf, self.platform.as_str());
        put_str(&mut buf, self.architecture.as_str());
        put_str(&mut buf, &self.asset_filename);
        put_str(&mut buf, &self.asset_url);
        put_u64(&mut buf, self.asset_size);
        put_str(&mut buf, &self.sha256);
        put_i64(&mut buf, self.published_at.timestamp());
        put_u32(&mut buf, self.published_at.timestamp_subsec_nanos());
        put_i64(&mut buf, self.expires_at.timestamp());
        put_u32(&mut buf, self.expires_at.timestamp_subsec_nanos());
        put_str(&mut buf, &self.key_id);
        put_opt_str(&mut buf, self.release_notes.as_deref());
        buf
    }
}

fn put_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn put_u64(buf: &mut Vec<u8>, v: u64) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn put_i64(buf: &mut Vec<u8>, v: i64) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn put_str(buf: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    put_u64(buf, bytes.len() as u64);
    buf.extend_from_slice(bytes);
}

fn put_opt_str(buf: &mut Vec<u8>, s: Option<&str>) {
    match s {
        Some(value) => {
            buf.push(1);
            put_str(buf, value);
        }
        None => buf.push(0),
    }
}

/// Wire envelope for a signed JSON update manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedManifest {
    /// Manifest payload covered by the signature.
    pub payload: ManifestPayload,
    /// Lowercase hex-encoded 64-byte Ed25519 signature (128 hex characters).
    pub signature: String,
}

impl SignedManifest {
    /// Parses a signed manifest from JSON bytes while enforcing a maximum payload size
    /// and rejecting duplicate object keys at any nesting level.
    pub fn from_json_bounded(raw: &[u8], max_bytes: u64) -> Result<Self> {
        if raw.len() as u64 > max_bytes {
            return Err(UpdaterError::SizeLimitExceeded {
                actual: raw.len() as u64,
                limit: max_bytes,
            });
        }
        reject_duplicate_json_keys(raw)?;
        serde_json::from_slice(raw)
            .map_err(|e| UpdaterError::InvalidManifest(format!("JSON parse error: {e}")))
    }

    /// Signs a [`ManifestPayload`] using an Ed25519 private signing key.
    ///
    /// Available only for tests or release tooling (`signing` feature). Never
    /// embed private signing keys in client applications.
    #[cfg(any(test, feature = "signing"))]
    #[must_use]
    pub fn sign(payload: ManifestPayload, signing_key: &ed25519_dalek::SigningKey) -> Self {
        use ed25519_dalek::Signer;
        let canonical = payload.canonical_signing_bytes();
        let sig = signing_key.sign(&canonical);
        let signature = crate::security::encode_hex(&sig.to_bytes());
        Self { payload, signature }
    }
}

/// Persistent anti-replay state recorded after each verified manifest.
///
/// Host platform adapters must persist this structure in tamper-resistant local
/// storage and supply it on subsequent checks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AntiReplayState {
    /// Highest verified manifest sequence number seen so far.
    pub last_verified_sequence: u64,
    /// Release version associated with `last_verified_sequence`.
    pub last_verified_version: Option<Version>,
    /// Asset SHA-256 associated with `last_verified_sequence`.
    pub last_verified_sha256: Option<String>,
}

impl AntiReplayState {
    /// Creates a fresh empty anti-replay state (first run).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a newly verified manifest, advancing the monotonic watermark.
    pub fn record(&mut self, manifest: &VerifiedManifest) {
        let payload = manifest.payload();
        if payload.sequence >= self.last_verified_sequence {
            self.last_verified_sequence = payload.sequence;
            self.last_verified_version = Some(payload.version.clone());
            self.last_verified_sha256 = Some(payload.sha256.clone());
        }
    }
}

/// Scope expectations supplied by the caller when verifying a manifest.
#[derive(Debug, Clone)]
pub struct ManifestExpectation<'a> {
    /// Expected application identifier.
    pub app_id: &'a str,
    /// Installed version currently running on the device.
    pub installed_version: &'a Version,
    /// Device platform and CPU architecture.
    pub target: &'a PlatformTarget,
    /// Active update policy.
    pub policy: &'a UpdatePolicy,
}

/// Proof-carrying wrapper around a manifest that has passed signature verification
/// and all policy, expiration, replay, scope, URL, and filename checks.
///
/// The inner payload cannot be constructed directly outside this module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedManifest {
    payload: ManifestPayload,
}

impl VerifiedManifest {
    /// Returns a reference to the verified [`ManifestPayload`].
    #[must_use]
    pub fn payload(&self) -> &ManifestPayload {
        &self.payload
    }
}

/// Verifies raw manifest JSON bytes end-to-end.
///
/// Verification order:
/// 1. Bounded size & JSON deserialization.
/// 2. Trusted key lookup and strict Ed25519 signature verification **first**.
/// 3. Schema version, non-empty identifiers, expiration, and future clock skew.
/// 4. Application ID, platform, architecture, and channel scope matching.
/// 5. Filename sanitization, URL policy validation, size limit, and SHA-256 format.
/// 6. Minimum supported version invariant (`min_supported <= version`).
/// 7. Anti-replay sequence validation.
/// 8. Downgrade protection (unless explicitly allowed by policy).
pub fn verify_manifest_json(
    raw_json: &[u8],
    key_store: &TrustedKeyStore,
    expectation: &ManifestExpectation<'_>,
    anti_replay: &AntiReplayState,
    url_policy: &UrlPolicy,
    now: DateTime<Utc>,
) -> Result<VerifiedManifest> {
    let manifest =
        SignedManifest::from_json_bounded(raw_json, expectation.policy.max_metadata_size)?;
    verify_manifest(
        &manifest,
        key_store,
        expectation,
        anti_replay,
        url_policy,
        now,
    )
}

/// Verifies a parsed [`SignedManifest`] end-to-end.
pub fn verify_manifest(
    manifest: &SignedManifest,
    key_store: &TrustedKeyStore,
    expectation: &ManifestExpectation<'_>,
    anti_replay: &AntiReplayState,
    url_policy: &UrlPolicy,
    now: DateTime<Utc>,
) -> Result<VerifiedManifest> {
    let payload = &manifest.payload;

    // Step 1: Verify signing key trust (revocation + expiry) and strict Ed25519 signature
    // BEFORE trusting any content.
    let verifying_key = key_store.get_at(&payload.key_id, now)?;

    let sig_bytes =
        decode_hex_fixed::<64>(&manifest.signature).map_err(|_| UpdaterError::InvalidSignature)?;
    let signature = Signature::from_bytes(&sig_bytes);
    let canonical = payload.canonical_signing_bytes();

    verifying_key
        .verify_strict(&canonical, &signature)
        .map_err(|_| UpdaterError::InvalidSignature)?;

    // Step 2: Schema and structural invariants.
    if payload.schema_version != MANIFEST_SCHEMA_VERSION {
        return Err(UpdaterError::InvalidManifest(format!(
            "unsupported schema_version {} (expected {MANIFEST_SCHEMA_VERSION})",
            payload.schema_version
        )));
    }
    validate_identifier(&payload.key_id, "key_id")?;
    validate_identifier(&payload.app_id, "app_id")?;
    if let Some(ref notes) = payload.release_notes {
        if notes.len() > MAX_RELEASE_NOTES_LEN {
            return Err(UpdaterError::InvalidManifest(format!(
                "release_notes exceeds {MAX_RELEASE_NOTES_LEN} bytes"
            )));
        }
        if notes
            .chars()
            .any(|c| (c.is_control() && !matches!(c, '\n' | '\r' | '\t')) || is_bidi_control(c))
        {
            return Err(UpdaterError::InvalidManifest(
                "release_notes contains forbidden control or bidi override characters".to_owned(),
            ));
        }
    }
    if payload.expires_at <= payload.published_at {
        return Err(UpdaterError::InvalidManifest(
            "expires_at must be strictly after published_at".to_owned(),
        ));
    }

    // Step 3: Freshness checks (expiry and unreasonable future timestamps).
    if now >= payload.expires_at {
        return Err(UpdaterError::ManifestExpired {
            expires_at: payload.expires_at.to_rfc3339(),
        });
    }
    let skew = chrono::Duration::from_std(expectation.policy.max_clock_skew).map_err(|_| {
        UpdaterError::InvalidConfig("max_clock_skew exceeds supported range".to_owned())
    })?;
    let max_published_at = now.checked_add_signed(skew).ok_or_else(|| {
        UpdaterError::InvalidConfig("max_clock_skew overflows UTC range".to_owned())
    })?;
    if payload.published_at > max_published_at {
        return Err(UpdaterError::ManifestNotYetValid {
            published_at: payload.published_at.to_rfc3339(),
        });
    }

    // Step 4: Scope checks (app, platform, architecture, channel).
    if payload.app_id != expectation.app_id {
        return Err(UpdaterError::ManifestScopeMismatch(format!(
            "app_id '{}' does not match expected '{}'",
            sanitize_diagnostic_text(&payload.app_id, 128),
            sanitize_diagnostic_text(expectation.app_id, 128)
        )));
    }
    if payload.platform != expectation.target.platform {
        return Err(UpdaterError::ManifestScopeMismatch(format!(
            "platform '{}' does not match device '{}'",
            payload.platform, expectation.target.platform
        )));
    }
    if !expectation
        .target
        .architecture
        .is_compatible_with(&payload.architecture)
    {
        return Err(UpdaterError::ManifestScopeMismatch(format!(
            "architecture '{}' is incompatible with device '{}'",
            payload.architecture, expectation.target.architecture
        )));
    }
    if !expectation.policy.channel.accepts(payload.channel) {
        return Err(UpdaterError::ManifestScopeMismatch(format!(
            "channel '{}' is not accepted by policy channel '{}'",
            payload.channel, expectation.policy.channel
        )));
    }

    // Step 5: Artifact safety checks (filename, URL, size, SHA-256 format).
    sanitize_asset_filename(&payload.asset_filename)?;
    url_policy.validate_url(&payload.asset_url)?;

    if payload.asset_size == 0 {
        return Err(UpdaterError::InvalidManifest(
            "asset_size must be greater than zero".to_owned(),
        ));
    }
    if payload.asset_size > expectation.policy.max_asset_size {
        return Err(UpdaterError::SizeLimitExceeded {
            actual: payload.asset_size,
            limit: expectation.policy.max_asset_size,
        });
    }
    decode_hex_fixed::<32>(&payload.sha256).map_err(|_| {
        UpdaterError::InvalidManifest("sha256 must be 64 lowercase hexadecimal chars".to_owned())
    })?;

    if let Some(ref min_ver) = payload.min_supported_version
        && min_ver > &payload.version
    {
        return Err(UpdaterError::InvalidManifest(
            "min_supported_version must not exceed manifest version".to_owned(),
        ));
    }

    // Step 6: Anti-replay validation.
    if payload.sequence == 0 {
        return Err(UpdaterError::InvalidManifest(
            "sequence must be greater than zero".to_owned(),
        ));
    }
    if payload.sequence < anti_replay.last_verified_sequence {
        return Err(UpdaterError::ReplayDetected(format!(
            "sequence {} is older than last verified {}",
            payload.sequence, anti_replay.last_verified_sequence
        )));
    }
    if payload.sequence == anti_replay.last_verified_sequence {
        // Re-evaluating the exact same verified manifest is idempotent;
        // substituting different metadata or having incomplete anti-replay state
        // when sequence > 0 fails closed.
        let version_matches = anti_replay
            .last_verified_version
            .as_ref()
            .is_some_and(|v| v == &payload.version);
        let hash_matches = anti_replay
            .last_verified_sha256
            .as_ref()
            .is_some_and(|h| h == &payload.sha256);
        if !version_matches || !hash_matches {
            return Err(UpdaterError::ReplayDetected(format!(
                "sequence {} reused with modified or unverifiable release metadata",
                payload.sequence
            )));
        }
    }

    // Step 7: Downgrade protection.
    if payload
        .version
        .is_downgrade_from(expectation.installed_version)
        && !expectation.policy.allow_downgrade
    {
        return Err(UpdaterError::DowngradeRejected {
            current: expectation.installed_version.to_string(),
            candidate: payload.version.to_string(),
        });
    }

    Ok(VerifiedManifest {
        payload: payload.clone(),
    })
}
