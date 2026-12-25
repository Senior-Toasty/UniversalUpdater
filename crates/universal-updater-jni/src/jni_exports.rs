//! Exported C/JNI symbols bound by `io.universalupdater.bridge.JniRustBridge`.
//!
//! Every exported function:
//! - Catches Rust panics so nothing unwinds across the JNI FFI boundary.
//! - Uses safe handle lookup in [`global_registry`] rather than raw pointer casts.
//! - Returns uniform JSON envelopes (`BridgeResponse<T>`).

use std::panic::{AssertUnwindSafe, catch_unwind};

use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jint, jlong, jstring};
use serde::Serialize;
use universal_updater_core::{ReleaseChannel, sanitize_diagnostic_text};

use crate::bridge::{NativeUpdaterInstance, global_registry};
use crate::protocol::{AndroidInitConfig, BridgeErrorDto, BridgeResponse};

fn read_string(env: &mut JNIEnv<'_>, input: &JString<'_>) -> Result<String, BridgeErrorDto> {
    env.get_string(input)
        .map(Into::into)
        .map_err(|e| BridgeErrorDto::validation(format!("invalid JNI string argument: {e}")))
}

fn write_string(env: &mut JNIEnv<'_>, json: String) -> jstring {
    match env.new_string(json) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

fn guard_json<F>(env: &mut JNIEnv<'_>, f: F) -> jstring
where
    F: FnOnce(&mut JNIEnv<'_>) -> String,
{
    let result = catch_unwind(AssertUnwindSafe(|| f(env)));
    let json = result.unwrap_or_else(|_| {
        BridgeResponse::<()>::err_json(BridgeErrorDto::validation(
            "unexpected internal panic caught at JNI boundary",
        ))
    });
    write_string(env, json)
}

fn with_instance<T, F>(handle: jlong, f: F) -> String
where
    T: Serialize,
    F: FnOnce(&NativeUpdaterInstance) -> universal_updater_core::Result<T>,
{
    let Some(instance) = global_registry().get(handle) else {
        return BridgeResponse::<T>::err_json(BridgeErrorDto::validation(format!(
            "invalid or destroyed updater handle: {handle}"
        )));
    };
    BridgeResponse::from_result(f(&instance))
}

/// Initializes a new native updater instance from `config_json`.
///
/// Returns `{ "ok": true, "data": <handle:i64> }` or `{ "ok": false, "error": ... }`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeCreate(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    config_json: JString<'_>,
) -> jstring {
    guard_json(&mut env, |env| {
        let raw = match read_string(env, &config_json) {
            Ok(s) => s,
            Err(err) => return BridgeResponse::<i64>::err_json(err),
        };
        let cfg: AndroidInitConfig = match serde_json::from_str(&raw) {
            Ok(c) => c,
            Err(e) => {
                return BridgeResponse::<i64>::err_json(BridgeErrorDto::validation(format!(
                    "invalid init config JSON: {e}"
                )));
            }
        };
        match NativeUpdaterInstance::new(cfg) {
            Ok(instance) => {
                let handle = global_registry().insert(instance);
                BridgeResponse::ok_json(handle)
            }
            Err(err) => BridgeResponse::<i64>::err_json(BridgeErrorDto::from_updater_error(&err)),
        }
    })
}

/// Destroys a native updater handle and releases its runtime and collector task.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeDestroy(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jstring {
    guard_json(&mut env, |_| {
        let removed = global_registry().remove(handle);
        BridgeResponse::ok_json(removed)
    })
}

/// Updates the free storage byte count obtained from Android `StatFs`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeUpdateAvailableStorage(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    available_bytes: jlong,
) -> jstring {
    guard_json(&mut env, |_| {
        with_instance(handle, |inst| {
            inst.update_available_storage(available_bytes.max(0) as u64);
            Ok(true)
        })
    })
}

/// Sets the offline hint reported by Android connectivity APIs.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeSetOffline(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    offline: jboolean,
) -> jstring {
    guard_json(&mut env, |_| {
        with_instance(handle, |inst| {
            inst.set_offline(offline != 0);
            Ok(true)
        })
    })
}

/// Updates the active release channel (`"stable"` or `"prerelease"`).
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeSetChannel(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    channel: JString<'_>,
) -> jstring {
    guard_json(&mut env, |env| {
        let raw = match read_string(env, &channel) {
            Ok(s) => s,
            Err(err) => return BridgeResponse::<bool>::err_json(err),
        };
        let parsed = match raw.to_ascii_lowercase().as_str() {
            "stable" => ReleaseChannel::Stable,
            "prerelease" => ReleaseChannel::Prerelease,
            _ => {
                return BridgeResponse::<bool>::err_json(BridgeErrorDto::validation(format!(
                    "unsupported channel: {}",
                    sanitize_diagnostic_text(&raw, 64)
                )));
            }
        };
        with_instance(handle, |inst| {
            inst.set_channel(parsed);
            Ok(true)
        })
    })
}

/// Checks the configured default provider for updates.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeCheckForUpdates(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jstring {
    guard_json(&mut env, |_| {
        with_instance(handle, NativeUpdaterInstance::check_for_updates)
    })
}

/// Verifies a raw signed manifest JSON document directly.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeCheckWithManifest(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    manifest_json: JString<'_>,
) -> jstring {
    guard_json(&mut env, |env| {
        let raw = match read_string(env, &manifest_json) {
            Ok(s) => s,
            Err(err) => return BridgeResponse::<()>::err_json(err),
        };
        with_instance(handle, |inst| inst.check_with_manifest(raw.as_bytes()))
    })
}

/// Starts downloading, verifying, and staging the available verified update artifact.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeStartUpdate(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jstring {
    guard_json(&mut env, |_| {
        with_instance(handle, NativeUpdaterInstance::start_update)
    })
}

/// Pauses an active download while preserving partial data.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativePauseDownload(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jstring {
    guard_json(&mut env, |_| {
        with_instance(handle, |inst| {
            inst.pause_download()?;
            Ok(true)
        })
    })
}

/// Resumes a paused or interrupted verified download.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeResumeDownload(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jstring {
    guard_json(&mut env, |_| {
        with_instance(handle, NativeUpdaterInstance::resume_download)
    })
}

/// Cancels the active operation or non-terminal update session.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeCancelSession(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    reason: JString<'_>,
) -> jstring {
    guard_json(&mut env, |env| {
        let reason_opt = if reason.is_null() {
            None
        } else {
            read_string(env, &reason).ok().filter(|s| !s.is_empty())
        };
        with_instance(handle, |inst| inst.cancel_session(reason_opt))
    })
}

/// Marks the verified artifact as handed off to Android's `PackageInstaller`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeMarkInstallationPending(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    session_id: JString<'_>,
) -> jstring {
    guard_json(&mut env, |env| {
        let sid = match read_string(env, &session_id) {
            Ok(s) => s,
            Err(err) => return BridgeResponse::<bool>::err_json(err),
        };
        with_instance(handle, |inst| {
            inst.mark_installation_pending(&sid)?;
            Ok(true)
        })
    })
}

/// Marks installation as completed after Android confirms success.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeMarkInstallationCompleted(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    session_id: JString<'_>,
) -> jstring {
    guard_json(&mut env, |env| {
        let sid = match read_string(env, &session_id) {
            Ok(s) => s,
            Err(err) => return BridgeResponse::<bool>::err_json(err),
        };
        with_instance(handle, |inst| {
            inst.mark_installation_completed(&sid)?;
            Ok(true)
        })
    })
}

/// Marks installation as failed or cancelled by the user.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeMarkInstallationFailed(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    session_id: JString<'_>,
    reason: JString<'_>,
) -> jstring {
    guard_json(&mut env, |env| {
        let sid = match read_string(env, &session_id) {
            Ok(s) => s,
            Err(err) => return BridgeResponse::<bool>::err_json(err),
        };
        let msg = read_string(env, &reason).unwrap_or_else(|_| "installation failed".to_owned());
        with_instance(handle, |inst| {
            inst.mark_installation_failed(&sid, &msg)?;
            Ok(true)
        })
    })
}

/// Recovers interrupted persisted sessions after process death or restart.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeRecoverSessions(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jstring {
    guard_json(&mut env, |_| {
        with_instance(handle, NativeUpdaterInstance::recover_sessions)
    })
}

/// Removes expired, abandoned, or corrupt persisted session files.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeCleanupExpiredSessions(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jstring {
    guard_json(&mut env, |_| {
        with_instance(handle, NativeUpdaterInstance::cleanup_expired_sessions)
    })
}

/// Returns the current lifecycle state string.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeGetState(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jstring {
    guard_json(&mut env, |_| {
        with_instance(handle, |inst| Ok(inst.current_state()))
    })
}

/// Returns the latest available update metadata DTO, if any.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeGetAvailableUpdate(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jstring {
    guard_json(&mut env, |_| {
        with_instance(handle, |inst| Ok(inst.available_update()))
    })
}

/// Returns the verified artifact DTO staged for installation handoff, if any.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeGetVerifiedArtifact(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jstring {
    guard_json(&mut env, |_| {
        with_instance(handle, |inst| Ok(inst.verified_artifact()))
    })
}

/// Exports the current anti-replay watermark for encrypted Android storage.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativeExportAntiReplayState(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jstring {
    guard_json(&mut env, |_| {
        with_instance(handle, |inst| Ok(inst.export_anti_replay_state()))
    })
}

/// Polls ordered event envelopes with sequence strictly greater than `after_sequence`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_universalupdater_bridge_JniRustBridge_nativePollEvents(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    after_sequence: jlong,
    max_events: jint,
) -> jstring {
    guard_json(&mut env, |_| {
        with_instance(handle, |inst| {
            Ok(inst.poll_events(after_sequence.max(0) as u64, max_events.max(1) as usize))
        })
    })
}
