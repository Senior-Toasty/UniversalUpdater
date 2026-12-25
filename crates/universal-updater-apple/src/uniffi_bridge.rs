//! UniFFI v0.28 exported interface enabled under `--features uniffi`.
//!
//! Uses a uniform JSON envelope (`AppleEnvelope<T>`) across the C/Swift ABI so
//! all DTO evolution stays backward-compatible and panics never cross into Swift.

use universal_updater_core::{ReleaseChannel, sanitize_diagnostic_text};

use crate::api;
use crate::dto::{AppleBridgeError, AppleEnvelope, AppleUpdaterConfig};

uniffi::setup_scaffolding!();

/// Initializes a new updater instance from a validated JSON configuration payload.
#[uniffi::export]
pub fn uu_create_updater_json(config_json: String) -> String {
    let parsed: Result<AppleUpdaterConfig, AppleBridgeError> =
        serde_json::from_str(&config_json).map_err(|e| AppleBridgeError::validation(e.to_string()));
    let res = parsed.and_then(api::create_updater);
    AppleEnvelope::from_result(res)
}

/// Disposes an updater handle and releases all background tasks.
#[uniffi::export]
pub fn uu_dispose_updater_json(handle: i64) -> String {
    AppleEnvelope::ok_json(api::dispose_updater(handle))
}

/// Updates free storage bytes reported by Apple Foundation APIs.
#[uniffi::export]
pub fn uu_update_available_storage_json(handle: i64, available_bytes: u64) -> String {
    AppleEnvelope::from_result(api::update_available_storage(handle, available_bytes).map(|()| true))
}

/// Updates the offline hint from `NWPathMonitor`.
#[uniffi::export]
pub fn uu_set_offline_json(handle: i64, offline: bool) -> String {
    AppleEnvelope::from_result(api::set_offline(handle, offline).map(|()| true))
}

/// Switches release channel (`"stable"` or `"prerelease"`).
#[uniffi::export]
pub fn uu_set_channel_json(handle: i64, channel_wire: String) -> String {
    let channel = match channel_wire.to_ascii_lowercase().as_str() {
        "stable" => Ok(ReleaseChannel::Stable),
        "prerelease" => Ok(ReleaseChannel::Prerelease),
        other => Err(AppleBridgeError::validation(format!(
            "unsupported release channel: {}",
            sanitize_diagnostic_text(other, 64)
        ))),
    };
    AppleEnvelope::from_result(channel.and_then(|c| api::set_channel(handle, c).map(|()| true)))
}

/// Checks the configured provider for updates.
#[uniffi::export]
pub fn uu_check_for_updates_json(handle: i64) -> String {
    AppleEnvelope::from_result(api::check_for_updates(handle))
}

/// Evaluates a raw signed manifest JSON document.
#[uniffi::export]
pub fn uu_check_with_manifest_json(handle: i64, manifest_json: String) -> String {
    AppleEnvelope::from_result(api::check_with_manifest(handle, manifest_json.into_bytes()))
}

/// Downloads, verifies SHA-256 integrity, and stages the available update artifact.
#[uniffi::export]
pub fn uu_start_download_json(handle: i64) -> String {
    AppleEnvelope::from_result(api::start_download(handle))
}

/// Pauses the active download while preserving partial data.
#[uniffi::export]
pub fn uu_pause_download_json(handle: i64) -> String {
    AppleEnvelope::from_result(api::pause_download(handle).map(|()| true))
}

/// Resumes a paused or interrupted verified update download.
#[uniffi::export]
pub fn uu_resume_download_json(handle: i64) -> String {
    AppleEnvelope::from_result(api::resume_download(handle))
}

/// Cancels the active operation or current non-terminal update session.
#[uniffi::export]
pub fn uu_cancel_update_json(handle: i64, reason: Option<String>) -> String {
    AppleEnvelope::from_result(api::cancel_update(handle, reason))
}

/// Marks the verified artifact as handed off to the platform distribution flow.
#[uniffi::export]
pub fn uu_mark_installation_pending_json(handle: i64, session_id: String) -> String {
    AppleEnvelope::from_result(api::mark_installation_pending(handle, session_id).map(|()| true))
}

/// Marks OS-authorized installation as completed.
#[uniffi::export]
pub fn uu_mark_installation_completed_json(handle: i64, session_id: String) -> String {
    AppleEnvelope::from_result(api::mark_installation_completed(handle, session_id).map(|()| true))
}

/// Marks OS-authorized installation as failed or user-cancelled.
#[uniffi::export]
pub fn uu_mark_installation_failed_json(
    handle: i64,
    session_id: String,
    reason: String,
) -> String {
    AppleEnvelope::from_result(
        api::mark_installation_failed(handle, session_id, reason).map(|()| true),
    )
}

/// Recovers persisted sessions after termination or restart.
#[uniffi::export]
pub fn uu_recover_sessions_json(handle: i64) -> String {
    AppleEnvelope::from_result(api::recover_sessions(handle))
}

/// Cleans up expired, abandoned, or corrupt persisted session entries.
#[uniffi::export]
pub fn uu_cleanup_expired_sessions_json(handle: i64) -> String {
    AppleEnvelope::from_result(api::cleanup_expired_sessions(handle))
}

/// Returns the current lifecycle state machine label.
#[uniffi::export]
pub fn uu_get_state_json(handle: i64) -> String {
    AppleEnvelope::from_result(api::get_state(handle))
}

/// Returns the most recently detected available update metadata, if any.
#[uniffi::export]
pub fn uu_get_available_update_json(handle: i64) -> String {
    AppleEnvelope::from_result(api::get_available_update(handle))
}

/// Returns the verified artifact ready for platform handoff, if any.
#[uniffi::export]
pub fn uu_get_verified_artifact_json(handle: i64) -> String {
    AppleEnvelope::from_result(api::get_verified_artifact(handle))
}

/// Exports the current anti-replay state for secure Keychain persistence.
#[uniffi::export]
pub fn uu_export_anti_replay_state_json(handle: i64) -> String {
    AppleEnvelope::from_result(api::export_anti_replay_state(handle))
}

/// Polls ordered event envelopes strictly newer than `after_sequence`.
#[uniffi::export]
pub fn uu_poll_events_json(handle: i64, after_sequence: u64, max_events: u32) -> String {
    AppleEnvelope::from_result(api::poll_events(handle, after_sequence, max_events as usize))
}
