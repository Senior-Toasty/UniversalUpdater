//! Optional `flutter_rust_bridge` v2 `StreamSink` integration.
//!
//! Enabled strictly under `--features frb` when generating and compiling
//! Dart bindings with `flutter_rust_bridge_codegen`.

use tokio::sync::broadcast::error::RecvError;

use crate::dto::{FlutterBridgeError, FlutterEventEnvelope};
use crate::runtime::{FlutterInstanceHandle, global_registry};

/// Subscribes a `flutter_rust_bridge` v2 `StreamSink` to ordered update events
/// until the updater handle is disposed or the Dart stream listener cancels.
pub async fn stream_events(
    handle: FlutterInstanceHandle,
    sink: flutter_rust_bridge::StreamSink<FlutterEventEnvelope>,
) -> Result<(), FlutterBridgeError> {
    let instance = global_registry().get(handle).ok_or_else(|| {
        FlutterBridgeError::validation(format!("invalid or disposed updater handle: {handle}"))
    })?;
    let mut rx = instance.subscribe_events();
    loop {
        match rx.recv().await {
            Ok(env) => {
                if sink.add(env).is_err() {
                    break;
                }
            }
            Err(RecvError::Lagged(skipped)) => {
                tracing::warn!(skipped, "flutter event stream subscriber lagged");
            }
            Err(RecvError::Closed) => break,
        }
    }
    Ok(())
}
