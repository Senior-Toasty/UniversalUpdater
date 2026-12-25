# Release Guide (No Auto-Publishing)

Both SDKs are released **independently** using separate Semantic Versions and Git tag prefixes:

- UniversalUpdater: `universal-updater-vX.Y.Z`
- Universal Themes: `universal-themes-vX.Y.Z`

## Pre-Release Checklist

1. Run `node scripts/validate-packages.mjs` and confirm zero errors (84 themes, 5 catalog copies, WCAG >= 4.5:1, zero cross-dependencies).
2. Update the target SDK's version metadata only:
   - UniversalUpdater: `/Cargo.toml` `[workspace.package].version`, `android/gradle.properties` (`universalUpdaterVersion`), `flutter/universal_updater/pubspec.yaml`, `crates/universal-updater-core/CHANGELOG.md`.
   - Universal Themes: `crates/universal-themes-core/Cargo.toml` `version`, `android/gradle.properties` (`universalThemesVersion`), `flutter/universal_themes/pubspec.yaml`, `crates/universal-themes-core/CHANGELOG.md`.
3. Confirm CI passes across `rust-core`, `universal-themes`, `desktop-windows-and-linux`, `apple-xcframework-and-swift`, and `android-jni-build`/`android-library`.
4. Trigger `.github/workflows/release-packages.yml` manually (or push the scoped tag) to stage `.crate` archives and `SHA256SUMS.txt` artifacts for review.
5. **Do not publish** to crates.io, Maven Central, pub.dev, or GitHub Releases without explicit maintainer authorization.
