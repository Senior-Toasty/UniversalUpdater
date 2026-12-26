//! Optional `flutter_rust_bridge` v2 `StreamSinkBase` integration.
//!
//! Enabled strictly under `--features frb` when generating and compiling
//! Dart bindings with `flutter_rust_bridge_codegen`.

use tokio::sync::broadcast::error::RecvError;

use crate::dto::{FlutterBridgeError, FlutterEventEnvelope};
use crate::runtime::{FlutterInstanceHandle, global_registry};

/// Subscribes a `flutter_rust_bridge` v2 [`flutter_rust_bridge::for_generated::StreamSinkBase`]
/// to ordered update events until the updater handle is disposed or the Dart stream listener
/// cancels.
///
/// In `flutter_rust_bridge` v2, the concrete `StreamSink<T, Codec>` wrapper is generated inside
/// `src/frb_generated.rs` by `flutter_rust_bridge_codegen`; accepting `StreamSinkBase` here keeps
/// this crate compilable under `--features frb` before codegen runs.
pub async fn stream_events<C, E>(
    handle: FlutterInstanceHandle,
    sink: flutter_rust_bridge::for_generated::StreamSinkBase<FlutterEventEnvelope, C>,
    mut encode: E,
) -> Result<(), FlutterBridgeError>
where
    C: flutter_rust_bridge::BaseCodec,
    E: FnMut(FlutterEventEnvelope) -> C::Message,
{
    let instance = global_registry().get(handle).ok_or_else(|| {
        FlutterBridgeError::validation(format!("invalid or disposed updater handle: {handle}"))
    })?;
    let mut rx = instance.subscribe_events();
    loop {
        match rx.recv().await {
            Ok(env) => {
                if sink.add_raw(encode(env)).is_err() {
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
