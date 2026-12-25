# Supported Platform & Version Compatibility Matrix

## 1. Platform & Architecture Support

| Platform | UniversalUpdater | Universal Themes | Architectures / Targets | Minimum Version | Verification Status |
| --- | --- | --- | --- | --- | --- |
| Rust (Linux/Windows/macOS) | `universal-updater-core`, `universal-updater-desktop` | `universal-themes-core` | `x86_64`, `aarch64` (host-built) | Rust `1.85` (Edition 2024) | Wired into CI; not built locally (no `rustc`/`cargo` in container) |
| Android | `io.universalupdater:universal-updater` (+ optional `-compose`) | `io.universalthemes:universal-themes` | `arm64-v8a`, `armeabi-v7a`, `x86_64`, `x86` | API `26` (compileSdk `35`, targetSdk `35`) | Wired into CI; NDK/Gradle unavailable locally |
| Flutter / Dart | `universal_updater` (requires FRB codegen) | `universal_themes` | Android, iOS, macOS, Linux, Windows | Dart `>=3.4.0`, Flutter `>=3.22.0` | Package manifests created; Dart/Flutter SDK unavailable locally |
| iOS / iPadOS | `UniversalUpdater` (+ optional `UniversalUpdaterUI`) | `UniversalThemes` | `arm64`, `arm64`/`x86_64` simulator | iOS `15.0` | Wired into macOS CI; Xcode unavailable locally |
| macOS | `UniversalUpdater`, `universal-updater-desktop` | `UniversalThemes` | `arm64`, `x86_64` | macOS `12.0` | Wired into macOS CI; Xcode unavailable locally |

> **Honesty note**: Untested OS/architecture combinations (e.g., FreeBSD, RISC-V, watchOS, tvOS, Android < API 26, Windows ARM64) are **not** claimed as supported.

## 2. Independent SDK Compatibility Matrix

| UniversalUpdater | Universal Themes | Compatible | Notes |
| --- | --- | --- | --- |
| `0.1.x` | Not installed | Yes | Updater has zero theme dependency |
| Not installed | `0.1.x` | Yes | Themes has zero updater dependency |
| `0.1.x` | `0.1.x` | Yes | Independent artifacts; no shared mutable state |

## 3. Apple Distribution Restrictions

- **iOS / iPadOS**: Direct binary download and self-installation are disallowed by App Store policy; `UniversalUpdater` exposes honest App Store/TestFlight handoff behavior only.
- **macOS**: Verified artifacts are revealed in Finder or inspected with read-only code-signature checks; installers are never silently executed.
