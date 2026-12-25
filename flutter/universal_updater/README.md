# `universal_updater` (Flutter / Dart)

Independent Flutter package wrapper for the `universal-updater-flutter` Rust bridge. All update logic, networking, and cryptographic verification stay in Rust.

## Setup

1. Install `flutter_rust_bridge_codegen` v2 and the Flutter SDK.
2. Generate real Dart/Rust bindings from the repository root:
   ```bash
   bash scripts/generate-flutter-bindings.sh
   ```
3. Run `flutter pub get` and `flutter analyze`.
