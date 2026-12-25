//! Error types and classification for desktop platform adapters and handoffs.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use universal_updater_core::{ErrorKind, UpdaterError};

/// Coarse classification for desktop integration errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopErrorKind {
    /// Propagated error from `universal-updater-core`.
    Core,
    /// Invalid desktop adapter configuration or argument.
    Validation,
    /// Unsafe path, traversal, symlink, or containment violation.
    UnsafePath,
    /// Cryptographic, integrity, or OS security policy violation.
    SecurityPolicy,
    /// Handoff attempted without explicit user authorization.
    UserAuthorizationRequired,
    /// Requested capability is unsupported on the active OS or session.
    UnsupportedPlatformFeature,
    /// Background scheduler registration or removal failed.
    Scheduler,
    /// Desktop notification delivery failed.
    Notification,
    /// Package-manager adapter rejected or failed the handoff.
    PackageManager,
    /// Verified artifact handoff was rejected before launch.
    HandoffRejected,
    /// Local filesystem or process I/O error.
    Io,
}

/// Primary error type returned by `universal-updater-desktop`.
#[derive(Debug, Error)]
pub enum DesktopError {
    /// Error returned by the shared Rust update engine core.
    #[error(transparent)]
    Core(#[from] UpdaterError),

    /// Invalid configuration or input parameter.
    #[error("invalid desktop configuration: {0}")]
    Validation(String),

    /// Path failed containment, traversal, or symlink safety verification.
    #[error("unsafe path: {0}")]
    UnsafePath(String),

    /// Operation violated desktop security policy.
    #[error("security policy violation: {0}")]
    SecurityPolicy(String),

    /// Installation handoff requires explicit user authorization.
    #[error("user authorization required before installation handoff: {0}")]
    UserAuthorizationRequired(String),

    /// Feature is not supported on this OS, distribution, or session environment.
    #[error("unsupported platform feature: {0}")]
    UnsupportedPlatformFeature(String),

    /// Background task scheduler failure.
    #[error("scheduler error: {0}")]
    Scheduler(String),

    /// Desktop notification failure.
    #[error("notification error: {0}")]
    Notification(String),

    /// Package-manager adapter failure.
    #[error("package manager error: {0}")]
    PackageManager(String),

    /// Installation handoff rejected prior to OS transfer.
    #[error("handoff rejected: {0}")]
    HandoffRejected(String),

    /// Local filesystem or subprocess I/O failure.
    #[error("desktop I/O error: {0}")]
    Io(String),
}

impl DesktopError {
    /// Returns the coarse [`DesktopErrorKind`] classification.
    #[must_use]
    pub fn kind(&self) -> DesktopErrorKind {
        match self {
            Self::Core(_) => DesktopErrorKind::Core,
            Self::Validation(_) => DesktopErrorKind::Validation,
            Self::UnsafePath(_) => DesktopErrorKind::UnsafePath,
            Self::SecurityPolicy(_) => DesktopErrorKind::SecurityPolicy,
            Self::UserAuthorizationRequired(_) => DesktopErrorKind::UserAuthorizationRequired,
            Self::UnsupportedPlatformFeature(_) => DesktopErrorKind::UnsupportedPlatformFeature,
            Self::Scheduler(_) => DesktopErrorKind::Scheduler,
            Self::Notification(_) => DesktopErrorKind::Notification,
            Self::PackageManager(_) => DesktopErrorKind::PackageManager,
            Self::HandoffRejected(_) => DesktopErrorKind::HandoffRejected,
            Self::Io(_) => DesktopErrorKind::Io,
        }
    }

    /// Returns `true` when retrying the operation may succeed.
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Core(err) => err.is_retryable(),
            Self::Notification(_) | Self::Scheduler(_) => false,
            _ => false,
        }
    }

    /// Returns the underlying core [`ErrorKind`] when wrapping [`UpdaterError`].
    #[must_use]
    pub fn core_kind(&self) -> Option<ErrorKind> {
        match self {
            Self::Core(err) => Some(err.kind()),
            _ => None,
        }
    }
}

/// Convenience result alias for `universal-updater-desktop`.
pub type DesktopResult<T> = std::result::Result<T, DesktopError>;
