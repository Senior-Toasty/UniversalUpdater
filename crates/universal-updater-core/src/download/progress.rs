//! Structured download identifiers, statuses, progress snapshots, and throttling.

use std::fmt;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// Opaque unique identifier for a download operation.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DownloadId(String);

impl DownloadId {
    /// Creates a new [`DownloadId`] from an arbitrary non-empty string.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Generates a deterministic-format unique download identifier derived from
    /// timestamp, filename hash prefix, and a monotonic counter.
    #[must_use]
    pub fn generate(seed: &str, counter: u64) -> Self {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(seed.as_bytes());
        let short = crate::security::encode_hex(&digest[..6]);
        Self(format!("dl-{short}-{counter:04}"))
    }

    /// Returns the identifier as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DownloadId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Lifecycle status of an individual download operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStatus {
    /// Created and waiting to acquire a concurrency slot or start.
    #[default]
    Queued,
    /// Actively transferring bytes over HTTP.
    Downloading,
    /// Paused with partial file and metadata preserved on disk.
    Paused,
    /// Waiting before retrying after a transient failure.
    Retrying,
    /// All bytes written; running integrity verification.
    Verifying,
    /// Completed and passed full SHA-256 verification.
    Verified,
    /// Terminated with an error.
    Failed,
    /// Cancelled by the caller.
    Cancelled,
}

impl DownloadStatus {
    /// Returns the canonical snake_case name of this status.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Downloading => "downloading",
            Self::Paused => "paused",
            Self::Retrying => "retrying",
            Self::Verifying => "verifying",
            Self::Verified => "verified",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    /// Returns `true` for terminal statuses (`Verified`, `Failed`, `Cancelled`).
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Verified | Self::Failed | Self::Cancelled)
    }
}

impl fmt::Display for DownloadStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Snapshot emitted during streaming downloads.
///
/// Percentage is strictly kept below `100.0` until `status == DownloadStatus::Verified`
/// so callers never render a completed download before integrity verification succeeds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadProgress {
    /// Identifier of the download emitting this snapshot.
    pub download_id: DownloadId,
    /// Total bytes written to disk (including any resumed bytes).
    pub bytes_downloaded: u64,
    /// Total expected bytes when known from the manifest or `Content-Length`.
    pub total_bytes: Option<u64>,
    /// Smoothed transfer speed in bytes per second, when calculable.
    pub speed_bytes_per_sec: Option<u64>,
    /// Estimated remaining seconds, when both total size and speed are known.
    pub eta_seconds: Option<u64>,
    /// Current lifecycle status of this download.
    pub status: DownloadStatus,
    /// True when this download resumed from an existing partial file.
    pub resumed: bool,
    /// Current attempt number (1-indexed).
    pub attempt: u32,
}

impl DownloadProgress {
    /// Returns completion percentage in `0.0..=100.0` when `total_bytes` is known.
    ///
    /// Never returns `100.0` before [`DownloadStatus::Verified`].
    #[must_use]
    pub fn percentage(&self) -> Option<f64> {
        let total = self.total_bytes?;
        if self.status == DownloadStatus::Verified {
            return Some(100.0);
        }
        if total == 0 {
            return Some(0.0);
        }
        let raw = (self.bytes_downloaded as f64 / total as f64) * 100.0;
        Some(raw.clamp(0.0, 99.9))
    }
}

/// Tracks rolling transfer throughput and throttles progress callbacks.
#[derive(Debug)]
pub(crate) struct ProgressTracker {
    download_id: DownloadId,
    started_at: Instant,
    last_emit_at: Option<Instant>,
    last_sample_at: Instant,
    last_sample_bytes: u64,
    smoothed_bps: Option<f64>,
    min_interval: Duration,
    min_byte_delta: u64,
    bytes_since_emit: u64,
}

impl ProgressTracker {
    pub(crate) fn new(
        download_id: DownloadId,
        initial_bytes: u64,
        min_interval: Duration,
        min_byte_delta: u64,
    ) -> Self {
        let now = Instant::now();
        Self {
            download_id,
            started_at: now,
            last_emit_at: None,
            last_sample_at: now,
            last_sample_bytes: initial_bytes,
            smoothed_bps: None,
            min_interval,
            min_byte_delta,
            bytes_since_emit: 0,
        }
    }

    pub(crate) fn update_speed(&mut self, current_bytes: u64, now: Instant) {
        let elapsed = now.duration_since(self.last_sample_at);
        if elapsed < Duration::from_millis(50) && current_bytes > self.last_sample_bytes {
            return;
        }
        let delta_bytes = current_bytes.saturating_sub(self.last_sample_bytes);
        let secs = elapsed.as_secs_f64();
        if secs > 0.0 && delta_bytes > 0 {
            let instant_bps = delta_bytes as f64 / secs;
            self.smoothed_bps = Some(match self.smoothed_bps {
                Some(prev) => (prev * 0.65) + (instant_bps * 0.35),
                None => instant_bps,
            });
            self.last_sample_at = now;
            self.last_sample_bytes = current_bytes;
        } else if self.smoothed_bps.is_none() {
            let total_secs = now.duration_since(self.started_at).as_secs_f64();
            if total_secs > 0.0 && current_bytes > 0 {
                self.smoothed_bps = Some(current_bytes as f64 / total_secs);
            }
        }
    }

    pub(crate) fn should_emit(&mut self, delta_bytes: u64, force: bool, now: Instant) -> bool {
        self.bytes_since_emit = self.bytes_since_emit.saturating_add(delta_bytes);
        if force {
            self.last_emit_at = Some(now);
            self.bytes_since_emit = 0;
            return true;
        }
        let interval_ok = self
            .last_emit_at
            .is_none_or(|prev| now.duration_since(prev) >= self.min_interval);
        let bytes_ok = self.min_byte_delta == 0 || self.bytes_since_emit >= self.min_byte_delta;
        if interval_ok || bytes_ok {
            self.last_emit_at = Some(now);
            self.bytes_since_emit = 0;
            return true;
        }
        false
    }

    pub(crate) fn snapshot(
        &self,
        bytes_downloaded: u64,
        total_bytes: Option<u64>,
        status: DownloadStatus,
        resumed: bool,
        attempt: u32,
    ) -> DownloadProgress {
        let speed_bytes_per_sec = self
            .smoothed_bps
            .filter(|bps| bps.is_finite() && *bps >= 0.0)
            .map(|bps| bps.round() as u64);

        let eta_seconds = if status == DownloadStatus::Verified {
            Some(0)
        } else if let (Some(total), Some(bps)) = (total_bytes, self.smoothed_bps) {
            if bps > 0.0 && total >= bytes_downloaded {
                let remaining = (total - bytes_downloaded) as f64;
                Some((remaining / bps).ceil() as u64)
            } else {
                None
            }
        } else {
            None
        };

        DownloadProgress {
            download_id: self.download_id.clone(),
            bytes_downloaded,
            total_bytes,
            speed_bytes_per_sec,
            eta_seconds,
            status,
            resumed,
            attempt,
        }
    }
}
