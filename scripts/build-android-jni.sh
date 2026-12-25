#!/usr/bin/env bash
set -euo pipefail

# Builds `universal-updater-jni` for supported Android ABIs and places the
# compiled `.so` libraries directly under `android/universal-updater/src/main/jniLibs/`.
#
# Requirements:
#   - Rust toolchain with Android targets installed
#   - Android NDK (`ANDROID_NDK_HOME` configured)
#   - `cargo-ndk` (`cargo install cargo-ndk`)

OUT_DIR="android/universal-updater/src/main/jniLibs"
MIN_SDK="${ANDROID_MIN_SDK:-26}"

if ! command -v cargo-ndk >/dev/null 2>&1; then
  echo "error: cargo-ndk is required (install with: cargo install cargo-ndk)" >&2
  exit 1
fi

if [[ -z "${ANDROID_NDK_HOME:-}" ]]; then
  echo "error: ANDROID_NDK_HOME must point to an installed Android NDK" >&2
  exit 1
fi

mkdir -p "$OUT_DIR"

cargo ndk \
  -t arm64-v8a \
  -t armeabi-v7a \
  -t x86_64 \
  -t x86 \
  -p "$MIN_SDK" \
  -o "$OUT_DIR" \
  build --release -p universal-updater-jni

echo "Built Android JNI libraries into $OUT_DIR:"
find "$OUT_DIR" -name 'libuniversal_updater_jni.so' | sort
