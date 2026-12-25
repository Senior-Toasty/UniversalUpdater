# Requirements Traceability Matrix (Phase 13)

> Verification statuses reflect **actual evidence available in this container** (static source review, Node.js catalog/WCAG/boundary validator, and security greps). Runtime compilation and test execution require CI/native hosts with Rust, Android SDK/NDK, Flutter/Dart, and Xcode/Swift toolchains.

## UniversalUpdater SDK (`0.1.0`)

| Requirement | Implementation Location | Associated Tests | Verification Status | Outstanding Issues |
| --- | --- | --- | --- | --- |
| Strict SemVer / 4-part version parsing & comparison | `crates/universal-updater-core/src/version.rs` | `universal-updater-core` unit/property tests; `perf_benchmarks_phase11.rs` | Static OK; runtime pending CI | Needs `cargo test` on Rust host |
| Release channels, mandatory/min-version, downgrade & replay protection | `src/policy.rs`, `src/manifest.rs`, `src/updater.rs`, `src/orchestrator.rs` | `tests/security_phase9.rs`, `tests/security_phase10.rs` | Static OK; runtime pending CI | Needs `cargo test` on Rust host |
| Ed25519 strict signature verification, key rotation & revocation | `src/security.rs`, `src/manifest.rs` | `tests/security_phase9.rs`, `tests/security_phase10.rs` | Static OK; runtime pending CI | Needs `cargo test` on Rust host |
| Providers: GitHub, GitLab, Generic HTTPS, Self-Hosted | `src/provider/{mod,http,github,gitlab,generic_https,self_hosted}.rs` | `tests/providers_phase8.rs`, `tests/security_phase10.rs` | Static OK; runtime pending CI | Needs HTTP integration tests on Rust host |
| Streaming download, pause/resume, cancel, SHA-256, recovery | `src/download/{mod,http,storage,integrity,progress}.rs` | `tests/download_engine_phase2.rs` | Static OK; runtime pending CI | Double SHA-256 kept intentionally for defense-in-depth |
| Durable session state persistence & restart recovery | `src/session.rs`, `src/orchestrator.rs` | `tests/orchestration_phase3.rs` | Static OK; runtime pending CI | Needs `cargo test` on Rust host |
| HTTPS/TLS 1.2+, redirect validation, credential redaction, SSRF blocks | `src/provider/http.rs`, `src/download/mod.rs`, `src/security.rs` | `tests/security_phase9.rs`, `tests/security_phase10.rs` | Static OK; runtime pending CI | Needs `cargo test` on Rust host |
| Android JNI, Kotlin SDK, Compose, WorkManager, `PackageInstaller` | `crates/universal-updater-jni/`, `android/universal-updater{,-compose}/` | `tests/jni_bridge_contract.rs`, `android/.../test/` | Static OK; runtime pending NDK/Gradle | Needs Android SDK/NDK + device tests |
| Flutter FRB v2 bridge & Dart package | `crates/universal-updater-flutter/`, `flutter/universal_updater/` | `tests/flutter_bridge_contract.rs` | Partial (contract package only) | **Blocker**: `lib/src/rust/` FRB bindings not generated yet |
| Apple UniFFI/XCFramework & Swift Package | `crates/universal-updater-apple/`, `apple/` | `tests/apple_bridge_contract.rs`, `apple/Tests/` | Static OK; runtime pending macOS/Xcode | Requires macOS CI runner |
| Desktop adapters (Windows, Linux, macOS compat) | `crates/universal-updater-desktop/` | `tests/desktop_integration.rs`, `tests/security_phase10.rs` | Static OK; runtime pending OS runners | Native Windows/Linux GUI checks unverified |
| Performance & release profile (`panic = "unwind"` preserved) | `Cargo.toml`, `crates/universal-updater-core/Cargo.toml`, `provider/http.rs`, `download/`, bridges, adapters | `tests/perf_benchmarks_phase11.rs` | Static OK; benchmarks pending CI | Runtime timings, RSS, binary sizes unmeasured |
| Independent packaging & Maven/Cargo metadata | `Cargo.toml`, `crates/universal-updater-*/Cargo.toml`, `android/universal-updater{,-compose}/build.gradle.kts`, `.github/workflows/release-packages.yml` | `scripts/validate-packages.mjs` | Static PASS (`0` errors) | `cargo package` & AAR staging pending CI |

## Universal Themes SDK (`0.1.0`)

| Requirement | Implementation Location | Associated Tests | Verification Status | Outstanding Issues |
| --- | --- | --- | --- | --- |
| Exact 84 base themes (`80` shipped + `4` built-ins), zero collisions | `themes/catalog/*.json`, `crates/universal-themes-core/src/lib.rs`, `android/universal-themes/`, `flutter/universal_themes/`, `themes/apple/` | `scripts/validate-packages.mjs`, `themes_conformance.rs`, `UniversalThemesTests.swift` | Static + Node PASS (`84/84`, `0` dups, `0` index mismatches) | Native Rust/Kotlin/Swift/Dart test runs pending toolchains |
| 38-key legacy migration map | `themes/catalog/palette_dedup_map.json` + all 4 SDK implementations | `scripts/validate-packages.mjs`, `themes_conformance.rs` | Static + Node PASS (`38/38`, `0` missing targets) | Historical `45` vs checked-in `38` discrepancy documented in `THEMES_SDK_SPEC.md` |
| No Way Home `SYSTEM`, `LIGHT`, `DARK`, `THIRD` variants | `themes/catalog/no_way_home_variants.json` + all 4 SDK implementations | `scripts/validate-packages.mjs`, `themes_conformance.rs`, `UniversalThemesTests.swift` | Static + Node PASS | Runtime tests pending toolchains |
| Composited WCAG `>= 4.5:1` Third-mode contrast | `Color`/`ThemeColor` (`withAlpha`, `compositeOver`, `contrastRatio`) across Rust/Kotlin/Swift/Dart | `scripts/validate-packages.mjs`, `themes_conformance.rs` | Node PASS (`4.54:1`, `4.55:1`, `11.81:1`, `15.06:1`, `11.13:1`) | Native unit test execution pending toolchains |
| Independent versioning & zero updater coupling | `crates/universal-themes-core/Cargo.toml`, `android/universal-themes/build.gradle.kts`, `flutter/universal_themes/pubspec.yaml`, `themes/apple/Package.swift` | `scripts/validate-packages.mjs` | Static + Node PASS (`0` cross-deps) | `cargo package` & AAR/SPM build pending CI |
| Snapshot import safety & size cap | `crates/universal-themes-core/src/lib.rs` (`MAX_SNAPSHOT_BYTES = 4 MiB`) | `snapshot_import_rejects_oversized_and_duplicate_ids` | Fixed in Phase 13; static OK | Pending `cargo test` |
