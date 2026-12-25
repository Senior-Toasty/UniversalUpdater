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
//! - Explicit 11-state lifecycle machine and event stream ([`state`]).
//! - High-level [`Updater`] facade ([`updater`]).
//!
//! This crate has **no** UI or theme dependencies and never automatically
//! executes or installs downloaded artifacts.

pub mod download;
pub mod error;
pub mod manifest;
pub mod platform;
pub mod policy;
pub mod provider;
pub mod security;
pub mod state;
pub mod updater;
pub mod version;

pub use download::{
    CancellationToken, DownloadConfig, DownloadEngine, DownloadHandle, DownloadId,
    DownloadMetadata, DownloadProgress, DownloadRequest, DownloadResult, DownloadStatus,
    ExistingFilePolicy, IntegrityFailurePolicy, RecoverableDownload, StorageSpaceChecker,
    discover_recoverable_downloads, verify_downloaded_asset, verify_file_integrity,
};
pub use error::{ErrorKind, Result, UpdaterError};
pub use manifest::{
    AntiReplayState, MANIFEST_SCHEMA_VERSION, ManifestExpectation, ManifestPayload, SignedManifest,
    VerifiedManifest, verify_manifest, verify_manifest_json,
};
pub use platform::{Architecture, Platform, PlatformTarget, select_asset_for_target};
pub use policy::{
    DEFAULT_MAX_ASSET_SIZE, DEFAULT_MAX_METADATA_SIZE, MIN_CHECK_INTERVAL, NetworkFailurePolicy,
    ReleaseChannel, RetryPolicy, UpdateCheckMode, UpdateEligibility, UpdatePolicy,
};
pub use provider::{
    DEFAULT_GITHUB_API_BASE_URL, GitHubReleasesConfig, GitHubReleasesProvider,
    ProviderCapabilities, ReleaseAsset, ReleaseInfo, ReleaseQuery, UpdateProvider,
    parse_github_release_json,
};
pub use security::{
    MAX_REDIRECTS, TrustedKeyStore, UrlPolicy, compute_file_sha256, constant_time_eq,
    decode_hex_fixed, encode_hex, is_same_origin, redact_url, sanitize_asset_filename, sha256_hex,
    verify_sha256_hex,
};
pub use state::{UpdateEvent, UpdateState, UpdateStateMachine};
pub use updater::{UpdateCheckOutcome, Updater, UpdaterBuilder, UpdaterConfig};
pub use version::{PrereleaseId, Version};
