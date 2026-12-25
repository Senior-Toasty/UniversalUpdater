# Packaging, Distribution & Independent Versioning

`UniversalUpdater` and `Universal Themes` are packaged as **two completely independent SDKs** with zero cross-dependencies and independent Semantic Versions.

## 1. Package Inventory

### UniversalUpdater SDK (`0.1.0`)

| Platform | Package / Coordinate | Path | Release Tag |
| --- | --- | --- | --- |
| Rust Core | `universal-updater-core` | `crates/universal-updater-core` | `universal-updater-v0.1.0` |
| Rust Desktop | `universal-updater-desktop` | `crates/universal-updater-desktop` | `universal-updater-v0.1.0` |
| Rust JNI Bridge | `universal-updater-jni` | `crates/universal-updater-jni` | `universal-updater-v0.1.0` |
| Rust Flutter Bridge | `universal-updater-flutter` | `crates/universal-updater-flutter` | `universal-updater-v0.1.0` |
| Rust Apple Bridge | `universal-updater-apple` | `crates/universal-updater-apple` | `universal-updater-v0.1.0` |
| Android Core | `io.universalupdater:universal-updater:0.1.0` | `android/universal-updater` | `universal-updater-v0.1.0` |
| Android Compose (optional) | `io.universalupdater:universal-updater-compose:0.1.0` | `android/universal-updater-compose` | `universal-updater-v0.1.0` |
| Flutter / Dart | `universal_updater` (`publish_to: none`) | `flutter/universal_updater` | `universal-updater-v0.1.0` |
| Apple SPM | `UniversalUpdater` / `UniversalUpdaterUI` | `apple/Package.swift` | `universal-updater-v0.1.0` |

### Universal Themes SDK (`0.1.0`)

| Platform | Package / Coordinate | Path | Release Tag |
| --- | --- | --- | --- |
| Rust Core | `universal-themes-core` | `crates/universal-themes-core` | `universal-themes-v0.1.0` |
| Android Library | `io.universalthemes:universal-themes:0.1.0` | `android/universal-themes` | `universal-themes-v0.1.0` |
| Dart / Flutter | `universal_themes` (`publish_to: none`) | `flutter/universal_themes` | `universal-themes-v0.1.0` |
| Apple SPM | `UniversalThemes` | `themes/apple/Package.swift` | `universal-themes-v0.1.0` |

## 2. Independent Versioning Policy

- Both SDKs follow **Semantic Versioning (`MAJOR.MINOR.PATCH`)**.
- Releasing `Universal Themes` does **not** bump or require releasing `UniversalUpdater`, and vice versa.
- Android Maven versions are controlled independently in `android/gradle.properties` (`universalUpdaterVersion`, `universalThemesVersion`).
- Rust `universal-themes-core` declares its own explicit `version = "0.1.0"` rather than inheriting `version.workspace = true`.
- Breaking public API changes require a `MAJOR` bump (or `MINOR` pre-`1.0.0`) and a documented deprecation window.

## 3. Desktop Distribution Notes

- **Windows**: `x86_64` (WOW64-aware detection), `%LOCALAPPDATA%`/`%APPDATA%` storage, Task Scheduler 1.2 XML (`LeastPrivilege`), WinRT Toast notifications, `explorer.exe /select,` handoff.
- **Linux**: `x86_64` / `aarch64` depending on host build runner, XDG Base Directory paths, `0o700`/`0o600` owner-only temp files, `systemd --user` units, `notify-send --`. Distribution handoff differs across AppImage, Debian/Ubuntu (`deb_apt`), Fedora/RHEL (`rpm_dnf`), Flatpak, Snap, and archive reveal — none are auto-executed silently.
- **macOS**: Delegates to `universal-updater-apple` and `apple/` Swift Package (Gatekeeper/notarization-safe reveal, never bypassing macOS install restrictions).

## 4. Artifact Checksums & Non-Auto-Publishing

Use `.github/workflows/release-packages.yml` (`workflow_dispatch` or tag push) to stage `.crate` tarballs, catalog snapshots, and `SHA256SUMS.txt` without publishing automatically to crates.io, Maven Central, or pub.dev. Verify local integrity at any time with:

```bash
node scripts/validate-packages.mjs
```
