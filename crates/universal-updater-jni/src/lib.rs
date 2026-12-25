//! JNI bridge and JSON protocol layer connecting `universal-updater-core`
//! to the native Android Kotlin SDK.
//!
//! Design principles:
//! - All update intelligence (SemVer, manifest Ed25519 verification, download
//!   resumption, SHA-256 verification, 14-state machine, session recovery)
//!   remains strictly inside `universal-updater-core`.
//! - Every native instance is stored behind an opaque `jlong` handle in a
//!   thread-safe registry to prevent dangling pointers and JNI global-ref leaks.
//! - Events are drained into a bounded in-memory queue and polled by Kotlin on
//!   a background dispatcher, avoiding unsafe JVM upcalls from Tokio threads.
//! - Every JNI entry point catches panics and returns a typed JSON envelope.

pub mod bridge;
pub mod jni_exports;
pub mod protocol;

pub use bridge::{
    BridgeRegistry, DEFAULT_EVENT_BUFFER_CAPACITY, DynamicStorageSpaceChecker, InstanceHandle,
    global_registry,
};
pub use protocol::{
    AndroidInitConfig, AvailableUpdateDto, BridgeErrorDto, BridgeResponse, CleanupReportDto,
    DownloadProgressDto, RecoveryOutcomeDto, TrustedKeyEntryDto, VerifiedArtifactDto,
};
