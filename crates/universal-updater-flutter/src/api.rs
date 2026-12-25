//! Public `flutter_rust_bridge` API surface scanned by `flutter_rust_bridge_codegen`.
//!
//! All functions accept validated DTOs or primitive handles and return typed
//! `Result<T, FlutterBridgeError>` values so Dart receives structured exceptions
//! instead of panics or untyped strings.

use std::sync::Arc;

use universal_updater_core::{AntiReplayState, ReleaseChannel};

use crate::dto::{
    FlutterAvailableUpdate, FlutterBridgeError, FlutterCheckResult, FlutterCleanupReport,
    FlutterPolledEvents, FlutterRecoveryOutcome, FlutterUpdaterConfig, FlutterVerifiedArtifact,
};
use crate::runtime::{FlutterInstanceHandle, FlutterUpdaterInstance, global_registry};

fn get_instance(
    handle: FlutterInstanceHandle,
) -> Result<Arc<FlutterUpdaterInstance>, FlutterBridgeError> {
    global_registry().get(handle).ok_or_else(|| {
        FlutterBridgeError::validation(format!("invalid or disposed updater handle: {handle}"))
    })
}

/// Initializes a new updater instance and returns its opaque handle.
pub fn create_updater(
    config: FlutterUpdaterConfig,
) -> Result<FlutterInstanceHandle, FlutterBridgeError> {
    let instance = FlutterUpdaterInstance::new(config)
        .map_err(|e| FlutterBridgeError::from_updater_error(&e))?;
    Ok(global_registry().insert(instance))
}

/// Disposes an updater instance handle and releases all background tasks.
/// Returns `true` if the handle existed and was removed.
#[must_use]
pub fn dispose_updater(handle: FlutterInstanceHandle) -> bool {
    global_registry().remove(handle)
}

/// Returns the number of active updater instances in the process registry.
#[must_use]
pub fn active_instance_count() -> usize {
    global_registry().active_count()
}

/// Updates the free storage bytes reported by the host platform.
pub fn update_available_storage(
    handle: FlutterInstanceHandle,
    available_bytes: u64,
) -> Result<(), FlutterBridgeError> {
    get_instance(handle)?.update_available_storage(available_bytes);
    Ok(())
}

/// Updates the connectivity offline hint reported by the host platform.
pub fn set_offline(handle: FlutterInstanceHandle, offline: bool) -> Result<(), FlutterBridgeError> {
    get_instance(handle)?.set_offline(offline);
    Ok(())
}

/// Switches the active release channel (`Stable` or `Prerelease`).
pub fn set_channel(
    handle: FlutterInstanceHandle,
    channel: ReleaseChannel,
) -> Result<(), FlutterBridgeError> {
    get_instance(handle)?.set_channel(channel);
    Ok(())
}

/// Checks the configured default provider for updates.
pub fn check_for_updates(
    handle: FlutterInstanceHandle,
) -> Result<FlutterCheckResult, FlutterBridgeError> {
    get_instance(handle)?
        .check_for_updates()
        .map_err(|e| FlutterBridgeError::from_updater_error(&e))
}

/// Evaluates and cryptographically verifies a raw signed manifest JSON document.
pub fn check_with_manifest(
    handle: FlutterInstanceHandle,
    raw_manifest_json: Vec<u8>,
) -> Result<FlutterCheckResult, FlutterBridgeError> {
    get_instance(handle)?
        .check_with_manifest(&raw_manifest_json)
        .map_err(|e| FlutterBridgeError::from_updater_error(&e))
}

/// Downloads, verifies SHA-256 integrity, and stages the available update artifact.
pub fn start_download(
    handle: FlutterInstanceHandle,
) -> Result<FlutterVerifiedArtifact, FlutterBridgeError> {
    get_instance(handle)?
        .start_download()
        .map_err(|e| FlutterBridgeError::from_updater_error(&e))
}

/// Pauses the active download while preserving partial data for resume.
pub fn pause_download(handle: FlutterInstanceHandle) -> Result<(), FlutterBridgeError> {
    get_instance(handle)?
        .pause_download()
        .map_err(|e| FlutterBridgeError::from_updater_error(&e))
}

/// Resumes a paused or interrupted verified update download.
pub fn resume_download(
    handle: FlutterInstanceHandle,
) -> Result<FlutterVerifiedArtifact, FlutterBridgeError> {
    get_instance(handle)?
        .resume_download()
        .map_err(|e| FlutterBridgeError::from_updater_error(&e))
}

/// Cancels the active operation or current non-terminal update session.
pub fn cancel_update(
    handle: FlutterInstanceHandle,
    reason: Option<String>,
) -> Result<bool, FlutterBridgeError> {
    get_instance(handle)?
        .cancel_update(reason)
        .map_err(|e| FlutterBridgeError::from_updater_error(&e))
}

/// Records that the verified artifact has been handed off to the OS installer.
pub fn mark_installation_pending(
    handle: FlutterInstanceHandle,
    session_id: String,
) -> Result<(), FlutterBridgeError> {
    get_instance(handle)?
        .mark_installation_pending(&session_id)
        .map_err(|e| FlutterBridgeError::from_updater_error(&e))
}

/// Records that the OS-authorized installation completed successfully.
pub fn mark_installation_completed(
    handle: FlutterInstanceHandle,
    session_id: String,
) -> Result<(), FlutterBridgeError> {
    get_instance(handle)?
        .mark_installation_completed(&session_id)
        .map_err(|e| FlutterBridgeError::from_updater_error(&e))
}

/// Records that the OS-authorized installation failed or was cancelled by the user.
pub fn mark_installation_failed(
    handle: FlutterInstanceHandle,
    session_id: String,
    reason: String,
) -> Result<(), FlutterBridgeError> {
    get_instance(handle)?
        .mark_installation_failed(&session_id, &reason)
        .map_err(|e| FlutterBridgeError::from_updater_error(&e))
}

/// Recovers persisted sessions after process death or app restart.
pub fn recover_sessions(
    handle: FlutterInstanceHandle,
) -> Result<Vec<FlutterRecoveryOutcome>, FlutterBridgeError> {
    get_instance(handle)?
        .recover_sessions()
        .map_err(|e| FlutterBridgeError::from_updater_error(&e))
}

/// Removes expired, abandoned, or corrupt persisted session entries.
pub fn cleanup_expired_sessions(
    handle: FlutterInstanceHandle,
) -> Result<FlutterCleanupReport, FlutterBridgeError> {
    get_instance(handle)?
        .cleanup_expired_sessions()
        .map_err(|e| FlutterBridgeError::from_updater_error(&e))
}

/// Returns the current lifecycle state machine label.
pub fn get_state(handle: FlutterInstanceHandle) -> Result<String, FlutterBridgeError> {
    Ok(get_instance(handle)?.current_state())
}

/// Returns the most recently detected available update metadata, if any.
pub fn get_available_update(
    handle: FlutterInstanceHandle,
) -> Result<Option<FlutterAvailableUpdate>, FlutterBridgeError> {
    Ok(get_instance(handle)?.available_update())
}

/// Returns the verified artifact ready for platform handoff, if any.
pub fn get_verified_artifact(
    handle: FlutterInstanceHandle,
) -> Result<Option<FlutterVerifiedArtifact>, FlutterBridgeError> {
    Ok(get_instance(handle)?.verified_artifact())
}

/// Exports the current anti-replay state for secure host-side persistence.
pub fn export_anti_replay_state(
    handle: FlutterInstanceHandle,
) -> Result<AntiReplayState, FlutterBridgeError> {
    Ok(get_instance(handle)?.export_anti_replay_state())
}

/// Polls ordered event envelopes strictly newer than `after_sequence`.
pub fn poll_events(
    handle: FlutterInstanceHandle,
    after_sequence: u64,
    max_events: usize,
) -> Result<FlutterPolledEvents, FlutterBridgeError> {
    Ok(get_instance(handle)?.poll_events(after_sequence, max_events))
}
