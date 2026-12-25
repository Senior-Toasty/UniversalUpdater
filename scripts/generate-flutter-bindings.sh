#!/usr/bin/env bash
set -euo pipefail

# Generates real flutter_rust_bridge v2 bindings from
# `crates/universal-updater-flutter/src/api.rs` into
# `flutter/universal_updater/lib/src/rust/`.
#
# Prerequisites:
#   - Rust toolchain
#   - Flutter/Dart SDK on PATH
#   - `cargo install flutter_rust_bridge_codegen --version "^2"`

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
CRATE_DIR="$REPO_ROOT/crates/universal-updater-flutter"

if ! command -v flutter_rust_bridge_codegen >/dev/null 2>&1; then
  echo "error: flutter_rust_bridge_codegen is required (cargo install flutter_rust_bridge_codegen --version '^2')" >&2
  exit 1
fi

mkdir -p "$REPO_ROOT/flutter/universal_updater/lib/src/rust"

cd "$CRATE_DIR"
flutter_rust_bridge_codegen generate --config-file flutter_rust_bridge.yaml

echo "Generated flutter_rust_bridge bindings in flutter/universal_updater/lib/src/rust/"
