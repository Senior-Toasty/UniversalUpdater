//! Typed serializable DTOs exchanged between Rust and Swift across the
//! UniFFI / XCFramework boundary.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use universal_updater_core::{
    AntiReplayState, Architecture, CleanupReport, DownloadProgress, ErrorKind, EventEnvelope,
    OrchestratedCheckOutcome, Platform, RecoveryOutcome, ReleaseChannel, UpdateEligibility,
    UpdateState, UpdaterError, VerifiedUpdateArtifact, error_kind_label, sanitize_diagnostic_text,
};

/// Trusted Ed25519 public key pinned by the host Apple application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppleTrustedKey {
    /// Key identifier matching `ManifestPayload::key_id`.
    pub key_id: String,
    /// Hex-encoded 32-byte Ed25519 public key (64 hex characters).
    pub public_key_hex: String,
}

/// Optional GitHub Releases provider configuration.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppleGitHubProviderConfig {
    /// Provider identifier (defaults to `"github"`).
    #[serde(default = "default_github_id")]
    pub id: String,
    /// GitHub repository owner or organization.
    pub owner: String,
    /// GitHub repository name.
    pub repo: String,
    /// Optional API base URL override (defaults to `https://api.github.com`).
    pub api_base_url: Option<String>,
    /// Optional bearer token (never leaked cross-origin to download CDNs).
    pub access_token: Option<String>,
}

impl std::fmt::Debug for AppleGitHubProviderConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppleGitHubProviderConfig")
            .field("id", &self.id)
            .field("owner", &self.owner)
            .field("repo", &self.repo)
            .field("api_base_url", &self.api_base_url)
            .field(
                "access_token",
                &self.access_token.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

fn default_github_id() -> String {
    "github".to_owned()
}

/// Full initialization configuration passed from Swift.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppleUpdaterConfig {
    /// Apple bundle identifier (e.g., `com.example.app`).
    pub app_id: String,
    /// Installed semantic version string (`CFBundleShortVersionString`).
    pub installed_version: String,
    /// Target Apple platform (`ios` for iOS/iPadOS, `macos` for macOS).
    pub platform: Platform,
    /// Target CPU architecture (`"arm64"`, `"x86_64"`, `"universal"`).
    #[serde(default = "default_arch_string")]
    pub architecture: String,
    /// App-private directory for downloads, `.part.meta`, and `.sessions`.
    pub download_dir: String,
    /// Active release channel (`"stable"` or `"prerelease"`).
    #[serde(default)]
    pub channel: ReleaseChannel,
    /// Optional minimum supported version enforced by policy.
    pub min_supported_version: Option<String>,
    /// Allow downgrades (defaults to `false`; keep `false` in production).
    #[serde(default)]
    pub allow_downgrade: bool,
    /// Require Ed25519-signed manifests (defaults to `true`).
    #[serde(default = "default_true")]
    pub require_signed_manifest: bool,
    /// Trusted Ed25519 verifying keys.
    #[serde(default)]
    pub trusted_keys: Vec<AppleTrustedKey>,
    /// Optional GitHub Releases provider configuration.
    pub github_provider: Option<AppleGitHubProviderConfig>,
    /// Optional persisted anti-replay state restored from Keychain.
    pub anti_replay: Option<AntiReplayState>,
    /// Optional maximum concurrent downloads (defaults to 2).
    pub max_concurrent_downloads: Option<usize>,
    /// Optional maximum asset size in bytes.
    pub max_asset_size: Option<u64>,
    /// Optional persisted session TTL in seconds.
    pub session_ttl_seconds: Option<u64>,
    /// Optional bounded event queue capacity.
    pub event_queue_capacity: Option<usize>,
    /// Optional initial free storage bytes reported by Foundation URL resource values.
    pub available_storage_bytes: Option<u64>,
    /// Optional initial offline hint from `NWPathMonitor`.
    #[serde(default)]
    pub is_offline: bool,
    /// Allow loopback HTTP URLs strictly when built with `test-insecure-http`.
    #[serde(default)]
    pub allow_loopback_http_for_tests: bool,
}

fn default_arch_string() -> String {
    "universal".to_owned()
}

fn default_true() -> bool {
    true
}

impl AppleUpdaterConfig {
    /// Normalizes Apple architecture strings into [`Architecture`].
    #[must_use]
    pub fn parsed_architecture(&self) -> Architecture {
        match self.architecture.to_ascii_lowercase().as_str() {
            "arm64" | "arm64e" | "aarch64" => Architecture::Arm64,
            "x86_64" | "amd64" | "x64" => Architecture::X86_64,
            _ => Architecture::Universal,
        }
    }

    /// Normalizes `Other("ipados")` to `Platform::Ios` for asset matching
    /// since iPadOS shares iOS bundle/distribution rules.
    #[must_use]
    pub fn normalized_platform(&self) -> Platform {
        match &self.platform {
            Platform::Other(label) if label.eq_ignore_ascii_case("ipados") => Platform::Ios,
            other => other.clone(),
        }
    }
}

/// Structured error mapped 1:1 from [`UpdaterError`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppleBridgeError {
    /// Stable lowercase classification matching `ErrorKind`.
    pub kind: String,
    /// Sanitized message safe for logs and UI.
    pub message: String,
    /// `true` when retrying may succeed.
    pub retryable: bool,
}

impl AppleBridgeError {
    /// Converts a core [`UpdaterError`] into a wire-safe DTO.
    #[must_use]
    pub fn from_updater_error(err: &UpdaterError) -> Self {
        Self {
            kind: error_kind_label(err.kind()).to_owned(),
            message: sanitize_diagnostic_text(&err.to_string(), 1024),
            retryable: err.is_retryable(),
        }
    }

    /// Creates a validation error DTO.
    #[must_use]
    pub fn validation(message: impl Into<String>) -> Self {
        Self {
            kind: error_kind_label(ErrorKind::Validation).to_owned(),
            message: sanitize_diagnostic_text(&message.into(), 1024),
            retryable: false,
        }
    }
}

/// Uniform JSON envelope used by UniFFI string-boundary calls.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppleEnvelope<T> {
    /// `true` on success, `false` on error.
    pub ok: bool,
    /// Result payload when `ok` is `true`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<T>,
    /// Error payload when `ok` is `false`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<AppleBridgeError>,
}

impl<T: Serialize> AppleEnvelope<T> {
    /// Serializes a success envelope to JSON.
    #[must_use]
    pub fn ok_json(data: T) -> String {
        let env = Self {
            ok: true,
            data: Some(data),
            error: None,
        };
        serde_json::to_string(&env).unwrap_or_else(|_| {
            r#"{"ok":false,"error":{"kind":"validation","message":"failed to serialize response","retryable":false}}"#.to_owned()
        })
    }

    /// Serializes an error envelope to JSON.
    #[must_use]
    pub fn err_json(error: AppleBridgeError) -> String {
        let env = Self {
            ok: false,
            data: None,
            error: Some(error),
        };
        serde_json::to_string(&env).unwrap_or_else(|_| {
            r#"{"ok":false,"error":{"kind":"validation","message":"failed to serialize error","retryable":false}}"#.to_owned()
        })
    }

    /// Converts a `Result<T, AppleBridgeError>` into a JSON envelope.
    #[must_use]
    pub fn from_result(res: Result<T, AppleBridgeError>) -> String {
        match res {
            Ok(data) => Self::ok_json(data),
            Err(err) => Self::err_json(err),
        }
    }
}

/// Summary of an eligible update candidate exposed to Swift.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppleAvailableUpdate {
    /// Session identifier correlating subsequent download and handoff calls.
    pub session_id: String,
    /// Target semantic version string.
    pub version: String,
    /// Release channel.
    pub channel: ReleaseChannel,
    /// True when policy marks this update as mandatory.
    pub mandatory: bool,
    /// True when backed by a cryptographically verified signed manifest.
    pub manifest_verified: bool,
    /// Optional release notes.
    pub release_notes: Option<String>,
    /// Sanitized asset filename.
    pub asset_filename: Option<String>,
    /// Expected asset size in bytes when known.
    pub asset_size: Option<u64>,
    /// True when served from cached fallback metadata.
    pub from_cache: bool,
    /// Current state machine state.
    pub state: UpdateState,
}

impl AppleAvailableUpdate {
    /// Builds an optional DTO from an [`OrchestratedCheckOutcome`].
    #[must_use]
    pub fn from_outcome(outcome: &OrchestratedCheckOutcome) -> Option<Self> {
        let UpdateEligibility::Available { mandatory } = outcome.eligibility else {
            return None;
        };
        if let Some(ref vm) = outcome.verified_manifest {
            let p = vm.payload();
            return Some(Self {
                session_id: outcome.session_id.to_string(),
                version: p.version.to_string(),
                channel: p.channel,
                mandatory,
                manifest_verified: true,
                release_notes: p.release_notes.clone().or_else(|| {
                    outcome
                        .release
                        .as_ref()
                        .and_then(|r| r.release_notes.clone())
                }),
                asset_filename: Some(p.asset_filename.clone()),
                asset_size: Some(p.asset_size),
                from_cache: outcome.from_cache,
                state: outcome.state,
            });
        }
        let rel = outcome.release.as_ref()?;
        Some(Self {
            session_id: outcome.session_id.to_string(),
            version: rel.version.to_string(),
            channel: if rel.is_prerelease {
                ReleaseChannel::Prerelease
            } else {
                ReleaseChannel::Stable
            },
            mandatory,
            manifest_verified: false,
            release_notes: rel.release_notes.clone(),
            asset_filename: rel.selected_asset.as_ref().map(|a| a.name.clone()),
            asset_size: rel.selected_asset.as_ref().map(|a| a.size),
            from_cache: outcome.from_cache,
            state: outcome.state,
        })
    }
}

/// Result returned from update checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppleCheckResult {
    /// Session identifier.
    pub session_id: String,
    /// Resulting update state.
    pub state: UpdateState,
    /// True when an eligible update is available.
    pub update_available: bool,
    /// True when metadata came from cache fallback.
    pub from_cache: bool,
    /// Available update metadata when eligible.
    pub available_update: Option<AppleAvailableUpdate>,
}

/// Download progress snapshot safe for SwiftUI / UIKit presentation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppleDownloadProgress {
    /// Download identifier.
    pub download_id: String,
    /// Bytes written to disk.
    pub bytes_downloaded: u64,
    /// Total expected bytes when known.
    pub total_bytes: Option<u64>,
    /// Percentage strictly `< 100.0` until `Verified`.
    pub percentage: Option<f64>,
    /// Smoothed transfer speed in bytes/second when calculable.
    pub speed_bytes_per_sec: Option<u64>,
    /// ETA seconds when calculable.
    pub eta_seconds: Option<u64>,
    /// Download lifecycle status label.
    pub status: String,
    /// True when resumed from partial data.
    pub resumed: bool,
    /// 1-indexed attempt counter.
    pub attempt: u32,
}

impl From<DownloadProgress> for AppleDownloadProgress {
    fn from(p: DownloadProgress) -> Self {
        let percentage = p.percentage();
        Self {
            download_id: p.download_id.to_string(),
            bytes_downloaded: p.bytes_downloaded,
            total_bytes: p.total_bytes,
            percentage,
            speed_bytes_per_sec: p.speed_bytes_per_sec,
            eta_seconds: p.eta_seconds,
            status: p.status.as_str().to_owned(),
            resumed: p.resumed,
            attempt: p.attempt,
        }
    }
}

/// Verified artifact exposed strictly after SHA-256 and manifest verification pass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppleVerifiedArtifact {
    /// Session that produced and verified this artifact.
    pub session_id: String,
    /// Apple bundle identifier.
    pub app_id: String,
    /// Verified target version.
    pub version: String,
    /// Release channel.
    pub channel: ReleaseChannel,
    /// Sanitized filename.
    pub filename: String,
    /// Verified local filesystem path.
    pub path: String,
    /// Exact verified size in bytes.
    pub size: u64,
    /// Verified lowercase hex SHA-256 digest.
    pub sha256: String,
    /// Manifest anti-replay sequence number.
    pub manifest_sequence: u64,
    /// Mandatory flag.
    pub mandatory: bool,
    /// Optional release notes.
    pub release_notes: Option<String>,
    /// UTC timestamp when verification succeeded.
    pub verified_at: DateTime<Utc>,
}

impl From<VerifiedUpdateArtifact> for AppleVerifiedArtifact {
    fn from(a: VerifiedUpdateArtifact) -> Self {
        Self {
            session_id: a.session_id.to_string(),
            app_id: a.app_id,
            version: a.version.to_string(),
            channel: a.channel,
            filename: a.filename,
            path: a.path.to_string_lossy().to_string(),
            size: a.size,
            sha256: a.sha256,
            manifest_sequence: a.manifest_sequence,
            mandatory: a.mandatory,
            release_notes: a.release_notes,
            verified_at: a.verified_at,
        }
    }
}

/// Outcome for a recovered or discarded persisted session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppleRecoveryOutcome {
    /// Session identifier.
    pub session_id: String,
    /// Restored lifecycle state.
    pub restored_state: UpdateState,
    /// Verified artifact if manifest and on-disk hash both re-verified cleanly.
    pub verified_artifact: Option<AppleVerifiedArtifact>,
    /// True when the session was discarded during recovery.
    pub discarded: bool,
    /// Explanation of the recovery decision.
    pub reason: String,
}

impl From<RecoveryOutcome> for AppleRecoveryOutcome {
    fn from(r: RecoveryOutcome) -> Self {
        Self {
            session_id: r.session_id.to_string(),
            restored_state: r.restored_state,
            verified_artifact: r.verified_artifact.map(AppleVerifiedArtifact::from),
            discarded: r.discarded,
            reason: r.reason,
        }
    }
}

/// Summary of expired and corrupt persisted sessions removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppleCleanupReport {
    /// Number of expired/abandoned sessions removed.
    pub expired_removed: usize,
    /// Number of corrupt session entries removed.
    pub corrupt_removed: usize,
}

impl From<CleanupReport> for AppleCleanupReport {
    fn from(r: CleanupReport) -> Self {
        Self {
            expired_removed: r.expired_removed,
            corrupt_removed: r.corrupt_removed,
        }
    }
}

/// Ordered event envelope forwarded to Swift `AsyncSequence` consumers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppleEventEnvelope {
    /// Strictly increasing sequence number within the updater instance.
    pub sequence: u64,
    /// Correlating session identifier, if any.
    pub session_id: Option<String>,
    /// UTC timestamp when the event was emitted.
    pub timestamp: DateTime<Utc>,
    /// Lifecycle state associated with this event.
    pub state: UpdateState,
    /// Serialized `OrchestratorEvent` JSON payload (tagged with `"type"`).
    pub event_json: String,
}

impl From<EventEnvelope> for AppleEventEnvelope {
    fn from(env: EventEnvelope) -> Self {
        let event_json = serde_json::to_string(&env.event).unwrap_or_else(|_| "{}".to_owned());
        Self {
            sequence: env.sequence,
            session_id: env.session_id.map(|s| s.to_string()),
            timestamp: env.timestamp,
            state: env.state,
            event_json,
        }
    }
}

/// Batch of polled ordered events strictly newer than the requested cursor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplePolledEvents {
    /// Next sequence cursor to pass back on subsequent polls.
    pub next_sequence: u64,
    /// Total events dropped due to bounded ring-buffer eviction.
    pub dropped_count: u64,
    /// Ordered event envelopes.
    pub events: Vec<AppleEventEnvelope>,
}
