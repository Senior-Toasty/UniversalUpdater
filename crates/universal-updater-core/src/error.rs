//! Error types and classification for the UniversalUpdater core engine.

use std::time::Duration;

use thiserror::Error;

/// Broad classification of updater errors for retry and UI handling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// Invalid input, configuration, version, or manifest structure.
    Validation,
    /// Cryptographic verification, URL policy, path traversal, or replay/downgrade failure.
    Security,
    /// Transient network transport failure.
    Network,
    /// Request or operation timed out.
    Timeout,
    /// Remote provider enforced a rate limit.
    RateLimit,
    /// Remote provider returned a 5xx server error.
    Server,
    /// Remote provider returned a non-retryable 4xx client error.
    Client,
    /// Requested release or asset does not exist.
    NotFound,
    /// Expected a binary asset but received an HTML/error page.
    UnexpectedContent,
    /// Downloaded data failed integrity or length verification.
    Integrity,
    /// Insufficient storage space on target filesystem.
    InsufficientStorage,
    /// Local filesystem I/O failure.
    Storage,
    /// Durable session persistence failure.
    Persistence,
    /// Interrupted session recovery failure.
    Recovery,
    /// Conflicting concurrent update operation rejected.
    Concurrency,
    /// Operation was paused with partial data preserved for resume.
    Paused,
    /// Operation was cancelled by the caller.
    Cancelled,
    /// Illegal update state machine transition.
    StateTransition,
    /// No eligible asset found for the target platform/architecture.
    NoCompatibleAsset,
}

/// Primary error type returned by all operations in `universal-updater-core`.
///
/// Error messages intentionally omit authentication tokens, raw query strings,
/// and secret headers so they are safe to surface in logs and platform adapters.
#[derive(Debug, Error)]
pub enum UpdaterError {
    /// Semantic version string failed strict parsing.
    #[error("invalid version: {0}")]
    InvalidVersion(String),

    /// Configuration provided by the caller is invalid.
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    /// URL failed HTTPS or safety policy validation.
    #[error("invalid or disallowed URL: {0}")]
    InvalidUrl(String),

    /// Asset filename failed path traversal / safety validation.
    #[error("unsafe asset filename: {0}")]
    UnsafeFilename(String),

    /// Redirect exceeded limits or violated security rules.
    #[error("redirect rejected: {0}")]
    InvalidRedirect(String),

    /// Signed manifest was malformed or violated schema constraints.
    #[error("invalid manifest: {0}")]
    InvalidManifest(String),

    /// Manifest signing key identifier is not trusted or was revoked.
    #[error("untrusted signing key id: {0}")]
    UntrustedKey(String),

    /// Ed25519 signature verification failed.
    #[error("manifest signature verification failed")]
    InvalidSignature,

    /// Manifest expiration timestamp has passed.
    #[error("manifest expired at {expires_at}")]
    ManifestExpired {
        /// RFC 3339 expiration timestamp.
        expires_at: String,
    },

    /// Manifest appears to be dated unreasonably far in the future.
    #[error("manifest publication time is too far in the future: {published_at}")]
    ManifestNotYetValid {
        /// RFC 3339 publication timestamp.
        published_at: String,
    },

    /// Manifest sequence number or identity indicates a replay or rollback.
    #[error("manifest replay rejected: {0}")]
    ReplayDetected(String),

    /// Candidate version is older than the installed version and downgrades are forbidden.
    #[error("downgrade rejected: candidate {candidate} is older than current {current}")]
    DowngradeRejected {
        /// Installed or baseline version.
        current: String,
        /// Candidate update version.
        candidate: String,
    },

    /// Manifest does not apply to this application, platform, architecture, or channel.
    #[error("manifest scope mismatch: {0}")]
    ManifestScopeMismatch(String),

    /// SHA-256 verification failed for downloaded artifact.
    #[error("SHA-256 mismatch: expected {expected}, actual {actual}")]
    ChecksumMismatch {
        /// Expected lowercase hex digest from a trusted source.
        expected: String,
        /// Computed lowercase hex digest from downloaded bytes.
        actual: String,
    },

    /// Downloaded or declared asset size did not match expectations.
    #[error("content length mismatch: expected {expected} bytes, actual {actual} bytes")]
    ContentLengthMismatch {
        /// Expected byte length.
        expected: u64,
        /// Observed byte length.
        actual: u64,
    },

    /// Asset or API response exceeded the configured byte limit.
    #[error("size limit exceeded: {actual} bytes exceeds maximum {limit} bytes")]
    SizeLimitExceeded {
        /// Observed or declared size.
        actual: u64,
        /// Configured upper bound.
        limit: u64,
    },

    /// Provider responded with an HTML page instead of an update artifact.
    #[error("unexpected HTML response received instead of binary asset")]
    UnexpectedHtmlResponse,

    /// Provider reported no release matching the requested query.
    #[error("no release available: {0}")]
    ReleaseNotFound(String),

    /// Release did not include any asset compatible with the device target.
    #[error("no compatible asset found for {platform}/{arch}")]
    NoCompatibleAsset {
        /// Requested platform label.
        platform: String,
        /// Requested architecture label.
        arch: String,
    },

    /// Remote provider returned a rate-limit response (HTTP 403/429).
    #[error("provider rate limit exceeded")]
    RateLimited {
        /// Optional server-requested retry delay.
        retry_after: Option<Duration>,
    },

    /// Remote provider returned an HTTP 5xx server error.
    #[error("provider server error (HTTP {status}): {message}")]
    ServerError {
        /// HTTP status code.
        status: u16,
        /// Sanitized message.
        message: String,
    },

    /// Remote provider returned a non-retryable HTTP 4xx client error.
    #[error("provider client error (HTTP {status}): {message}")]
    ClientError {
        /// HTTP status code.
        status: u16,
        /// Sanitized message.
        message: String,
    },

    /// Response payload could not be parsed as expected JSON/metadata.
    #[error("malformed provider response: {0}")]
    MalformedResponse(String),

    /// Network transport error (sanitized, without raw URLs containing credentials).
    #[error("network error: {0}")]
    Network(String),

    /// Operation timed out.
    #[error("operation timed out: {0}")]
    Timeout(String),

    /// Target storage does not have enough free space for the asset.
    #[error("insufficient storage space: required {required} bytes, available {available} bytes")]
    InsufficientStorage {
        /// Required free bytes.
        required: u64,
        /// Available free bytes.
        available: u64,
    },

    /// Filesystem operation failed.
    #[error("storage error: {0}")]
    Storage(String),

    /// Download was paused with partial data preserved for resume.
    #[error("download paused")]
    Paused,

    /// Download or update operation was cancelled.
    #[error("operation cancelled")]
    Cancelled,

    /// Attempted an invalid update state machine transition.
    #[error("invalid state transition from {from} to {to}")]
    InvalidStateTransition {
        /// Previous state name.
        from: String,
        /// Rejected target state name.
        to: String,
    },

    /// Caller attempted to register or invoke an unknown provider.
    #[error("provider not configured: {0}")]
    ProviderNotFound(String),

    /// Durable update-session persistence failed or encountered corrupt data.
    #[error("persistence error: {0}")]
    Persistence(String),

    /// Recovering an interrupted update session failed.
    #[error("recovery error: {0}")]
    Recovery(String),

    /// Another conflicting update operation is already in progress.
    #[error("operation already in progress: {0}")]
    OperationInProgress(String),

    /// Operation requires an update candidate that is not currently present.
    #[error("update precondition failed: {0}")]
    PreconditionFailed(String),
}

impl UpdaterError {
    /// Returns the coarse [`ErrorKind`] classification for this error.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::InvalidVersion(_) | Self::InvalidConfig(_) | Self::InvalidManifest(_) => {
                ErrorKind::Validation
            }
            Self::InvalidUrl(_)
            | Self::UnsafeFilename(_)
            | Self::InvalidRedirect(_)
            | Self::UntrustedKey(_)
            | Self::InvalidSignature
            | Self::ManifestExpired { .. }
            | Self::ManifestNotYetValid { .. }
            | Self::ReplayDetected(_)
            | Self::DowngradeRejected { .. }
            | Self::ManifestScopeMismatch(_) => ErrorKind::Security,
            Self::ChecksumMismatch { .. }
            | Self::ContentLengthMismatch { .. }
            | Self::SizeLimitExceeded { .. } => ErrorKind::Integrity,
            Self::UnexpectedHtmlResponse => ErrorKind::UnexpectedContent,
            Self::ReleaseNotFound(_) => ErrorKind::NotFound,
            Self::NoCompatibleAsset { .. } => ErrorKind::NoCompatibleAsset,
            Self::RateLimited { .. } => ErrorKind::RateLimit,
            Self::ServerError { .. } => ErrorKind::Server,
            Self::ClientError { .. } => ErrorKind::Client,
            Self::MalformedResponse(_) => ErrorKind::Validation,
            Self::Network(_) => ErrorKind::Network,
            Self::Timeout(_) => ErrorKind::Timeout,
            Self::InsufficientStorage { .. } => ErrorKind::InsufficientStorage,
            Self::Storage(_) => ErrorKind::Storage,
            Self::Persistence(_) => ErrorKind::Persistence,
            Self::Recovery(_) => ErrorKind::Recovery,
            Self::OperationInProgress(_) => ErrorKind::Concurrency,
            Self::Paused => ErrorKind::Paused,
            Self::Cancelled => ErrorKind::Cancelled,
            Self::InvalidStateTransition { .. } => ErrorKind::StateTransition,
            Self::ProviderNotFound(_) | Self::PreconditionFailed(_) => ErrorKind::Validation,
        }
    }

    /// Returns `true` when retrying the operation may succeed.
    ///
    /// Client errors (4xx except 408/429), HTML error pages, security failures,
    /// checksum mismatches, cancellations, and storage exhaustion are never retried.
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        matches!(
            self.kind(),
            ErrorKind::Network | ErrorKind::Timeout | ErrorKind::RateLimit | ErrorKind::Server
        )
    }

    /// Returns a server-supplied retry delay when available (e.g., from `Retry-After`).
    #[must_use]
    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::RateLimited { retry_after } => *retry_after,
            _ => None,
        }
    }

    /// Maps an [`std::io::Error`] into [`UpdaterError`], detecting disk-full conditions.
    #[must_use]
    pub fn from_io(err: std::io::Error, required_bytes: u64) -> Self {
        if err.kind() == std::io::ErrorKind::StorageFull {
            return Self::InsufficientStorage {
                required: required_bytes,
                available: 0,
            };
        }
        Self::Storage(err.to_string())
    }
}

/// Convenience result alias for `universal-updater-core`.
pub type Result<T> = std::result::Result<T, UpdaterError>;
