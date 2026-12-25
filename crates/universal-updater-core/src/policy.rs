//! Update policy, release channels, and eligibility decisions.

use std::fmt;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::{Result, UpdaterError};
use crate::version::Version;

/// Minimum allowed interval for automatic periodic background checks (15 minutes).
pub const MIN_CHECK_INTERVAL: Duration = Duration::from_secs(15 * 60);

/// Default maximum downloadable asset size (512 MiB).
pub const DEFAULT_MAX_ASSET_SIZE: u64 = 512 * 1024 * 1024;

/// Default maximum metadata/API response size (4 MiB).
pub const DEFAULT_MAX_METADATA_SIZE: u64 = 4 * 1024 * 1024;

/// Maximum permitted value for [`RetryPolicy::max_retries`].
pub const MAX_RETRIES_LIMIT: u32 = 10;

/// Maximum permitted backoff delay for [`RetryPolicy::max_delay`] (5 minutes).
pub const MAX_RETRY_DELAY: Duration = Duration::from_secs(5 * 60);

/// Maximum permitted clock skew for manifest `published_at` checks (24 hours).
pub const MAX_CLOCK_SKEW: Duration = Duration::from_secs(24 * 60 * 60);

/// Release channel controlling which releases are eligible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReleaseChannel {
    /// Production-ready stable releases only.
    #[default]
    Stable,
    /// Beta/prerelease releases in addition to stable releases.
    /// When a stable release catches up to or exceeds the latest prerelease,
    /// the stable release is preferred.
    Prerelease,
}

impl ReleaseChannel {
    /// Returns the canonical lowercase channel string.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Prerelease => "prerelease",
        }
    }

    /// Returns `true` if prerelease builds are allowed on this channel.
    #[must_use]
    pub fn allows_prerelease(&self) -> bool {
        matches!(self, Self::Prerelease)
    }

    /// Returns `true` if a candidate release on `candidate_channel` is acceptable
    /// when the device is subscribed to `self`.
    #[must_use]
    pub fn accepts(&self, candidate_channel: Self) -> bool {
        match self {
            Self::Stable => candidate_channel == Self::Stable,
            Self::Prerelease => true,
        }
    }
}

impl fmt::Display for ReleaseChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Controls whether update checks run only on explicit request or periodically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateCheckMode {
    /// Check only when the user or host explicitly requests a check.
    Manual,
    /// Eligible for periodic background checks (never auto-installs).
    #[default]
    Automatic,
}

/// Behavior when a network request fails during an update check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkFailurePolicy {
    /// Surface the network error immediately.
    #[default]
    ReturnError,
    /// Fall back to the last cached release metadata if one exists.
    UseCachedRelease,
}

/// Retry configuration with bounded attempts and exponential backoff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetryPolicy {
    /// Maximum number of retry attempts after the initial request (default: 3).
    pub max_retries: u32,
    /// Base delay before the first retry.
    pub initial_delay: Duration,
    /// Upper bound on backoff delay between retries.
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 3,
            initial_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(30),
        }
    }
}

impl RetryPolicy {
    /// Computes the backoff delay for a zero-indexed retry attempt, honoring
    /// an optional server-provided `retry_after` duration capped at `max_delay`.
    #[must_use]
    pub fn delay_for_attempt(&self, attempt: u32, retry_after: Option<Duration>) -> Duration {
        if let Some(server_delay) = retry_after {
            return server_delay.min(self.max_delay);
        }
        let shift = attempt.min(16);
        let multiplier = 1u32.checked_shl(shift).unwrap_or(u32::MAX);
        self.initial_delay
            .saturating_mul(multiplier)
            .min(self.max_delay)
    }
}

/// Configurable update policy governing checks, eligibility, safety, and resilience.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdatePolicy {
    /// Selected release channel (default: [`ReleaseChannel::Stable`]).
    pub channel: ReleaseChannel,
    /// Manual vs automatic update checks.
    pub check_mode: UpdateCheckMode,
    /// Optional periodic check interval. When set, must be at least [`MIN_CHECK_INTERVAL`].
    pub check_interval: Option<Duration>,
    /// Minimum supported version configured by the host application.
    /// Any installed version below this makes updates mandatory.
    pub min_supported_version: Option<Version>,
    /// Whether downgrades below the installed version are allowed (default: `false`).
    pub allow_downgrade: bool,
    /// Whether mandatory updates override user skip/snooze preferences (default: `true`).
    pub enforce_mandatory_updates: bool,
    /// Optional single version skipped by the user.
    pub skipped_version: Option<Version>,
    /// Optional timestamp until which non-mandatory update prompts are snoozed.
    pub snoozed_until: Option<DateTime<Utc>>,
    /// Whether update prompts are muted by the user (mandatory updates still trigger).
    pub prompts_muted: bool,
    /// Behavior on transient network errors during update checks.
    pub on_network_failure: NetworkFailurePolicy,
    /// Behavior when the host indicates the device is offline.
    pub on_offline: NetworkFailurePolicy,
    /// Retry configuration for transient HTTP errors.
    pub retry_policy: RetryPolicy,
    /// Maximum allowed asset download size in bytes.
    pub max_asset_size: u64,
    /// Maximum allowed metadata/JSON response size in bytes.
    pub max_metadata_size: u64,
    /// Per-request HTTP timeout.
    pub request_timeout: Duration,
    /// Overall download idle/read timeout per chunk.
    pub download_read_timeout: Duration,
    /// Allowed clock skew when validating manifest `published_at` timestamps.
    pub max_clock_skew: Duration,
    /// Note: automatic installation is intentionally NOT configurable in the core;
    /// platform adapters must always obtain OS-authorized installation consent.
    pub require_signed_manifest: bool,
}

impl Default for UpdatePolicy {
    fn default() -> Self {
        Self {
            channel: ReleaseChannel::Stable,
            check_mode: UpdateCheckMode::Automatic,
            check_interval: Some(Duration::from_secs(6 * 60 * 60)),
            min_supported_version: None,
            allow_downgrade: false,
            enforce_mandatory_updates: true,
            skipped_version: None,
            snoozed_until: None,
            prompts_muted: false,
            on_network_failure: NetworkFailurePolicy::UseCachedRelease,
            on_offline: NetworkFailurePolicy::UseCachedRelease,
            retry_policy: RetryPolicy::default(),
            max_asset_size: DEFAULT_MAX_ASSET_SIZE,
            max_metadata_size: DEFAULT_MAX_METADATA_SIZE,
            request_timeout: Duration::from_secs(30),
            download_read_timeout: Duration::from_secs(60),
            max_clock_skew: Duration::from_secs(5 * 60),
            require_signed_manifest: true,
        }
    }
}

impl UpdatePolicy {
    /// Validates internal policy invariants.
    pub fn validate(&self) -> Result<()> {
        if let Some(interval) = self.check_interval
            && interval < MIN_CHECK_INTERVAL
        {
            return Err(UpdaterError::InvalidConfig(format!(
                "check_interval must be at least {} seconds",
                MIN_CHECK_INTERVAL.as_secs()
            )));
        }
        if self.max_asset_size == 0 {
            return Err(UpdaterError::InvalidConfig(
                "max_asset_size must be greater than zero".to_owned(),
            ));
        }
        if self.max_metadata_size == 0 {
            return Err(UpdaterError::InvalidConfig(
                "max_metadata_size must be greater than zero".to_owned(),
            ));
        }
        if self.request_timeout.is_zero() {
            return Err(UpdaterError::InvalidConfig(
                "request_timeout must be greater than zero".to_owned(),
            ));
        }
        if self.download_read_timeout.is_zero() {
            return Err(UpdaterError::InvalidConfig(
                "download_read_timeout must be greater than zero".to_owned(),
            ));
        }
        if self.retry_policy.max_retries > MAX_RETRIES_LIMIT {
            return Err(UpdaterError::InvalidConfig(format!(
                "retry_policy.max_retries must not exceed {MAX_RETRIES_LIMIT}"
            )));
        }
        if self.retry_policy.max_delay > MAX_RETRY_DELAY {
            return Err(UpdaterError::InvalidConfig(format!(
                "retry_policy.max_delay must not exceed {} seconds",
                MAX_RETRY_DELAY.as_secs()
            )));
        }
        if self.max_clock_skew > MAX_CLOCK_SKEW {
            return Err(UpdaterError::InvalidConfig(format!(
                "max_clock_skew must not exceed {} seconds",
                MAX_CLOCK_SKEW.as_secs()
            )));
        }
        if chrono::Duration::from_std(self.max_clock_skew).is_err() {
            return Err(UpdaterError::InvalidConfig(
                "max_clock_skew exceeds supported chrono range".to_owned(),
            ));
        }
        Ok(())
    }

    /// Evaluates whether `candidate` version is eligible to update `installed`.
    #[must_use]
    pub fn evaluate_eligibility(
        &self,
        installed: &Version,
        candidate: &Version,
        candidate_is_prerelease: bool,
        candidate_min_supported: Option<&Version>,
        now: DateTime<Utc>,
    ) -> UpdateEligibility {
        let candidate_channel = if candidate_is_prerelease {
            ReleaseChannel::Prerelease
        } else {
            ReleaseChannel::Stable
        };

        if !self.channel.accepts(candidate_channel) {
            return UpdateEligibility::IneligibleChannel;
        }

        if candidate.is_downgrade_from(installed) {
            return if self.allow_downgrade {
                UpdateEligibility::Available { mandatory: false }
            } else {
                UpdateEligibility::RejectedDowngrade
            };
        }

        if candidate == installed {
            return UpdateEligibility::UpToDate;
        }

        let effective_min = match (&self.min_supported_version, candidate_min_supported) {
            (Some(a), Some(b)) => Some(if a >= b { a } else { b }),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };

        let mandatory =
            self.enforce_mandatory_updates && effective_min.is_some_and(|min| installed < min);

        if !mandatory {
            if self.prompts_muted {
                return UpdateEligibility::Muted;
            }
            if let Some(ref skipped) = self.skipped_version
                && skipped == candidate
            {
                return UpdateEligibility::Skipped;
            }
            if let Some(until) = self.snoozed_until
                && now < until
            {
                return UpdateEligibility::Snoozed { until };
            }
        }

        UpdateEligibility::Available { mandatory }
    }
}

/// Outcome of evaluating a candidate release against an [`UpdatePolicy`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum UpdateEligibility {
    /// A newer eligible release is available.
    Available {
        /// `true` when the installed version is below the minimum supported version.
        mandatory: bool,
    },
    /// The installed version is already current.
    UpToDate,
    /// Candidate was rejected because it is older than the installed version.
    RejectedDowngrade,
    /// Candidate belongs to a channel not enabled by policy.
    IneligibleChannel,
    /// Candidate matches the user's skipped version.
    Skipped,
    /// Non-mandatory prompts are snoozed until `until`.
    Snoozed {
        /// Expiration timestamp for the snooze period.
        until: DateTime<Utc>,
    },
    /// Non-mandatory prompts are muted.
    Muted,
}

impl UpdateEligibility {
    /// Returns `true` if the candidate should be offered/downloaded as an update.
    #[must_use]
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available { .. })
    }

    /// Returns `true` if the candidate is a mandatory update.
    #[must_use]
    pub fn is_mandatory(&self) -> bool {
        matches!(self, Self::Available { mandatory: true })
    }
}
