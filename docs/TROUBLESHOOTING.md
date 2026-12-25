# Troubleshooting Guide

## UniversalUpdater

- **Signature verification rejected (`InvalidSignature` / `UntrustedKey`)**: Confirm the manifest's `key_id` is registered in `TrustedKeyStore` and not revoked/expired, and confirm canonical binary signing matches `docs/MANIFEST_SPEC.md` (domain separator `UNIVERSALUPDATER-MANIFEST-V1\0`, 29 bytes).
- **HTTPS / redirect errors**: Production builds enforce TLS 1.2+ and `https_only`. Cross-origin redirects strip authentication headers (`Authorization`, `PRIVATE-TOKEN`, custom headers) and block HTTPS→HTTP downgrades.
- **Android missing native `.so`**: Run `bash scripts/build-android-jni.sh` to populate `android/universal-updater/src/main/jniLibs/` for `arm64-v8a`, `armeabi-v7a`, `x86_64`, and `x86`.
- **Android `PackageInstaller` permission/signature failures**: Verify host app declares `REQUEST_INSTALL_PACKAGES` where permitted and target APK signing certificate matches the installed app.
- **Flutter missing generated bindings**: Run `bash scripts/generate-flutter-bindings.sh` after installing `flutter_rust_bridge_codegen` v2.
- **Apple App Store rejection on iOS**: Never enable direct binary downloads on iOS/iPadOS App Store builds; rely on `UniversalUpdater`'s App Store / TestFlight handoff.

## Universal Themes

- **Missing theme ID after upgrade**: Call `catalog.migrateId(savedId)` (Rust: `migrate_id`, Swift: `migrateID`) to resolve any of the 38 legacy aliases in `palette_dedup_map.json`.
- **Catalog parity failure**: Run `node scripts/validate-packages.mjs`. Never edit bundled copies under `crates/`, `android/`, `themes/apple/`, or `flutter/` independently of `themes/catalog/*.json`.
- **No Way Home Third mode looks dark**: By specification, Third mode is a dark color scheme (`isDark = true`) rendered over `#E72020` red; do not switch it to a light-mode surface palette.
