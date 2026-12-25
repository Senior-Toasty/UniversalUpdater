//! Explicit update state machine and public lifecycle events.

use std::fmt;
use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::download::DownloadProgress;
use crate::error::{ErrorKind, Result, UpdaterError};
use crate::version::Version;

/// Explicit lifecycle states for an update operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateState {
    /// No check or download is active.
    #[default]
    Idle,
    /// Querying provider and/or verifying release metadata.
    Checking,
    /// A newer eligible update is available for download.
    UpdateAvailable,
    /// Installed version is already up to date.
    UpToDate,
    /// Streaming asset bytes to temporary storage.
    Downloading,
    /// Download paused while preserving partial data for resume.
    DownloadPaused,
    /// Full asset received in temporary/staged location awaiting verification.
    Downloaded,
    /// Computing and validating SHA-256 and package constraints.
    Verifying,
    /// Asset passed cryptographic verification and is ready for OS-authorized install handoff.
    Verified,
    /// Verified artifact and metadata are staged and ready for the platform adapter to initiate installation.
    ReadyForInstallation,
    /// Platform adapter has started an OS-authorized installation flow.
    InstallationPending,
    /// Platform adapter reported successful completion of installation.
    Completed,
    /// Most recent operation failed with a classified error.
    Failed,
    /// Most recent operation was cancelled by the caller.
    Cancelled,
}

impl UpdateState {
    /// Returns the canonical snake_case name of this state.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Checking => "checking",
            Self::UpdateAvailable => "update_available",
            Self::UpToDate => "up_to_date",
            Self::Downloading => "downloading",
            Self::DownloadPaused => "download_paused",
            Self::Downloaded => "downloaded",
            Self::Verifying => "verifying",
            Self::Verified => "verified",
            Self::ReadyForInstallation => "ready_for_installation",
            Self::InstallationPending => "installation_pending",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    /// Returns `true` if transitioning from `self` to `next` is valid.
    #[must_use]
    pub fn can_transition_to(&self, next: Self) -> bool {
        use UpdateState::{
            Cancelled, Checking, Completed, DownloadPaused, Downloaded, Downloading, Failed, Idle,
            InstallationPending, ReadyForInstallation, UpToDate, UpdateAvailable, Verified,
            Verifying,
        };

        matches!(
            (self, next),
            (Idle, Checking)
                | (Checking, UpdateAvailable | UpToDate | Failed | Cancelled)
                | (UpToDate, Checking | Idle)
                | (
                    UpdateAvailable,
                    Checking | Downloading | Verifying | Cancelled | Failed | Idle
                )
                | (
                    Downloading,
                    DownloadPaused | Downloaded | Verifying | Failed | Cancelled
                )
                | (DownloadPaused, Downloading | Cancelled | Failed | Idle)
                | (Downloaded, Verifying | Failed | Cancelled)
                | (Verifying, Verified | Failed | Cancelled)
                | (
                    Verified,
                    ReadyForInstallation | Checking | Idle | Failed | Cancelled
                )
                | (
                    ReadyForInstallation,
                    InstallationPending | Checking | Idle | Failed | Cancelled
                )
                | (InstallationPending, Completed | Failed | Cancelled)
                | (Completed, Checking | Idle)
                | (Failed, Checking | Downloading | Idle)
                | (Cancelled, Checking | Downloading | Idle)
        )
    }

    /// Lists every valid target state reachable from `self`.
    #[must_use]
    pub fn allowed_next_states(&self) -> &'static [Self] {
        use UpdateState::{
            Cancelled, Checking, Completed, DownloadPaused, Downloaded, Downloading, Failed, Idle,
            InstallationPending, ReadyForInstallation, UpToDate, UpdateAvailable, Verified,
            Verifying,
        };

        match self {
            Self::Idle => &[Checking],
            Self::Checking => &[UpdateAvailable, UpToDate, Failed, Cancelled],
            Self::UpToDate => &[Checking, Idle],
            Self::UpdateAvailable => &[Checking, Downloading, Verifying, Cancelled, Failed, Idle],
            Self::Downloading => &[DownloadPaused, Downloaded, Verifying, Failed, Cancelled],
            Self::DownloadPaused => &[Downloading, Cancelled, Failed, Idle],
            Self::Downloaded => &[Verifying, Failed, Cancelled],
            Self::Verifying => &[Verified, Failed, Cancelled],
            Self::Verified => &[ReadyForInstallation, Checking, Idle, Failed, Cancelled],
            Self::ReadyForInstallation => &[InstallationPending, Checking, Idle, Failed, Cancelled],
            Self::InstallationPending => &[Completed, Failed, Cancelled],
            Self::Completed => &[Checking, Idle],
            Self::Failed => &[Checking, Downloading, Idle],
            Self::Cancelled => &[Checking, Downloading, Idle],
        }
    }

    /// Returns `true` if this state represents an active in-flight operation.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Downloading | Self::Verifying)
    }

    /// Returns `true` if this state is a terminal outcome for a single update session.
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::UpToDate | Self::Completed | Self::Failed | Self::Cancelled
        )
    }
}

impl fmt::Display for UpdateState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Event emitted to subscribers as the update lifecycle advances.
#[derive(Debug, Clone)]
pub enum UpdateEvent {
    /// Emitted whenever the state machine performs a valid transition.
    StateChanged {
        /// Previous state.
        from: UpdateState,
        /// New active state.
        to: UpdateState,
        /// Timestamp of transition.
        timestamp: DateTime<Utc>,
    },
    /// Emitted when an eligible update candidate is identified.
    UpdateDetected {
        /// Version of the available release.
        version: Version,
        /// True when the update is mandatory.
        mandatory: bool,
        /// Optional release notes.
        release_notes: Option<String>,
    },
    /// Emitted periodically while streaming an asset download.
    DownloadProgress(DownloadProgress),
    /// Emitted once an asset finishes cryptographic verification.
    AssetVerified {
        /// Final path on disk.
        path: PathBuf,
        /// Verified SHA-256 hex digest.
        sha256: String,
        /// Verified file size in bytes.
        size: u64,
    },
    /// Emitted when an operation fails.
    Error {
        /// Broad error classification.
        kind: ErrorKind,
        /// Safe, user/adapter-facing error message.
        message: String,
        /// Whether retrying may succeed.
        retryable: bool,
    },
}

/// Enforces valid transitions between [`UpdateState`] values.
#[derive(Debug, Clone)]
pub struct UpdateStateMachine {
    state: UpdateState,
    last_error: Option<(ErrorKind, String)>,
    transition_count: u64,
}

impl Default for UpdateStateMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl UpdateStateMachine {
    /// Initializes a new state machine in [`UpdateState::Idle`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: UpdateState::Idle,
            last_error: None,
            transition_count: 0,
        }
    }

    /// Returns the current [`UpdateState`].
    #[must_use]
    pub fn current(&self) -> UpdateState {
        self.state
    }

    /// Returns the most recent classified error, if currently in or recovering from failure.
    #[must_use]
    pub fn last_error(&self) -> Option<(ErrorKind, &str)> {
        self.last_error.as_ref().map(|(k, m)| (*k, m.as_str()))
    }

    /// Returns the total number of successful state transitions.
    #[must_use]
    pub fn transition_count(&self) -> u64 {
        self.transition_count
    }

    /// Attempts to transition to `next`, returning an error on impossible transitions.
    pub fn transition(&mut self, next: UpdateState) -> Result<UpdateEvent> {
        if !self.state.can_transition_to(next) {
            return Err(UpdaterError::InvalidStateTransition {
                from: self.state.to_string(),
                to: next.to_string(),
            });
        }
        let from = self.state;
        self.state = next;
        self.transition_count = self.transition_count.saturating_add(1);
        if next != UpdateState::Failed {
            self.last_error = None;
        }
        Ok(UpdateEvent::StateChanged {
            from,
            to: next,
            timestamp: Utc::now(),
        })
    }

    /// Transitions into [`UpdateState::Failed`] while capturing a sanitized error summary.
    pub fn fail(&mut self, err: &UpdaterError) -> Result<UpdateEvent> {
        let event = self.transition(UpdateState::Failed)?;
        self.last_error = Some((err.kind(), err.to_string()));
        Ok(event)
    }

    /// Resets the machine back to [`UpdateState::Idle`] when allowed by the transition matrix.
    pub fn reset(&mut self) -> Result<UpdateEvent> {
        self.transition(UpdateState::Idle)
    }

    /// Restores the state machine to a validated persisted state after recovery.
    ///
    /// Note: callers MUST never restore [`UpdateState::Verified`],
    /// [`UpdateState::ReadyForInstallation`], or [`UpdateState::InstallationPending`]
    /// without independently re-verifying the manifest and artifact integrity first.
    pub fn restore(&mut self, state: UpdateState, last_error: Option<(ErrorKind, String)>) {
        self.state = state;
        self.last_error = if state == UpdateState::Failed {
            last_error
        } else {
            None
        };
    }
}
