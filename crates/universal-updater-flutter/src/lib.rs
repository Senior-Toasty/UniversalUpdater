//! `flutter_rust_bridge`-ready Rust bridge exposing `universal-updater-core`
//! to the Flutter/Dart `universal_updater` package.
//!
//! Design invariants:
//! - Zero duplicated update logic: SemVer, Ed25519 manifest verification,
//!   downgrade/anti-replay protection, HTTPS streaming/resumable downloads,
//!   SHA-256 verification, the 14-state lifecycle machine, and session recovery
//!   all stay strictly inside `universal-updater-core`.
//! - Safe Rust only (`forbid(unsafe_code)` inherited from workspace).
//! - Opaque `i64` handle registry prevents dangling references and native leaks.
//! - Bounded ordered event buffering prevents unbounded memory growth and
//!   preserves event ordering across async Dart streams.
//! - Never auto-executes or silently installs downloaded artifacts.

pub mod api;
pub mod dto;
#[cfg(feature = "frb")]
pub mod frb_bridge;
pub mod runtime;

pub use dto::{
    FlutterAvailableUpdate, FlutterBridgeError, FlutterCheckResult, FlutterCleanupReport,
    FlutterDownloadProgress, FlutterEventEnvelope, FlutterGitHubProviderConfig,
    FlutterPolledEvents, FlutterRecoveryOutcome, FlutterTrustedKey, FlutterUpdaterConfig,
    FlutterVerifiedArtifact,
};
pub use runtime::{
    DEFAULT_EVENT_BUFFER_CAPACITY, DynamicStorageSpaceChecker, FlutterBridgeRegistry,
    FlutterInstanceHandle, FlutterUpdaterInstance, global_registry,
};
