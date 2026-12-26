# Rust Validation Report

## Final Verdict: **PASS** (Rust Workspace on `x86_64-unknown-linux-gnu`)

All six Rust workspace crates passed formatting, locked metadata resolution, strict Clippy lints (`--all-targets --all-features -- -D warnings`), all unit/integration/contract test suites (`101` passed, `0` failed, `4` ignored release benchmarks, `0` doc-tests), debug and release builds, and Rustdoc generation (`RUSTDOCFLAGS="-D warnings" --all-features --no-deps`).

*(Note: Individual crate test commands were executed sequentially under `CARGO_BUILD_JOBS=1`, `CARGO_INCREMENTAL=0`, and `CARGO_PROFILE_DEV_DEBUG=0` to stay within the container's `4.0Gi` RAM-backed `overlayfs` limit; workspace-wide `fmt`, `metadata`, `clippy`, `build`, `build --release`, and `doc` all ran across the entire workspace in single commands.)*

---

## 1. Environment & Toolchain Versions

- **Host triple:** `x86_64-unknown-linux-gnu`
- **CPU / Memory:** `4` cores, `4.0Gi` RAM, `0B` swap (`504G` virtual fs cap on `/` and `/tmp`)
- **Filesystem:** `overlayfs` (with RAM-backed `shared` usage for `/tmp`)
- **Rust / Cargo:**
  - `rustc 1.101.0 (4fe83d837 2026-12-22)`
  - `cargo 1.101.0 (6b5fa4792 2026-12-16)`
  - `rustfmt 1.12.0-stable (4fe83d837d 2026-12-22)`
  - `clippy 0.1.101 (4fe83d837d 2026-12-22)`
- **C Toolchain:** `gcc 12.2.0-14+deb12u1` (`cc`, `ld`, `make`, `libc6-dev`)
- **Build configuration:** `CARGO_TARGET_DIR=/tmp/uu-target`, `CARGO_BUILD_JOBS=1`, `CARGO_INCREMENTAL=0`, `CARGO_PROFILE_DEV_DEBUG=0` (debug/test/clippy)

## 2. Workspace & Crate Inventory

| Crate | Version | Crate Types | Optional Features | Purpose |
| --- | --- | --- | --- | --- |
| `universal-updater-core` | `0.1.0` | `rlib` | `signing`, `test-insecure-http` | Shared update engine core (`unsafe_code = "forbid"`) |
| `universal-updater-jni` | `0.1.0` | `cdylib`, `rlib` | `test-insecure-http` | Android JNI bridge (`unsafe_code = "allow"` for exports) |
| `universal-updater-flutter` | `0.1.0` | `cdylib`, `rlib` | `frb`, `test-insecure-http` | `flutter_rust_bridge` v2 Rust bridge (`unsafe_code = "forbid"`) |
| `universal-updater-apple` | `0.1.0` | `staticlib`, `cdylib`, `rlib` | `uniffi`, `test-insecure-http` | UniFFI v0.28 Apple bridge (`unsafe_code = "forbid"`) |
| `universal-updater-desktop` | `0.1.0` | `rlib` | `test-insecure-http` | Desktop integration SDK (`unsafe_code = "forbid"`) |
| `universal-themes-core` | `0.1.0` | `rlib` | *(none)* | Independent 84-theme catalogue & WCAG contrast SDK (`unsafe_code = "forbid"`) |

`cargo metadata --locked --format-version 1`: `6` workspace members, `226` resolved packages.

## 3. Lockfile Status

- **Path:** `Cargo.lock` (`72,608` bytes / `71K`)
- **SHA-256:** `ffece3c62764d735c7cf69ed8995a4e1950cd0cba387c223434b0486528be745`
- **Reproducibility:** Every `cargo` check, test, clippy, build, doc, and metadata command succeeded with `--locked`.
- **Action needed:** Commit `Cargo.lock` to version control (this container has no `.git` history). Dependency vulnerability scanning (`cargo audit` / `cargo deny`) is intentionally deferred to the final independent security audit.

## 4. Previous Filesystem Failure & Root Cause

During the earlier full validation run, compiling all workspace crates with default parallelism and full DWARF debug info caused `RPC::DEADLINE_EXCEEDED` followed by an unresponsive `overlayfs` mount.

**Confirmed root cause:** `/tmp` is backed by RAM (`shared` memory in `free -h`). With default debuginfo + incremental caches, `/tmp/uu-target/debug` grew to `1.7G` (`shared: 2.4Gi` of `4.0Gi` total RAM, `0B` swap), leaving only `1.3Gi` available memory.

**Mitigation that resolved it:**
- Set `CARGO_BUILD_JOBS=1`, `CARGO_INCREMENTAL=0`, and `CARGO_PROFILE_DEV_DEBUG=0` (reduced `/tmp/uu-target` from `1.7G` to `351M`–`1.1G` with `1.9Gi`–`2.6Gi` available RAM).
- Freed `/tmp/uu-target/debug` after debug build, tests, Clippy, and Rustdoc completed, before running the thin-LTO `--release` build (`359M` release output, `2.5Gi` RAM remaining).

## 5. Previous Modifications Inspected

Because `.git` is absent in this imported container, `git diff` could not enumerate all 18 historical edits. The three explicitly reported fixes were inspected directly and confirmed present and working:

1. `crates/universal-updater-core/tests/providers_phase8.rs:529` — uses `let generic = parse_generic_feed_json(...)` (avoids reserved Rust 2024 keyword `gen`).
2. `crates/universal-updater-core/tests/perf_benchmarks_phase11.rs:209-226` — `bench_streaming_file_sha256_16mib` is `#[tokio::test] async fn` with `compute_file_sha256(&path).await.unwrap()`.
3. `crates/universal-updater-desktop/tests/security_phase10.rs:43` — `VerifiedUpdateArtifact` uses `app_id: "com.example.desktop".to_owned()`.

## 6. Commands Executed & Exact Exit Statuses

| Stage | Command | Exit Status | Duration / Notes |
| --- | --- | --- | --- |
| A | `cargo fmt --all -- --check` | `0` | Clean |
| B | `cargo metadata --locked --format-version 1` | `0` | `6` members, `226` packages |
| C | `cargo test --locked -p universal-themes-core --all-targets --all-features` | `0` | `10.02s` (`6` passed) |
| C | `cargo test --locked -p universal-themes-core --doc --all-features` | `0` | `0.11s` (`0` doc-tests) |
| C | `cargo test --locked -p universal-updater-core --all-features` | `0` | Verified after Phase 9 fixes (`76` passed, `4` ignored) |
| C | `cargo test --locked -p universal-updater-desktop --all-targets --all-features` | `0` | `1m 29s` (`9` passed) |
| C | `cargo test --locked -p universal-updater-desktop --doc --all-features` | `0` | `0.19s` (`0` doc-tests) |
| C | `cargo test --locked -p universal-updater-jni --all-targets --all-features` | `0` | `14.31s` (`3` passed) |
| C | `cargo test --locked -p universal-updater-jni --doc --all-features` | `0` | `0.20s` (`0` doc-tests) |
| C | `cargo test --locked -p universal-updater-flutter --all-targets --all-features` | `0` | `40.45s` (`4` passed; `frb` enabled) |
| C | `cargo test --locked -p universal-updater-flutter --doc --all-features` | `0` | `0.21s` (`0` doc-tests) |
| C | `cargo test --locked -p universal-updater-apple --all-targets --all-features` | `0` | `43.87s` (`3` passed; `uniffi` enabled) |
| C | `cargo test --locked -p universal-updater-apple --doc --all-features` | `0` | `0.23s` (`0` doc-tests) |
| D | `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings` | `0` | `1m 28s` (`0` warnings) |
| E | `cargo build --locked --workspace` | `0` | `16.71s` |
| E | `cargo build --locked --workspace --release` | `0` | `3m 30s` (thin LTO, `strip = "symbols"`) |
| F | `RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --all-features --no-deps` | `0` | `1m 46s` (`15M` docs, `0` warnings) |

### Release Artifact Sizes (`x86_64-unknown-linux-gnu`)

- `libuniversal_themes_core.rlib`: `2.2M`
- `libuniversal_updater_core.rlib`: `9.7M`
- `libuniversal_updater_desktop.rlib`: `2.3M`
- `libuniversal_updater_jni.rlib` / `.so`: `6.6M` / `4.4M`
- `libuniversal_updater_flutter.rlib` / `.so`: `5.7M` / `461K`
- `libuniversal_updater_apple.rlib` / `.so` / `.a`: `5.7M` / `461K` / `64M`

## 7. Test Counts & Failures

| Crate | Target / Suite | Passed | Failed | Ignored |
| --- | --- | ---: | ---: | ---: |
| `universal-themes-core` | `tests/themes_conformance.rs` | `6` | `0` | `0` |
| `universal-updater-core` | `tests/core_unit_and_security.rs` | `13` | `0` | `0` |
| `universal-updater-core` | `tests/download_engine_phase2.rs` | `13` | `0` | `0` |
| `universal-updater-core` | `tests/orchestration_phase3.rs` | `12` | `0` | `0` |
| `universal-updater-core` | `tests/perf_benchmarks_phase11.rs` | `2` | `0` | `4` |
| `universal-updater-core` | `tests/provider_and_download.rs` | `7` | `0` | `0` |
| `universal-updater-core` | `tests/providers_phase8.rs` | `4` | `0` | `0` |
| `universal-updater-core` | `tests/security_phase10.rs` | `10` | `0` | `0` |
| `universal-updater-core` | `tests/security_phase9.rs` | `15` | `0` | `0` |
| `universal-updater-desktop` | `tests/desktop_integration.rs` | `6` | `0` | `0` |
| `universal-updater-desktop` | `tests/security_phase10.rs` | `3` | `0` | `0` |
| `universal-updater-jni` | `tests/jni_bridge_contract.rs` | `3` | `0` | `0` |
| `universal-updater-flutter` | `tests/flutter_bridge_contract.rs` | `4` | `0` | `0` |
| `universal-updater-apple` | `tests/apple_bridge_contract.rs` | `3` | `0` | `0` |
| All 6 crates | Unit tests (`src/lib.rs`) & doc-tests | `0` | `0` | `0` |
| **Total** | | **`101`** | **`0`** | **`4`** |

*(Note: `provider_and_download::github_provider_handles_stable_prerelease_and_errors` took ~`90.02s` due to mock retry/timeout backoff.)*

## 8. Defects Fixed

See [`docs/PHASE9_REGRESSION_FIXES.md`](./PHASE9_REGRESSION_FIXES.md) for full root-cause details:

1. Fixed `perm-session.json` -> `perm-session.session.json` in `security_phase9::quarantine_and_session_files_use_private_permissions`.
2. Fixed `symlink-session.json` -> `symlink-session.session.json` in `security_phase9::rejects_symlinks_across_hashing_integrity_recovery_and_session_store`, and extracted `check_session_dir_not_symlink` in `crates/universal-updater-core/src/session.rs` so `load()` and `delete()` reject symlinked session directories consistently with `save()` and `list()`.
3. Removed `.trim()` from strict `Version::parse` in `crates/universal-updater-core/src/version.rs` (kept in `Version::parse_tag`) and added explicit empty/length/whitespace/control-char checks prior to the leading-`v` check.
4. Fixed `dup-corrupt.json` -> `dup-corrupt.session.json` in `security_phase9::recovery_merges_anti_replay_and_rejects_replayed_or_corrupt_sessions` and strengthened outcome assertions.

## 9. Regression Tests Added

- `security_phase9::rejects_expired_future_malformed_metadata_replay_and_downgrade`: trailing newlines (`\n`, `\r\n`, prerelease `\n`), leading whitespace/tabs/newlines, trailing spaces/tabs, `"v1.0.0\n"`, JSON deserialization rejection, and valid standard/4-part/prerelease/build-metadata SemVer acceptance.
- `core_unit_and_security::invalid_versions_are_rejected`: added trailing newline, leading whitespace, and trailing space/tab cases.
- `security_phase9::rejects_symlinks_across_hashing_integrity_recovery_and_session_store`: added symlinked session directory rejection checks across `load()`, `list()`, and `delete()`.
- `security_phase9::recovery_merges_anti_replay_and_rejects_replayed_or_corrupt_sessions`: explicitly asserts both `stale-seq-1` and `dup-corrupt` are discarded.

## 10. CI Workflow Validation

Reviewed `.github/workflows/ci.yml` and `.github/workflows/release-packages.yml`:

- Both set least-privilege top-level `permissions: contents: read`.
- Neither auto-publishes (`release-packages.yml` stages `.crate` tarballs and `SHA256SUMS.txt` via `actions/upload-artifact@v4` with `--no-verify --allow-dirty`).
- **Follow-up once `Cargo.lock` is committed:** add `--locked` to workspace `cargo clippy` / `cargo test` / `cargo build` / `cargo doc` steps (currently only `cargo install` commands use `--locked`), and consider testing `--all-features` (to exercise `frb` and `uniffi`) in `rust-core`. Left unmodified here so CI does not break before `Cargo.lock` is committed.

## 11. Checks Unavailable & Remaining Blockers

- Native platform validations remain pending on appropriate runners: Android NDK/Gradle/emulator, Apple XCFramework/Xcode/Swift, Flutter Dart package + `flutter_rust_bridge_codegen`, and native Windows/Linux graphical desktop runtime checks.
- Phase 11 ignored release benchmarks (`perf_benchmarks_phase11.rs`, 4 tests) were not executed.
- Final independent security audit, `cargo audit`, `cargo deny`, and `deny.toml` remain deferred as the final overall project task.
- No `.git` history exists in this container; `Cargo.lock` and all source/doc edits must be synced/committed externally.

## 12. Completion Gate

- Formatting (`cargo fmt --all -- --check`): **PASS**
- Locked metadata (`cargo metadata --locked --format-version 1`): **PASS**
- Full workspace Clippy (`--all-targets --all-features -D warnings`): **PASS**
- All 6 workspace crate test suites (`101` passed, `0` failed, `4` ignored): **PASS**
- Debug & release workspace builds (`--locked`): **PASS**
- Documentation (`RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --all-features --no-deps`): **PASS**
- Lockfile validation (`--locked` across all commands): **PASS**

**Overall Rust Validation Verdict: `PASS`**
