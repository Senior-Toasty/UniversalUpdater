# Supported Platforms Status (Phase 13 Evidence)

> Status reflects **verified evidence only**. Compilation on a host does not imply runtime or hardware validation.

| Platform / Target | Compilation | Unit Tests | Integration Tests | Hardware / GUI Tests | Unsupported / Deferred Features |
| --- | --- | --- | --- | --- | --- |
| Rust Core (`universal-updater-core`, `x86_64` / `aarch64`) | Not run here (CI configured) | Not run here (CI configured) | Not run here (CI configured) | N/A | Parallel multi-range segmented downloads |
| Rust Themes (`universal-themes-core`, `x86_64` / `aarch64`) | Not run here (CI configured) | Not run here (Node parity PASS) | Not run here (CI configured) | N/A | UI widget rendering (intentionally host-owned) |
| Android (`arm64-v8a`, `armeabi-v7a`, `x86_64`, `x86`, API `26–35`) | Not run here (CI configured) | Not run here (CI configured) | Not run here (CI configured) | Not run | Android < API 26; silent self-install |
| Flutter / Dart (`universal_themes`) | Not run here | Not run here | Not run here | Not run | No Flutter SDK `rootBundle` plugin wrapper yet |
| Flutter / Dart (`universal_updater`) | Blocked pending FRB codegen | Not run here | Not run here | Not run | `lib/src/rust/` bindings not yet generated |
| iOS / iPadOS (`15.0+`, `arm64`, simulator) | Not run here (macOS CI) | Not run here (macOS CI) | Not run here (macOS CI) | Not run | Direct binary self-install disallowed (App Store/TestFlight handoff only) |
| macOS (`12.0+`, `arm64` / `x86_64`) | Not run here (macOS CI) | Not run here (macOS CI) | Not run here (macOS CI) | Not run | Silent installer execution (Finder reveal & read-only signature checks only) |
| Windows (`10/11`, `x86_64`) | Not run here (Windows CI) | Not run here (Windows CI) | Not run here (Windows CI) | Not run | ARM64 Windows untested / not claimed |
| Linux (`x86_64`, host-built) | Not run here (Linux CI) | Not run here (Linux CI) | Not run here (Linux CI) | Not run | Silent execution; distro handoff differs across AppImage/deb/rpm/Flatpak/Snap |
