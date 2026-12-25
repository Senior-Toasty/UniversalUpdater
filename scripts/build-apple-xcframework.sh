#!/usr/bin/env bash
set -euo pipefail

# Builds `universal-updater-apple` for iOS, iPadOS (arm64 + simulator), and macOS
# (Apple Silicon + Intel), generates UniFFI Swift bindings, and packages all slices
# into `apple/Frameworks/UniversalUpdaterCore.xcframework`.
#
# Requirements (macOS host only):
#   - Xcode + Command Line Tools (`xcodebuild`, `lipo`)
#   - Rust stable toolchain with Apple targets installed
#   - `uniffi-bindgen` matching `uniffi = "0.28"`

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
BUILD_DIR="$REPO_ROOT/target/apple-xcframework"
OUT_XCFRAMEWORK="$REPO_ROOT/apple/Frameworks/UniversalUpdaterCore.xcframework"
GENERATED_SWIFT_DIR="$REPO_ROOT/apple/Sources/UniversalUpdaterCoreBindings"
HEADERS_DIR="$BUILD_DIR/headers"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "error: building an Apple XCFramework requires macOS with Xcode" >&2
  exit 1
fi

for cmd in rustup cargo lipo xcodebuild uniffi-bindgen; do
  if ! command -v "$cmd" >/dev/null 2>&1; then
    echo "error: missing required tool '$cmd'" >&2
    exit 1
  fi
done

TARGETS=(
  "aarch64-apple-ios"
  "aarch64-apple-ios-sim"
  "x86_64-apple-ios"
  "aarch64-apple-darwin"
  "x86_64-apple-darwin"
)

rustup target add "${TARGETS[@]}"

rm -rf "$BUILD_DIR" "$OUT_XCFRAMEWORK"
mkdir -p "$BUILD_DIR/ios-sim" "$BUILD_DIR/macos" "$HEADERS_DIR" "$GENERATED_SWIFT_DIR" "$(dirname "$OUT_XCFRAMEWORK")"

for target in "${TARGETS[@]}"; do
  echo "==> Building universal-updater-apple for $target"
  cargo build \
    --manifest-path "$REPO_ROOT/Cargo.toml" \
    -p universal-updater-apple \
    --features uniffi \
    --release \
    --target "$target"
done

# Create universal simulator and macOS static libraries.
lipo -create \
  "$REPO_ROOT/target/aarch64-apple-ios-sim/release/libuniversal_updater_apple.a" \
  "$REPO_ROOT/target/x86_64-apple-ios/release/libuniversal_updater_apple.a" \
  -output "$BUILD_DIR/ios-sim/libuniversal_updater_apple.a"

lipo -create \
  "$REPO_ROOT/target/aarch64-apple-darwin/release/libuniversal_updater_apple.a" \
  "$REPO_ROOT/target/x86_64-apple-darwin/release/libuniversal_updater_apple.a" \
  -output "$BUILD_DIR/macos/libuniversal_updater_apple.a"

# Generate UniFFI Swift bindings + C modulemap header from the macOS arm64 artifact.
uniffi-bindgen generate \
  --library "$REPO_ROOT/target/aarch64-apple-darwin/release/libuniversal_updater_apple.dylib" \
  --language swift \
  --out-dir "$BUILD_DIR/uniffi-out"

cp "$BUILD_DIR/uniffi-out"/*.swift "$GENERATED_SWIFT_DIR/"
cp "$BUILD_DIR/uniffi-out"/*.h "$HEADERS_DIR/"
cp "$BUILD_DIR/uniffi-out"/*.modulemap "$HEADERS_DIR/module.modulemap"

# Package real static XCFramework covering iOS/iPadOS device, simulator, and macOS.
xcodebuild -create-xcframework \
  -library "$REPO_ROOT/target/aarch64-apple-ios/release/libuniversal_updater_apple.a" -headers "$HEADERS_DIR" \
  -library "$BUILD_DIR/ios-sim/libuniversal_updater_apple.a" -headers "$HEADERS_DIR" \
  -library "$BUILD_DIR/macos/libuniversal_updater_apple.a" -headers "$HEADERS_DIR" \
  -output "$OUT_XCFRAMEWORK"

echo "Built XCFramework: $OUT_XCFRAMEWORK"
echo "Generated Swift bindings: $GENERATED_SWIFT_DIR"
