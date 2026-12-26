//! UniFFI-ready Rust bridge exposing `universal-updater-core` to native Apple
//! platforms (iOS, iPadOS, macOS) via Swift Package Manager and XCFramework.
//!
//! Design invariants:
//! - All update intelligence (SemVer, Ed25519 manifest verification, downgrade
//!   and anti-replay protection, HTTPS streaming/resumable downloads, SHA-256
//!   integrity verification, the 14-state machine, and session recovery) stays
//!   strictly inside `universal-updater-core`.
//! - Pure safe Rust (`forbid(unsafe_code)` inherited from workspace).
//! - Opaque `i64` handle registry prevents dangling pointers and memory leaks.
//! - Bounded ordered event buffering preserves event order for Swift
//!   `AsyncSequence` consumers without unbounded memory growth.
//! - Never bypasses App Store / Gatekeeper / code-signing rules and never
//!   automatically executes downloaded artifacts.

#[cfg(feature = "uniffi")]
uniffi::setup_scaffolding!();

pub mod api;
pub mod dto;
pub mod runtime;
#[cfg(feature = "uniffi")]
pub mod uniffi_bridge;

pub use dto::{
    AppleAvailableUpdate, AppleBridgeError, AppleCheckResult, AppleCleanupReport,
    AppleDownloadProgress, AppleEventEnvelope, AppleGitHubProviderConfig, ApplePolledEvents,
    AppleRecoveryOutcome, AppleTrustedKey, AppleUpdaterConfig, AppleVerifiedArtifact,
};
pub use runtime::{
    AppleBridgeRegistry, AppleInstanceHandle, AppleUpdaterInstance, DEFAULT_EVENT_BUFFER_CAPACITY,
    DynamicStorageSpaceChecker, global_registry,
};
