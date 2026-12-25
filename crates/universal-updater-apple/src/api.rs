//! Public Rust API consumed by UniFFI (`uniffi_bridge.rs`) and Rust
//! contract tests.

use std::sync::Arc;

use universal_updater_core::{AntiReplayState, ReleaseChannel};

use crate::dto::{
    AppleAvailableUpdate, AppleBridgeError, AppleCheckResult, AppleCleanupReport,
    ApplePolledEvents, AppleRecoveryOutcome, AppleUpdaterConfig, AppleVerifiedArtifact,
};
use crate::runtime::{AppleInstanceHandle, AppleUpdaterInstance, global_registry};

fn get_instance(
    handle: AppleInstanceHandle,
) -> Result<Arc<AppleUpdaterInstance>, AppleBridgeError> {
    global_registry().get(handle).ok_or_else(|| {
        AppleBridgeError::validation(format!("invalid or disposed updater handle: {handle}"))
    })
}

/// Initializes a new updater instance and returns its opaque handle.
pub fn create_updater(
    config: AppleUpdaterConfig,
) -> Result<AppleInstanceHandle, AppleBridgeError> {
    let instance =
        AppleUpdaterInstance::new(config).map_err(|e| AppleBridgeError::from_updater_error(&e))?;
    Ok(global_registry().insert(instance))
}

/// Disposes an updater instance handle and releases all background tasks.
#[must_use]
pub fn dispose_updater(handle: AppleInstanceHandle) -> bool {
    global_registry().remove(handle)
}

/// Returns the count of currently active instances in the global registry.
#[must_use]
pub fn active_instance_count() -> usize {
    global_registry().active_count()
}

/// Updates free storage bytes reported by Apple Foundation APIs.
pub fn update_available_storage(
    handle: AppleInstanceHandle,
    available_bytes: u64,
) -> Result<(), AppleBridgeError> {
    get_instance(handle)?.update_available_storage(available_bytes);
    Ok(())
}

/// Updates the offline connectivity hint reported by `NWPathMonitor`.
pub fn set_offline(handle: AppleInstanceHandle, offline: bool) -> Result<(), AppleBridgeError> {
    get_instance(handle)?.set_offline(offline);
    Ok(())
}

/// Switches the active release channel (`Stable` or `Prerelease`).
pub fn set_channel(
    handle: AppleInstanceHandle,
    channel: ReleaseChannel,
) -> Result<(), AppleBridgeError> {
    get_instance(handle)?.set_channel(channel);
    Ok(())
}

/// Checks the configured default provider for updates.
pub fn check_for_updates(
    handle: AppleInstanceHandle,
) -> Result<AppleCheckResult, AppleBridgeError> {
    get_instance(handle)?
        .check_for_updates()
        .map_err(|e| AppleBridgeError::from_updater_error(&e))
}

/// Evaluates and cryptographically verifies a raw signed manifest JSON document.
pub fn check_with_manifest(
    handle: AppleInstanceHandle,
    raw_manifest_json: Vec<u8>,
) -> Result<AppleCheckResult, AppleBridgeError> {
    get_instance(handle)?
        .check_with_manifest(&raw_manifest_json)
        .map_err(|e| AppleBridgeError::from_updater_error(&e))
}

/// Downloads, verifies SHA-256 integrity, and stages the available update artifact.
pub fn start_download(
    handle: AppleInstanceHandle,
) -> Result<AppleVerifiedArtifact, AppleBridgeError> {
    get_instance(handle)?
        .start_download()
        .map_err(|e| AppleBridgeError::from_updater_error(&e))
}

/// Pauses the active download while preserving partial data for resume.
pub fn pause_download(handle: AppleInstanceHandle) -> Result<(), AppleBridgeError> {
    get_instance(handle)?
        .pause_download()
        .map_err(|e| AppleBridgeError::from_updater_error(&e))
}

/// Resumes a paused or interrupted verified update download.
pub fn resume_download(
    handle: AppleInstanceHandle,
) -> Result<AppleVerifiedArtifact, AppleBridgeError> {
    get_instance(handle)?
        .resume_download()
        .map_err(|e| AppleBridgeError::from_updater_error(&e))
}

/// Cancels the active operation or current non-terminal update session.
pub fn cancel_update(
    handle: AppleInstanceHandle,
    reason: Option<String>,
) -> Result<bool, AppleBridgeError> {
    get_instance(handle)?
        .cancel_update(reason)
        .map_err(|e| AppleBridgeError::from_updater_error(&e))
}

/// Records handoff to the platform distribution / installation mechanism.
pub fn mark_installation_pending(
    handle: AppleInstanceHandle,
    session_id: String,
) -> Result<(), AppleBridgeError> {
    get_instance(handle)?
        .mark_installation_pending(&session_id)
        .map_err(|e| AppleBridgeError::from_updater_error(&e))
}

/// Records completion of OS-authorized installation.
pub fn mark_installation_completed(
    handle: AppleInstanceHandle,
    session_id: String,
) -> Result<(), AppleBridgeError> {
    get_instance(handle)?
        .mark_installation_completed(&session_id)
        .map_err(|e| AppleBridgeError::from_updater_error(&e))
}

/// Records failure or user cancellation of platform installation handoff.
pub fn mark_installation_failed(
    handle: AppleInstanceHandle,
    session_id: String,
    reason: String,
) -> Result<(), AppleBridgeError> {
    get_instance(handle)?
        .mark_installation_failed(&session_id, &reason)
        .map_err(|e| AppleBridgeError::from_updater_error(&e))
}

/// Recovers persisted sessions after termination or restart.
pub fn recover_sessions(
    handle: AppleInstanceHandle,
) -> Result<Vec<AppleRecoveryOutcome>, AppleBridgeError> {
    get_instance(handle)?
        .recover_sessions()
        .map_err(|e| AppleBridgeError::from_updater_error(&e))
}

/// Removes expired, abandoned, or corrupt persisted session entries.
pub fn cleanup_expired_sessions(
    handle: AppleInstanceHandle,
) -> Result<AppleCleanupReport, AppleBridgeError> {
    get_instance(handle)?
        .cleanup_expired_sessions()
        .map_err(|e| AppleBridgeError::from_updater_error(&e))
}

/// Returns the current lifecycle state machine label.
pub fn get_state(handle: AppleInstanceHandle) -> Result<String, AppleBridgeError> {
    Ok(get_instance(handle)?.current_state())
}

/// Returns the most recently detected available update metadata, if any.
pub fn get_available_update(
    handle: AppleInstanceHandle,
) -> Result<Option<AppleAvailableUpdate>, AppleBridgeError> {
    Ok(get_instance(handle)?.available_update())
}

/// Returns the verified artifact ready for platform handoff, if any.
pub fn get_verified_artifact(
    handle: AppleInstanceHandle,
) -> Result<Option<AppleVerifiedArtifact>, AppleBridgeError> {
    Ok(get_instance(handle)?.verified_artifact())
}

/// Exports the current anti-replay state for Keychain persistence.
pub fn export_anti_replay_state(
    handle: AppleInstanceHandle,
) -> Result<AntiReplayState, AppleBridgeError> {
    Ok(get_instance(handle)?.export_anti_replay_state())
}

/// Polls ordered event envelopes strictly newer than `after_sequence`.
pub fn poll_events(
    handle: AppleInstanceHandle,
    after_sequence: u64,
    max_events: usize,
) -> Result<ApplePolledEvents, AppleBridgeError> {
    Ok(get_instance(handle)?.poll_events(after_sequence, max_events))
}
