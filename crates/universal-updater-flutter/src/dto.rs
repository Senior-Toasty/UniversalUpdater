//! Typed serializable DTOs exchanged between Rust and Dart via
//! `flutter_rust_bridge` (or structured JSON envelopes).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use universal_updater_core::{
    AntiReplayState, Architecture, CleanupReport, DownloadProgress, ErrorKind, EventEnvelope,
    OrchestratedCheckOutcome, Platform, RecoveryOutcome, ReleaseChannel, UpdateEligibility,
    UpdateState, UpdaterError, VerifiedUpdateArtifact, error_kind_label, sanitize_diagnostic_text,
};

/// Trusted Ed25519 public key pinned by the host Flutter application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlutterTrustedKey {
    /// Key identifier matching `ManifestPayload::key_id`.
    pub key_id: String,
    /// Hex-encoded 32-byte Ed25519 public key (64 hex characters).
    pub public_key_hex: String,
}

/// Optional GitHub Releases provider configuration.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlutterGitHubProviderConfig {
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

impl std::fmt::Debug for FlutterGitHubProviderConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FlutterGitHubProviderConfig")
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

/// Complete initialization configuration supplied by Dart.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlutterUpdaterConfig {
    /// Host application identifier (e.g., package name or bundle ID).
    pub app_id: String,
    /// Currently installed semantic version string.
    pub installed_version: String,
    /// Target platform (`"android"`, `"ios"`, `"linux"`, `"macos"`, `"windows"`).
    pub platform: Platform,
    /// Target CPU architecture (`"arm64"`, `"armv7"`, `"x86_64"`, `"x86"`, `"universal"`).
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
    pub trusted_keys: Vec<FlutterTrustedKey>,
    /// Optional GitHub Releases provider configuration.
    pub github_provider: Option<FlutterGitHubProviderConfig>,
    /// Optional persisted anti-replay state restored from secure host storage.
    pub anti_replay: Option<AntiReplayState>,
    /// Optional maximum concurrent downloads (defaults to 2).
    pub max_concurrent_downloads: Option<usize>,
    /// Optional maximum asset size in bytes.
    pub max_asset_size: Option<u64>,
    /// Optional persisted session TTL in seconds.
    pub session_ttl_seconds: Option<u64>,
    /// Optional bounded event queue capacity.
    pub event_queue_capacity: Option<usize>,
    /// Optional initial free storage bytes reported by the platform adapter.
    pub available_storage_bytes: Option<u64>,
    /// Optional initial offline hint from the platform adapter.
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

impl FlutterUpdaterConfig {
    /// Maps an ABI/architecture string to [`Architecture`].
    #[must_use]
    pub fn parsed_architecture(&self) -> Architecture {
        match self.architecture.to_ascii_lowercase().as_str() {
            "arm64" | "arm64-v8a" | "aarch64" => Architecture::Arm64,
            "armv7" | "armeabi-v7a" | "arm" => Architecture::Armv7,
            "x86_64" | "amd64" | "x64" => Architecture::X86_64,
            "x86" | "i686" | "i386" => Architecture::X86,
            _ => Architecture::Universal,
        }
    }
}

/// Structured error mapped 1:1 from [`UpdaterError`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlutterBridgeError {
    /// Stable lowercase classification matching `ErrorKind`.
    pub kind: String,
    /// Sanitized error message safe for logs and UI.
    pub message: String,
    /// `true` when retrying the operation may succeed.
    pub retryable: bool,
}

impl FlutterBridgeError {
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

/// Metadata describing an eligible update candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlutterAvailableUpdate {
    /// Active session ID correlating subsequent download and install events.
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

impl FlutterAvailableUpdate {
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

/// Outcome returned from checking for updates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlutterCheckResult {
    /// Session identifier.
    pub session_id: String,
    /// Resulting update state.
    pub state: UpdateState,
    /// True when an eligible update is available.
    pub update_available: bool,
    /// True when metadata came from cache fallback.
    pub from_cache: bool,
    /// Available update metadata when eligible.
    pub available_update: Option<FlutterAvailableUpdate>,
}

/// Download progress snapshot safe for Flutter UI display.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlutterDownloadProgress {
    /// Download identifier.
    pub download_id: String,
    /// Bytes written to disk.
    pub bytes_downloaded: u64,
    /// Total expected bytes when known.
    pub total_bytes: Option<u64>,
    /// Percentage strictly `< 100.0` until `Verified`.
    pub percentage: Option<f64>,
    /// Smoothed transfer speed in bytes per second when calculable.
    pub speed_bytes_per_sec: Option<u64>,
    /// Estimated remaining seconds when calculable.
    pub eta_seconds: Option<u64>,
    /// Download lifecycle status label.
    pub status: String,
    /// True when resumed from partial data.
    pub resumed: bool,
    /// 1-indexed attempt counter.
    pub attempt: u32,
}

impl From<DownloadProgress> for FlutterDownloadProgress {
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

/// Verified artifact exposed only after full SHA-256 and manifest verification succeed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlutterVerifiedArtifact {
    /// Session that produced and verified this artifact.
    pub session_id: String,
    /// Host application identifier.
    pub app_id: String,
    /// Verified target version.
    pub version: String,
    /// Release channel.
    pub channel: ReleaseChannel,
    /// Sanitized filename.
    pub filename: String,
    /// Verified local filesystem path.
    pub path: String,
    /// Exact verified byte size.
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

impl From<VerifiedUpdateArtifact> for FlutterVerifiedArtifact {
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
pub struct FlutterRecoveryOutcome {
    /// Session identifier.
    pub session_id: String,
    /// Restored lifecycle state.
    pub restored_state: UpdateState,
    /// Verified artifact if manifest and on-disk hash both re-verified cleanly.
    pub verified_artifact: Option<FlutterVerifiedArtifact>,
    /// True when the session was discarded during recovery.
    pub discarded: bool,
    /// Human-readable reason for the recovery decision.
    pub reason: String,
}

impl From<RecoveryOutcome> for FlutterRecoveryOutcome {
    fn from(r: RecoveryOutcome) -> Self {
        Self {
            session_id: r.session_id.to_string(),
            restored_state: r.restored_state,
            verified_artifact: r.verified_artifact.map(FlutterVerifiedArtifact::from),
            discarded: r.discarded,
            reason: r.reason,
        }
    }
}

/// Summary of expired and corrupt persisted sessions removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlutterCleanupReport {
    /// Number of expired or abandoned sessions removed.
    pub expired_removed: usize,
    /// Number of corrupt session entries removed.
    pub corrupt_removed: usize,
}

impl From<CleanupReport> for FlutterCleanupReport {
    fn from(r: CleanupReport) -> Self {
        Self {
            expired_removed: r.expired_removed,
            corrupt_removed: r.corrupt_removed,
        }
    }
}

/// Ordered event envelope streamed or polled by Dart.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlutterEventEnvelope {
    /// Strictly increasing sequence number within the updater instance.
    pub sequence: u64,
    /// Correlating session ID, if associated with a session.
    pub session_id: Option<String>,
    /// UTC timestamp string (RFC 3339).
    pub timestamp: DateTime<Utc>,
    /// Lifecycle state label associated with this event.
    pub state: UpdateState,
    /// Serialized `OrchestratorEvent` JSON payload (tagged with `"type"`).
    pub event_json: String,
}

impl From<EventEnvelope> for FlutterEventEnvelope {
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
pub struct FlutterPolledEvents {
    /// Next sequence cursor to supply on subsequent polls.
    pub next_sequence: u64,
    /// Total events dropped due to bounded ring-buffer eviction.
    pub dropped_count: u64,
    /// Ordered event envelopes.
    pub events: Vec<FlutterEventEnvelope>,
}
