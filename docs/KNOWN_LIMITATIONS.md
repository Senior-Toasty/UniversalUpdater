# Known Limitations (Phase 13)

1. **Unavailable toolchains in build container**: `rustc`, `cargo`, `gradle`, `java`, `swift`, `xcodebuild`, `dart`, and `flutter` are absent here. All compiled builds, runtime tests, and performance benchmarks must run on CI or native developer hosts.
2. **No Git repository / commit SHA**: Container directory is not initialized as a Git repo (`fatal: not a git repository`), so no commit hash can be recorded.
3. **Supply-chain audit pending (`SEC-017`)**: `Cargo.lock` and `deny.toml` are not yet committed, and `cargo audit` / `cargo deny` have not been run.
4. **Flutter `universal_updater` bindings pending**: `flutter/universal_updater/lib/src/rust/` must be generated via `bash scripts/generate-flutter-bindings.sh` on a host with Flutter and `flutter_rust_bridge_codegen` v2.
5. **Flutter `universal_themes` pure-Dart asset loading**: JSON files live in `flutter/universal_themes/assets/catalog/` and are passed via `ThemeCatalog.fromJson(...)` (no Flutter `flutter: assets:` plugin wrapper yet).
6. **Platform install boundaries**: iOS/iPadOS App Store builds forbid direct binary downloads/self-install; macOS, Windows, and Linux never silently execute downloaded installers.
7. **Historical dedup report count**: Checked-in `themes/catalog/palette_dedup_map.json` has `38` keys (treated as runtime truth); older `docs/PALETTE_DEDUPE_REPORT.md` referenced `45`.
8. **Double SHA-256 verification on verified download path**: Intentional defense-in-depth trade-off (streaming hash in `download/mod.rs` plus final path check in `updater.rs`).
9. **Android Keystore fallback & `security-crypto` alpha pin**: See `docs/SECURITY_ACCEPTED_RISKS.md` for accepted/deferred risks.
10. **No parallel multi-range segmented downloads**: Single-stream resumable downloads only.
