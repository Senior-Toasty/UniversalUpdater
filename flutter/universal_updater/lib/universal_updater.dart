/// UniversalUpdater Flutter SDK.
///
/// All cryptographic verification, network requests, download engine logic,
/// anti-replay state, and lifecycle management live in the shared Rust crate
/// `universal-updater-flutter` / `universal-updater-core`.
///
/// Before compiling a Flutter application against this package, generate the
/// real `flutter_rust_bridge` v2 bindings into `lib/src/rust/` by running:
/// ```bash
/// bash scripts/generate-flutter-bindings.sh
/// ```
library universal_updater;

export 'src/updater_contract.dart';
