# Phase 9 Security Regression Fixes

## Overview

This document records the investigation, root-cause fixes, regression coverage, and targeted verification for the three failing tests discovered in `crates/universal-updater-core/tests/security_phase9.rs` (plus one related `.json` suffix mismatch found in the same test file).

**Status:** PASS (targeted Phase 9 and `universal-updater-core --all-features` scope).  
**Scope note:** This task did not rerun full multi-crate Rust validation, other platform SDKs (Android, Apple, Flutter, Desktop), performance benchmarks, or the final independent security audit.

## Environment & Toolchain

- **Host:** `x86_64-unknown-linux-gnu`
- **Rust / Cargo:** `rustc 1.101.0 (4fe83d837 2026-12-22)` / `cargo 1.101.0 (6b5fa4792 2026-12-16)` (`rustup --profile minimal --component rustfmt`)
- **Build configuration:** `CARGO_TARGET_DIR=/tmp/uu-target`, `CARGO_BUILD_JOBS=2`, `--locked`
- **Lockfile:** Existing `Cargo.lock` (`71K`) preserved unchanged.

## Failures Investigated & Fixes Applied

### 1. `quarantine_and_session_files_use_private_permissions`

- **Original error:** Panicked at `crates/universal-updater-core/tests/security_phase9.rs:984:10` with `Os { code: 2, kind: NotFound, message: "No such file or directory" }`.
- **Root cause:** Test path mismatch. `FileSessionStore::session_path` (`crates/universal-updater-core/src/session.rs:265-268`) writes files with the `.session.json` suffix (`{safe}.session.json`), whereas the test checked `sessions_dir.join("perm-session.json")`. Directory creation (`0o700`), atomic temp write/sync/rename (`0o600`), and quarantine file creation (`0o600`) were all functioning correctly.
- **Fix:** Updated the assertion path in `crates/universal-updater-core/tests/security_phase9.rs` from `perm-session.json` to `perm-session.session.json`. All private permission assertions (`0o700` dir, `0o600` session file, `0o600` quarantine files) remain intact.

### 2. `rejects_symlinks_across_hashing_integrity_recovery_and_session_store`

- **Original error:** Panicked at `crates/universal-updater-core/tests/security_phase9.rs:917:5` with `assertion failed: store.load(&sid).await.is_err()`.
- **Root cause:** Same test filename suffix mismatch (`symlink-session.json` instead of `symlink-session.session.json`). Because `FileSessionStore::load(&sid)` looks up `symlink-session.session.json`, it encountered `NotFound` and returned `Ok(None)` without exercising symlink detection (and `list()` / `delete()` ignored `symlink-session.json` for the same reason).
- **Additional hardening found during inspection:** `FileSessionStore::save` and `list` already rejected a symlinked session directory via `symlink_metadata(&self.dir)`, whereas `load` and `delete` did not check `self.dir` itself before operating on child paths.
- **Fix:**
  - Updated `crates/universal-updater-core/tests/security_phase9.rs` to create the symlink at `symlink-session.session.json`.
  - Extracted `check_session_dir_not_symlink` in `crates/universal-updater-core/src/session.rs` and called it consistently from `ensure_private_session_dir` (`save`), `load`, `list`, and `delete` so symlinked session directories are also rejected cleanly (while still returning `Ok(None)` / `Ok(vec![])` / `Ok(())` when the directory does not exist).
  - Added regression assertions in `rejects_symlinks_across_hashing_integrity_recovery_and_session_store` verifying that a symlinked session directory is rejected by `load`, `list`, and `delete`.

### 3. `rejects_expired_future_malformed_metadata_replay_and_downgrade`

- **Original error:** Panicked at `crates/universal-updater-core/tests/security_phase9.rs:487:5` with `assertion failed: Version::parse("1.0.0\n").is_err()`.
- **Root cause:** Genuine parser defect in `crates/universal-updater-core/src/version.rs`. `Version::parse` called `input.trim()` before forwarding to `parse_core`, silently stripping leading/trailing whitespace and control characters (`\n`, `\r`, `\t`, spaces). Because `FromStr` and `serde::Deserialize` both delegate to `Version::parse`, non-canonical version strings such as `"1.0.0\n"` or `" 1.0.0 "` were accepted instead of failing `parse_core`'s `c.is_whitespace() || c.is_control()` check.
- **Fix:**
  - Removed `input.trim()` from `Version::parse` in `crates/universal-updater-core/src/version.rs` while preserving `trim()` in `Version::parse_tag` (used strictly for external provider release tags).
  - Added explicit `input.is_empty()`, `input.len() > MAX_VERSION_LEN`, and `input.chars().any(|c| c.is_whitespace() || c.is_control())` checks in `Version::parse` prior to the leading `v`/`V` check so malformed strings fail fast without echoing control characters into error messages.
  - Added regression coverage for trailing newlines (`"1.0.0\n"`, `"1.0.0\r\n"`, `"1.0.0-alpha.1\n"`), leading whitespace (`" 1.0.0"`, `"\t1.0.0"`, `"\n1.0.0"`), trailing spaces/tabs (`"1.0.0 "`, `"1.0.0\t"`), `"v1.0.0\n"`, JSON deserialization rejection (`"\"1.0.0\\n\""`, `"\" 1.0.0 \""`), and valid standard/4-part/prerelease/build-metadata SemVer (`"1.0.0"`, `"1.9.9.1"`, `"2.0.0-beta.1"`, `"1.0.0+build.42"`, `"2.0.0-alpha.1+exp.sha.5114f85"`).

### Related Fix in `security_phase9.rs`

- `recovery_merges_anti_replay_and_rejects_replayed_or_corrupt_sessions` (`crates/universal-updater-core/tests/security_phase9.rs:1089`) had the same suffix bug: it wrote `dup-corrupt.json` instead of `dup-corrupt.session.json`, so the corrupt duplicate-key session file was never scanned by `FileSessionStore::list()`.
- Fixed the filename to `dup-corrupt.session.json` and strengthened assertions to explicitly verify that both `stale-seq-1` and `dup-corrupt` appear as discarded outcomes.

## Files Changed

- `crates/universal-updater-core/src/version.rs`
- `crates/universal-updater-core/src/session.rs`
- `crates/universal-updater-core/tests/security_phase9.rs`
- `crates/universal-updater-core/tests/core_unit_and_security.rs`
- `docs/PHASE9_REGRESSION_FIXES.md` (new)
- `PROGRESS.md`
- `HANDOFF.md`

## Exact Verification Commands & Results

All commands executed with `CARGO_TARGET_DIR=/tmp/uu-target` and `CARGO_BUILD_JOBS=2`:

| Command | Exit Status | Result |
| --- | --- | --- |
| `cargo test --locked -p universal-updater-core --test security_phase9 quarantine_and_session_files_use_private_permissions -- --exact` | `0` | `1 passed; 0 failed; 14 filtered out` (0.01s) |
| `cargo test --locked -p universal-updater-core --test security_phase9 rejects_symlinks_across_hashing_integrity_recovery_and_session_store -- --exact` | `0` | `1 passed; 0 failed; 14 filtered out` (0.00s) |
| `cargo test --locked -p universal-updater-core --test security_phase9 rejects_expired_future_malformed_metadata_replay_and_downgrade -- --exact` | `0` | `1 passed; 0 failed; 14 filtered out` (0.19s) |
| `cargo test --locked -p universal-updater-core --test security_phase9` | `0` | `15 passed; 0 failed; 0 ignored` (0.24s) |
| `cargo test --locked -p universal-updater-core --all-features` | `0` | `76 passed; 0 failed; 4 ignored` (`0` doc-tests) |
| `cargo fmt --all -- --check` | `0` | Clean |

### `universal-updater-core --all-features` Breakdown

- `src/lib.rs` unit tests: `0 passed; 0 failed`
- `tests/core_unit_and_security.rs`: `13 passed; 0 failed` (0.11s)
- `tests/download_engine_phase2.rs`: `13 passed; 0 failed` (0.54s)
- `tests/orchestration_phase3.rs`: `12 passed; 0 failed` (0.66s)
- `tests/perf_benchmarks_phase11.rs`: `2 passed; 0 failed; 4 ignored` (0.04s)
- `tests/provider_and_download.rs`: `7 passed; 0 failed` (90.02s — `github_provider_handles_stable_prerelease_and_errors` ran >60s)
- `tests/providers_phase8.rs`: `4 passed; 0 failed` (0.13s)
- `tests/security_phase10.rs`: `10 passed; 0 failed` (0.17s)
- `tests/security_phase9.rs`: `15 passed; 0 failed` (0.25s)
- Doc-tests: `0 passed; 0 failed`

## Remaining Limitations

- Tests for `universal-updater-desktop`, `universal-updater-jni`, `universal-updater-flutter`, and `universal-updater-apple`, workspace-wide Clippy (`--all-features`), release builds, and Rustdoc generation remain outside the scope of this targeted fix task.
- Non-Unix filesystem permission/symlink behavior requires verification on Windows hosts.
- `Cargo.lock` should be committed when syncing back to the source repository (no `.git` directory exists in this container).
- The final independent security audit, dependency vulnerability scanning (`cargo audit` / `cargo deny`), and platform SDK validations remain pending.
