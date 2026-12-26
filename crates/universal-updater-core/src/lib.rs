//! UniversalUpdater shared Rust core engine.
//!
//! This crate owns all platform-independent update intelligence:
//! - Strict semantic version parsing and numerical comparison ([`version`]).
//! - Release channel, mandatory/minimum version, downgrade, and retry policies ([`policy`]).
//! - Platform/architecture asset selection ([`platform`]).
//! - URL, redirect, filename sanitization, trusted key store, and SHA-256 primitives ([`security`]).
//! - Versioned JSON update manifests with deterministic Ed25519 verification ([`manifest`]).
//! - Pluggable provider interface with GitHub Releases support ([`provider`]).
//! - Secure streaming download engine with resume, retries, and cancellation ([`download`]).
//! - Explicit lifecycle state machine and event stream ([`state`], [`events`]).
//! - Durable platform-independent session persistence and recovery ([`session`]).
//! - Central asynchronous [`UpdateOrchestrator`] ([`orchestrator`]).
//! - High-level [`Updater`] facade ([`updater`]).
//!
//! This crate has **no** UI or theme dependencies and never automatically
//! executes or installs downloaded artifacts.

pub mod download;
pub mod error;
pub mod events;
pub mod manifest;
pub mod orchestrator;
pub mod platform;
pub mod policy;
pub mod provider;
pub mod security;
pub mod session;
pub mod state;
pub mod updater;
pub mod version;

pub use download::{
    CancellationToken, DownloadConfig, DownloadEngine, DownloadHandle, DownloadId,
    DownloadMetadata, DownloadProgress, DownloadRequest, DownloadResult, DownloadStatus,
    ExistingFilePolicy, IntegrityFailurePolicy, MAX_TRACKED_DOWNLOADS, RecoverableDownload,
    StorageSpaceChecker, discover_recoverable_downloads, verify_downloaded_asset,
    verify_file_integrity,
};
pub use error::{ErrorKind, Result, UpdaterError};
pub use events::{
    DEFAULT_EVENT_QUEUE_CAPACITY, EventBus, EventEnvelope, EventSubscription, OrchestratorEvent,
    SessionId, error_kind_label,
};
pub use manifest::{
    AntiReplayState, MANIFEST_SCHEMA_VERSION, MAX_RELEASE_NOTES_LEN, ManifestExpectation,
    ManifestPayload, SignedManifest, VerifiedManifest, verify_manifest, verify_manifest_json,
};
pub use orchestrator::{
    DEFAULT_SESSION_TTL, OrchestratedCheckOutcome, UpdateOrchestrator, UpdateOrchestratorBuilder,
    is_recoverable_error_kind,
};
pub use platform::{Architecture, Platform, PlatformTarget, select_asset_for_target};
pub use policy::{
    DEFAULT_MAX_ASSET_SIZE, DEFAULT_MAX_METADATA_SIZE, MAX_CLOCK_SKEW, MAX_RETRIES_LIMIT,
    MAX_RETRY_DELAY, MIN_CHECK_INTERVAL, NetworkFailurePolicy, ReleaseChannel, RetryPolicy,
    UpdateCheckMode, UpdateEligibility, UpdatePolicy,
};
pub use provider::{
    DEFAULT_GITHUB_API_BASE_URL, DEFAULT_GITLAB_API_BASE_URL, DEFAULT_GITLAB_MAX_PAGES,
    DEFAULT_GITLAB_PER_PAGE, GenericHttpsConfig, GenericHttpsProvider, GenericMetadataFormat,
    GitHubReleasesConfig, GitHubReleasesProvider, GitLabReleasesConfig, GitLabReleasesProvider,
    ProviderAuth, ProviderCapabilities, ReleaseAsset, ReleaseInfo, ReleaseQuery,
    SelfHostedProvider, SelfHostedProviderConfig, UpdateProvider, parse_generic_feed_json,
    parse_github_release_json, parse_gitlab_releases_json,
};
pub use security::{
    MAX_IDENTIFIER_LEN, MAX_JSON_DEPTH, MAX_REDIRECTS, TrustedKeyStore, UrlPolicy,
    compute_file_sha256, constant_time_eq, decode_hex_fixed, encode_hex, is_bidi_control,
    is_same_origin, redact_url, reject_duplicate_json_keys, sanitize_asset_filename,
    sanitize_diagnostic_text, sha256_hex, validate_identifier, verify_sha256_hex,
};
pub use session::{
    CleanupReport, FileSessionStore, LoadedSessionEntry, MAX_SESSION_ENTRIES,
    MAX_SESSION_FILE_BYTES, PersistedArtifactRecord, PersistedErrorRecord, PersistedUpdateSession,
    RecoveryOutcome, SESSION_SCHEMA_VERSION, SessionStore, VerifiedUpdateArtifact,
};
pub use state::{UpdateEvent, UpdateState, UpdateStateMachine};
pub use updater::{UpdateCheckOutcome, Updater, UpdaterBuilder, UpdaterConfig};
pub use version::{MAX_VERSION_LEN, PrereleaseId, Version};
