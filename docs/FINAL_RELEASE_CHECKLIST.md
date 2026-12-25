# Final Release Checklist (Phase 13)

## Completed (Static / Automated in Container)
- [x] Independent package boundaries verified across Rust, Android, Flutter/Dart, and Apple SPM (`node scripts/validate-packages.mjs`).
- [x] Exactly 84 base themes (`80` shipped + `4` built-in), 38 migration keys, zero collisions, and 5-copy SHA-256 parity verified.
- [x] `No Way Home` `SYSTEM`, `LIGHT`, `DARK`, `THIRD` variants and all 5 composited WCAG `>= 4.5:1` ratios verified.
- [x] Zero secret patterns detected across source, scripts, and CI workflows.
- [x] Least-privilege CI permissions (`contents: read`) and non-auto-publishing release workflow verified.
- [x] Phase 13 defects `QA-001`–`QA-004` fixed and regression test `QA-005` added.
- [x] Documentation suite complete (`REQUIREMENTS_TRACEABILITY.md`, `FINAL_QA_REPORT.md`, `RELEASE_READINESS.md`, `SUPPORTED_PLATFORMS.md`, `KNOWN_LIMITATIONS.md`).

## Pending (Required Before Changing Verdict to `RELEASE-READY`)
- [ ] Execute `ci.yml` across `rust-core`, `universal-themes`, `desktop-windows-and-linux`, `apple-xcframework-and-swift`, `android-jni-build`, and `android-library`.
- [ ] Commit `Cargo.lock` + `deny.toml`, pin GitHub Action SHAs, and pass `cargo audit` + `cargo deny check advisories bans sources`.
- [ ] Generate `flutter/universal_updater/lib/src/rust/` via `bash scripts/generate-flutter-bindings.sh` and run `flutter analyze` / `flutter test`.
- [ ] Run `cargo test --release -p universal-updater-core --test perf_benchmarks_phase11 -- --ignored --nocapture` and record actual Phase 11 runtime baselines/results & binary sizes.
- [ ] Run `.github/workflows/release-packages.yml` (`workflow_dispatch`) to stage `.crate` / AAR / XCFramework / `SHA256SUMS.txt` artifacts and verify checksums.
- [ ] Complete hardware/emulator smoke tests on Android, iOS/macOS, Windows 10/11, and Linux desktop.
- [ ] Obtain explicit maintainer authorization before publishing either SDK.
