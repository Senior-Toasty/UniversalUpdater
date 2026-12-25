//! Structured, bounded, ordered event bus for update orchestration.
//!
//! Events carry correlation metadata (`session_id`, monotonic `sequence`, UTC
//! `timestamp`) while avoiding sensitive local filesystem paths and credentials.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::download::{DownloadId, DownloadProgress};
use crate::error::ErrorKind;
use crate::policy::ReleaseChannel;
use crate::state::UpdateState;
use crate::version::Version;

/// Default bounded capacity for the orchestration event broadcast queue.
pub const DEFAULT_EVENT_QUEUE_CAPACITY: usize = 128;

/// Unique opaque identifier correlating every event, download, and persisted record
/// belonging to a single update workflow session.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SessionId(String);

impl SessionId {
    /// Creates a [`SessionId`] from an existing identifier string.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Generates a collision-resistant session ID derived from timestamp, app seed,
    /// and a monotonic counter.
    #[must_use]
    pub fn generate(app_id: &str, counter: u64) -> Self {
        use sha2::{Digest, Sha256};
        let now_nanos = Utc::now().timestamp_nanos_opt().unwrap_or(0);
        let mut hasher = Sha256::new();
        hasher.update(app_id.as_bytes());
        hasher.update(now_nanos.to_be_bytes());
        hasher.update(counter.to_be_bytes());
        let digest = hasher.finalize();
        let prefix = crate::security::encode_hex(&digest[..6]);
        Self(format!("sess-{prefix}-{counter:04}"))
    }

    /// Returns the identifier as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Ordered envelope wrapping every [`OrchestratorEvent`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventEnvelope {
    /// Strictly increasing sequence number within the orchestrator instance.
    pub sequence: u64,
    /// Session identifier correlating related events (`None` for global events if any).
    pub session_id: Option<SessionId>,
    /// UTC timestamp when the event was emitted.
    pub timestamp: DateTime<Utc>,
    /// Active update state immediately associated with this event.
    pub state: UpdateState,
    /// Structured event payload.
    pub event: OrchestratorEvent,
}

/// Structured lifecycle events emitted by [`crate::orchestrator::UpdateOrchestrator`].
///
/// Events intentionally expose only safe identifiers and artifact filenames — never
/// signing secrets, bearer tokens, raw query strings, or full host directory paths.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OrchestratorEvent {
    /// An update check started against a configured provider or raw manifest.
    UpdateCheckStarted {
        /// Provider identifier (or `"manifest"` for offline push manifests).
        provider_id: String,
        /// Active release channel queried.
        channel: ReleaseChannel,
    },
    /// An update check completed (either available, up-to-date, or cache fallback).
    UpdateCheckCompleted {
        /// Provider identifier (or `"manifest"`).
        provider_id: String,
        /// True when an eligible update candidate was found.
        update_available: bool,
        /// True when metadata came from cached fallback rather than live network.
        from_cache: bool,
    },
    /// An eligible update candidate is available for download.
    UpdateAvailable {
        /// Candidate release version.
        version: Version,
        /// Channel of the candidate release.
        channel: ReleaseChannel,
        /// True when the update is mandatory.
        mandatory: bool,
        /// Optional release notes summary.
        release_notes: Option<String>,
        /// True when backed by a verified signed manifest.
        manifest_verified: bool,
    },
    /// No eligible update is available; the installed version is current or ineligible.
    NoUpdateAvailable {
        /// Installed version evaluated.
        installed_version: Version,
        /// Candidate version evaluated, if a release was retrieved.
        checked_version: Option<Version>,
        /// Short machine-readable reason (e.g., `"up_to_date"`, `"skipped"`, `"snoozed"`, `"muted"`).
        reason: String,
    },
    /// A signed update manifest passed signature, freshness, scope, replay, and policy checks.
    ManifestVerified {
        /// Verified target version.
        version: Version,
        /// Release channel in the verified manifest.
        channel: ReleaseChannel,
        /// Anti-replay sequence number.
        manifest_sequence: u64,
        /// Key identifier used to verify the signature.
        key_id: String,
        /// Sanitized asset filename (not a full local path).
        asset_filename: String,
        /// Expected artifact size in bytes.
        asset_size: u64,
    },
    /// Asset download started through the Phase 2 download engine.
    DownloadStarted {
        /// Download identifier.
        download_id: DownloadId,
        /// Sanitized artifact filename.
        asset_filename: String,
        /// Expected byte size when known.
        expected_size: Option<u64>,
        /// True when resuming an existing partial transfer.
        resumed: bool,
    },
    /// Throttled progress snapshot forwarded from the Phase 2 download engine.
    DownloadProgress {
        /// Progress snapshot (never reports `100.0%` prior to `Verified`).
        progress: DownloadProgress,
    },
    /// Download was paused with partial data preserved for resume.
    DownloadPaused {
        /// Download identifier.
        download_id: Option<DownloadId>,
        /// Bytes retained on disk when known.
        bytes_downloaded: Option<u64>,
    },
    /// A paused or interrupted download resumed.
    DownloadResumed {
        /// Download identifier.
        download_id: DownloadId,
        /// Byte offset from which resume was attempted.
        resumed_from_bytes: u64,
    },
    /// Full download stream finished writing and is ready for verification.
    DownloadCompleted {
        /// Download identifier.
        download_id: DownloadId,
        /// Total bytes received.
        size: u64,
        /// True if resumed from a prior partial file.
        resumed: bool,
    },
    /// Post-download integrity verification started.
    VerificationStarted {
        /// Target version being verified.
        version: Version,
        /// Sanitized artifact filename.
        asset_filename: String,
    },
    /// Post-download integrity verification completed successfully.
    VerificationCompleted {
        /// Verified target version.
        version: Version,
        /// Sanitized artifact filename.
        asset_filename: String,
        /// Verified byte size.
        size: u64,
        /// Verified lowercase hex SHA-256 digest.
        sha256: String,
    },
    /// Verified artifact is staged and ready for OS-authorized platform installation handoff.
    UpdateReady {
        /// Verified target version.
        version: Version,
        /// Release channel.
        channel: ReleaseChannel,
        /// Sanitized artifact filename.
        asset_filename: String,
        /// Verified byte size.
        size: u64,
        /// Verified lowercase hex SHA-256 digest.
        sha256: String,
        /// True when the update is mandatory.
        mandatory: bool,
    },
    /// An update operation failed with a classified error.
    UpdateFailed {
        /// Broad error classification.
        kind: String,
        /// Sanitized error message safe for logs and UI display.
        message: String,
        /// True when retrying may succeed.
        retryable: bool,
        /// Stage/state where the failure occurred.
        stage: UpdateState,
    },
    /// An update session was cancelled by the caller.
    UpdateCancelled {
        /// Stage/state active when cancellation took effect.
        stage: UpdateState,
        /// Optional human-readable cancellation reason.
        reason: Option<String>,
    },
}

/// Converts [`ErrorKind`] to a stable lowercase string for serialized events.
#[must_use]
pub fn error_kind_label(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::Validation => "validation",
        ErrorKind::Security => "security",
        ErrorKind::Network => "network",
        ErrorKind::Timeout => "timeout",
        ErrorKind::RateLimit => "rate_limit",
        ErrorKind::Server => "server",
        ErrorKind::Client => "client",
        ErrorKind::NotFound => "not_found",
        ErrorKind::UnexpectedContent => "unexpected_content",
        ErrorKind::Integrity => "integrity",
        ErrorKind::InsufficientStorage => "insufficient_storage",
        ErrorKind::Storage => "storage",
        ErrorKind::Persistence => "persistence",
        ErrorKind::Recovery => "recovery",
        ErrorKind::Concurrency => "concurrency",
        ErrorKind::Paused => "paused",
        ErrorKind::Cancelled => "cancelled",
        ErrorKind::StateTransition => "state_transition",
        ErrorKind::NoCompatibleAsset => "no_compatible_asset",
    }
}

/// Bounded, ordered broadcast event bus with monotonic sequencing.
#[derive(Debug, Clone)]
pub struct EventBus {
    tx: broadcast::Sender<EventEnvelope>,
    sequence: Arc<AtomicU64>,
    capacity: usize,
}

impl EventBus {
    /// Creates a new bounded event bus. Capacity must be at least 1 (clamped safely).
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let bounded = capacity.max(1);
        let (tx, _) = broadcast::channel(bounded);
        Self {
            tx,
            sequence: Arc::new(AtomicU64::new(0)),
            capacity: bounded,
        }
    }

    /// Returns the bounded queue capacity per subscriber.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Returns the current number of active subscribers.
    #[must_use]
    pub fn subscriber_count(&self) -> usize {
        self.tx.receiver_count()
    }

    /// Creates a new independent subscriber handle. Dropping the handle unsubscribes cleanly.
    #[must_use]
    pub fn subscribe(&self) -> EventSubscription {
        EventSubscription {
            rx: self.tx.subscribe(),
            dropped_count: 0,
        }
    }

    /// Publishes an event envelope with the next monotonic sequence number.
    ///
    /// Slow or disconnected subscribers never block the publisher; lagged events
    /// are bounded by `capacity`.
    pub fn emit(
        &self,
        session_id: Option<SessionId>,
        state: UpdateState,
        event: OrchestratorEvent,
    ) -> EventEnvelope {
        let seq = self.sequence.fetch_add(1, Ordering::SeqCst) + 1;
        let envelope = EventEnvelope {
            sequence: seq,
            session_id,
            timestamp: Utc::now(),
            state,
            event,
        };
        let _ = self.tx.send(envelope.clone());
        envelope
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new(DEFAULT_EVENT_QUEUE_CAPACITY)
    }
}

/// Active subscriber to an [`EventBus`].
///
/// Dropping this value immediately releases its subscription slot without leaking
/// background tasks.
pub struct EventSubscription {
    rx: broadcast::Receiver<EventEnvelope>,
    dropped_count: u64,
}

impl EventSubscription {
    /// Awaits the next event envelope, returning `None` when the orchestrator bus closes.
    ///
    /// If the subscriber fell behind the bounded queue capacity, missed event counts
    /// are accumulated in [`Self::dropped_count`] rather than stalling the orchestrator.
    pub async fn recv(&mut self) -> Option<EventEnvelope> {
        loop {
            match self.rx.recv().await {
                Ok(envelope) => return Some(envelope),
                Err(broadcast::error::RecvError::Lagged(skipped)) => {
                    self.dropped_count = self.dropped_count.saturating_add(skipped);
                    tracing::warn!(
                        skipped,
                        total_dropped = self.dropped_count,
                        "update event subscriber lagged behind bounded queue"
                    );
                }
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }

    /// Attempts to receive the next queued event without blocking.
    pub fn try_recv(&mut self) -> Option<EventEnvelope> {
        loop {
            match self.rx.try_recv() {
                Ok(envelope) => return Some(envelope),
                Err(broadcast::error::TryRecvError::Lagged(skipped)) => {
                    self.dropped_count = self.dropped_count.saturating_add(skipped);
                }
                Err(
                    broadcast::error::TryRecvError::Empty | broadcast::error::TryRecvError::Closed,
                ) => return None,
            }
        }
    }

    /// Total number of events skipped for this subscriber due to bounded backpressure.
    #[must_use]
    pub fn dropped_count(&self) -> u64 {
        self.dropped_count
    }

    /// Explicitly cancels and releases this subscription.
    pub fn unsubscribe(self) {
        drop(self);
    }
}
