//! Typed JSON wire protocol exchanged between Kotlin and the Rust JNI bridge.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use universal_updater_core::{
    AntiReplayState, Architecture, CleanupReport, DownloadProgress, ErrorKind,
    OrchestratedCheckOutcome, Platform, RecoveryOutcome, ReleaseChannel, UpdateEligibility,
    UpdateState, UpdaterError, VerifiedUpdateArtifact, error_kind_label, sanitize_diagnostic_text,
};

/// Trusted Ed25519 public key entry supplied by the host Android app.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustedKeyEntryDto {
    /// Key identifier matching `ManifestPayload::key_id`.
    pub key_id: String,
    /// Hex-encoded 32-byte Ed25519 public key (64 hex chars).
    pub public_key_hex: String,
}

/// Optional GitHub Releases provider configuration passed from Kotlin.
#[derive(Clone, Serialize, Deserialize)]
pub struct GitHubProviderConfigDto {
    /// Provider identifier (defaults to `"github"`).
    #[serde(default = "default_github_id")]
    pub id: String,
    /// GitHub repository owner/organization.
    pub owner: String,
    /// GitHub repository name.
    pub repo: String,
    /// Optional API base URL override (defaults to `https://api.github.com`).
    pub api_base_url: Option<String>,
    /// Optional access token (never sent cross-origin to download CDNs).
    pub access_token: Option<String>,
}

impl std::fmt::Debug for GitHubProviderConfigDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitHubProviderConfigDto")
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

/// Full configuration JSON accepted by `nativeCreate`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AndroidInitConfig {
    /// Android application package identifier (e.g., `com.example.app`).
    pub app_id: String,
    /// Installed semantic version string reported by Android `PackageManager`.
    pub installed_version: String,
    /// Target CPU architecture (`"arm64"`, `"armv7"`, `"x86_64"`, `"x86"`, etc.).
    #[serde(default = "default_android_arch")]
    pub architecture: String,
    /// Optional platform override (defaults to `Platform::Android`).
    #[serde(default)]
    pub platform: Option<Platform>,
    /// App-private directory where downloads, `.part.meta`, and `.sessions` are stored.
    pub download_dir: String,
    /// Release channel (`"stable"` or `"prerelease"`).
    #[serde(default)]
    pub channel: ReleaseChannel,
    /// Optional minimum supported version enforced by the host app.
    pub min_supported_version: Option<String>,
    /// Whether downgrades are allowed (defaults to `false`).
    #[serde(default)]
    pub allow_downgrade: bool,
    /// Whether signed manifests are strictly required (defaults to `true`).
    #[serde(default = "default_true")]
    pub require_signed_manifest: bool,
    /// Trusted Ed25519 verifying keys.
    #[serde(default)]
    pub trusted_keys: Vec<TrustedKeyEntryDto>,
    /// Optional GitHub Releases provider configuration.
    pub github_provider: Option<GitHubProviderConfigDto>,
    /// Optional persisted anti-replay state restored from host storage.
    pub anti_replay: Option<AntiReplayState>,
    /// Optional maximum concurrent downloads (defaults to 2).
    pub max_concurrent_downloads: Option<usize>,
    /// Optional maximum asset size in bytes.
    pub max_asset_size: Option<u64>,
    /// Optional session TTL in seconds.
    pub session_ttl_seconds: Option<u64>,
    /// Optional bounded event queue capacity.
    pub event_queue_capacity: Option<usize>,
    /// Optional initial free storage bytes reported by Android `StatFs`.
    pub available_storage_bytes: Option<u64>,
    /// Optional initial offline hint from Android `ConnectivityManager`.
    #[serde(default)]
    pub is_offline: bool,
    /// Allow loopback HTTP only when compiled with the `test-insecure-http` feature.
    #[serde(default)]
    pub allow_loopback_http_for_tests: bool,
}

fn default_android_arch() -> String {
    "arm64".to_owned()
}

fn default_true() -> bool {
    true
}

impl AndroidInitConfig {
    /// Parses the target [`Architecture`] from the Android ABI/arch string.
    pub fn parsed_architecture(&self) -> Architecture {
        match self.architecture.to_ascii_lowercase().as_str() {
            "arm64" | "arm64-v8a" | "aarch64" => Architecture::Arm64,
            "armv7" | "armeabi-v7a" | "arm" => Architecture::Armv7,
            "x86_64" | "amd64" => Architecture::X86_64,
            "x86" | "i686" => Architecture::X86,
            _ => Architecture::Universal,
        }
    }
}

/// Structured error object returned inside [`BridgeResponse`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeErrorDto {
    /// Stable lowercase classification matching `ErrorKind`.
    pub kind: String,
    /// Sanitized message safe for logs and UI.
    pub message: String,
    /// True when retrying may succeed.
    pub retryable: bool,
}

impl BridgeErrorDto {
    /// Converts an [`UpdaterError`] into a wire DTO.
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

/// Uniform JSON envelope returned by every JNI call.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeResponse<T> {
    /// `true` on success, `false` on failure.
    pub ok: bool,
    /// Typed result payload when `ok` is `true`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<T>,
    /// Structured error payload when `ok` is `false`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<BridgeErrorDto>,
}

impl<T: Serialize> BridgeResponse<T> {
    /// Serializes a success envelope to JSON.
    #[must_use]
    pub fn ok_json(data: T) -> String {
        let env = Self {
            ok: true,
            data: Some(data),
            error: None,
        };
        serde_json::to_string(&env)
            .unwrap_or_else(|_| r#"{"ok":false,"error":{"kind":"validation","message":"failed to serialize response","retryable":false}}"#.to_owned())
    }

    /// Serializes an error envelope to JSON.
    #[must_use]
    pub fn err_json(error: BridgeErrorDto) -> String {
        let env = Self {
            ok: false,
            data: None,
            error: Some(error),
        };
        serde_json::to_string(&env)
            .unwrap_or_else(|_| r#"{"ok":false,"error":{"kind":"validation","message":"failed to serialize error","retryable":false}}"#.to_owned())
    }

    /// Serializes a [`universal_updater_core::Result<T>`] into a JSON envelope.
    #[must_use]
    pub fn from_result(res: universal_updater_core::Result<T>) -> String {
        match res {
            Ok(data) => Self::ok_json(data),
            Err(err) => Self::err_json(BridgeErrorDto::from_updater_error(&err)),
        }
    }
}

/// Summary of an available update candidate exposed to Kotlin.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AvailableUpdateDto {
    /// Active session identifier.
    pub session_id: String,
    /// Target version string.
    pub version: String,
    /// Release channel.
    pub channel: ReleaseChannel,
    /// True when policy marks this update as mandatory.
    pub mandatory: bool,
    /// True when backed by a cryptographically verified signed manifest.
    pub manifest_verified: bool,
    /// Optional release notes.
    pub release_notes: Option<String>,
    /// Expected asset filename (sanitized).
    pub asset_filename: Option<String>,
    /// Expected asset size in bytes.
    pub asset_size: Option<u64>,
    /// Whether metadata came from cached fallback.
    pub from_cache: bool,
    /// Current state machine state.
    pub state: UpdateState,
}

impl AvailableUpdateDto {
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

/// Verified artifact DTO handed off to Android's `ApkInstaller`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifiedArtifactDto {
    /// Session that produced and verified this artifact.
    pub session_id: String,
    /// Application package identifier.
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
    /// Manifest anti-replay sequence.
    pub manifest_sequence: u64,
    /// Mandatory flag.
    pub mandatory: bool,
    /// Optional release notes.
    pub release_notes: Option<String>,
    /// UTC timestamp when verification succeeded.
    pub verified_at: DateTime<Utc>,
}

impl From<VerifiedUpdateArtifact> for VerifiedArtifactDto {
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

/// Download progress snapshot DTO.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadProgressDto {
    /// Download identifier.
    pub download_id: String,
    /// Bytes written to disk.
    pub bytes_downloaded: u64,
    /// Total expected bytes when known.
    pub total_bytes: Option<u64>,
    /// Percentage strictly `< 100.0` until `Verified`.
    pub percentage: Option<f64>,
    /// Transfer speed in bytes/second when calculable.
    pub speed_bytes_per_sec: Option<u64>,
    /// ETA seconds when calculable.
    pub eta_seconds: Option<u64>,
    /// Download lifecycle status.
    pub status: String,
    /// True if resumed from partial data.
    pub resumed: bool,
    /// 1-indexed attempt counter.
    pub attempt: u32,
}

impl From<DownloadProgress> for DownloadProgressDto {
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

/// Recovery outcome DTO.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryOutcomeDto {
    /// Recovered or discarded session ID.
    pub session_id: String,
    /// Restored state machine state.
    pub restored_state: UpdateState,
    /// Verified artifact if manifest + on-disk hash both re-verified cleanly.
    pub verified_artifact: Option<VerifiedArtifactDto>,
    /// True when the session was discarded.
    pub discarded: bool,
    /// Explanation of the recovery decision.
    pub reason: String,
}

impl From<RecoveryOutcome> for RecoveryOutcomeDto {
    fn from(r: RecoveryOutcome) -> Self {
        Self {
            session_id: r.session_id.to_string(),
            restored_state: r.restored_state,
            verified_artifact: r.verified_artifact.map(VerifiedArtifactDto::from),
            discarded: r.discarded,
            reason: r.reason,
        }
    }
}

/// Cleanup report DTO.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupReportDto {
    /// Number of expired/abandoned sessions deleted.
    pub expired_removed: usize,
    /// Number of corrupt session entries deleted.
    pub corrupt_removed: usize,
}

impl From<CleanupReport> for CleanupReportDto {
    fn from(r: CleanupReport) -> Self {
        Self {
            expired_removed: r.expired_removed,
            corrupt_removed: r.corrupt_removed,
        }
    }
}

/// Result returned when checking for updates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckResultDto {
    /// Session identifier.
    pub session_id: String,
    /// Resulting update state.
    pub state: UpdateState,
    /// True when an eligible update is available.
    pub update_available: bool,
    /// True when metadata came from cached fallback.
    pub from_cache: bool,
    /// Available update metadata when eligible.
    pub available_update: Option<AvailableUpdateDto>,
}

/// Result returned by `nativePollEvents`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PolledEventsDto {
    /// Next sequence cursor to pass back on subsequent polls.
    pub next_sequence: u64,
    /// Number of events evicted from the bounded buffer before this cursor.
    pub dropped_count: u64,
    /// Ordered event envelopes (serialized directly from `EventEnvelope`).
    pub events: Vec<universal_updater_core::EventEnvelope>,
}
