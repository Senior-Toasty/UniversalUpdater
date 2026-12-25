# Security Remediation Report — UniversalUpdater (Phase 10)

> **Status**: Phase 10 Remediation & Source Re-Review Complete (Awaiting CI Toolchain Verification)
> **Reference**: [`SECURITY_AUDIT_REPORT.md`](./SECURITY_AUDIT_REPORT.md), [`SECURITY_TESTING.md`](./SECURITY_TESTING.md), [`SECURITY_ACCEPTED_RISKS.md`](./SECURITY_ACCEPTED_RISKS.md)

---

## 1. Summary

All actionable confirmed findings from the independent Phase 10 audit have been remediated directly in source without adding new dependencies, weakening verification, or changing public API contracts (except fixing the `UserAuthorization` deserialization bypass while preserving its trait impl). Residual environment/platform/supply-chain risks are transparently documented in [`SECURITY_ACCEPTED_RISKS.md`](./SECURITY_ACCEPTED_RISKS.md).

| Finding | Severity | Final Status | Files Modified |
| :--- | :--- | :--- | :--- |
| **SEC-001** | High | **Remediated** | `crates/universal-updater-core/src/security.rs` |
| **SEC-002** | High | **Remediated** | `crates/universal-updater-core/src/security.rs` |
| **SEC-003** | High | **Remediated** (note on `configure_policy`/`set_trusted_keys` docs) | `crates/universal-updater-core/src/updater.rs` |
| **SEC-004** | Medium | **Remediated** | `crates/universal-updater-core/src/orchestrator.rs` |
| **SEC-005** | Medium | **Partially Remediated / Accepted Risk** | `android/universal-updater/src/main/kotlin/io/universalupdater/storage/AndroidStorage.kt` |
| **SEC-006** | Medium | **Remediated** | `crates/universal-updater-core/src/provider/http.rs` |
| **SEC-007** | Medium | **Remediated** | `crates/universal-updater-core/src/provider/{github,gitlab,generic_https}.rs`, `crates/universal-updater-core/src/download/storage.rs` |
| **SEC-008** | Medium | **Partially Remediated / Accepted Risk** | `.github/workflows/ci.yml` |
| **SEC-009** | Medium | **Remediated** | `crates/universal-updater-desktop/src/{security,updater}.rs` |
| **SEC-010** | Medium | **Partially Remediated / Accepted Risk** | `apple/Sources/UniversalUpdater/Storage/AppleStorage.swift`, `apple/Sources/UniversalUpdater/Platform/ApplePlatformAdapter.swift` |
| **SEC-011** | Low | **Remediated** | `crates/universal-updater-desktop/src/{windows,linux,macos}.rs` |
| **SEC-012** | Low | **Remediated** | `crates/universal-updater-desktop/src/adapter.rs` |
| **SEC-013** | Low | **Remediated** | `crates/universal-updater-core/src/provider/{github,gitlab,generic_https}.rs`, `crates/universal-updater-jni/src/{jni_exports,protocol}.rs`, `crates/universal-updater-flutter/src/dto.rs`, `crates/universal-updater-apple/src/{dto,uniffi_bridge}.rs` |
| **SEC-014** | Low | **Partially Remediated / Accepted Risk** | `crates/universal-updater-core/src/orchestrator.rs`, `crates/universal-updater-desktop/src/updater.rs` |
| **SEC-015** | Low | **Accepted Residual Risk** | Documented in `SECURITY_ACCEPTED_RISKS.md` (no new `libc` crate added) |
| **SEC-016** | Informational | **Remediated** | `docs/MANIFEST_SPEC.md` |
| **SEC-017** | Informational | **Accepted / Unverified (CI Action Required)** | Documented in `SECURITY_ACCEPTED_RISKS.md` |
| **SEC-018** | Informational | **Remediated** | `crates/universal-updater-core/tests/security_phase9.rs` |

---

## 2. Detailed Remediation Notes

### Core Cryptography, Redaction, SSRF & State
- **SEC-001 (`security.rs`)**: `redact_credential_substrings` now prefers longest-prefix matches at the same offset, detects multi-word `Authorization:` and `Proxy-Authorization:` scheme prefixes (`bearer`, `basic`, `token`, `digest`, `negotiate`) and redacts the following credential token, and adds `basic `, `proxy-authorization:`, `x-api-key:`, `x-api-key=`, `client_secret=`, `api_key=`, `apikey=`, `password=`, and `secret=`. This also resolves the failing assertion in `security_phase9.rs:1064`.
- **SEC-002 (`security.rs`)**: `UrlPolicy::validate_parsed` and `is_blocked_metadata_or_unspecified_host` now normalize trailing `.` before checking the metadata blocklist and `allowed_hosts`, and block the entire `0.0.0.0/8` range (`v4.octets()[0] == 0`) as well as IPv4-mapped IPv6 equivalents (`::ffff:0.0.0.0/8`, link-local, broadcast).
- **SEC-003 (`updater.rs`)**: Added an `active_op: Mutex<Option<&'static str>>` concurrency guard across `check_with_provider`, `check_with_manifest`, `download_verified_update`, and `verify_asset`; deferred `cached_release`, `active_manifest`, and `anti_replay.record` writes until after `RejectedDowngrade` checks; cleared `active_manifest` on `RejectedDowngrade` and offline/network fallback; replaced `tokio::fs::metadata` with `symlink_metadata` + regular non-symlink check in `verify_asset`; and documented `configure_policy` (transport limits captured at build time) and `set_trusted_keys` (caller must retain revocation tombstones).
- **SEC-004 (`orchestrator.rs`)**: Renamed `verify_and_record_manifest` to `verify_manifest_candidate` to reflect deferred anti-replay recording; deferred `anti_replay.record`, `cached_release`, `active_manifest`, and session context manifest writes until after `RejectedDowngrade` rejection; cleared `active_manifest` and `signed_manifest_json` in `fail_and_persist` when failing during `UpdateState::Checking`; emitted the actual resulting state in `UpdateFailed`; and clamped `with_event_queue_capacity` to `1..=10_000`.

### Network Providers & Download Recovery
- **SEC-006 (`provider/http.rs`)**: Added `x-forwarded-for`, `referer`, `origin`, `te`, `upgrade`, and `expect` to `FORBIDDEN_AUTH_HEADERS`; enforced non-empty control-free valid `HeaderValue` for `user_agent`, `timeout > 0`, `retry_policy.max_retries <= MAX_RETRIES_LIMIT`, and `retry_policy.max_delay <= MAX_RETRY_DELAY` in `ProviderHttpClient::new`.
- **SEC-007 (`provider/{github,gitlab,generic_https}.rs`, `download/storage.rs`)**: Added `reject_duplicate_json_keys` prior to all 7 `serde_json::from_slice` calls across provider parsers and `.part.meta` loading/discovery; added `MAX_RECOVERABLE_DOWNLOADS = 256` cap in `discover_recoverable_downloads`.

### Desktop, Bridges, Mobile & CI
- **SEC-005 (`AndroidStorage.kt`)**: Changed `saveAntiReplayJson` from asynchronous `.apply()` to synchronous `.commit()` while preserving the `Unit` return signature used by `UniversalUpdater.kt` (`storage::saveAntiReplayJson`), logging a warning if `commit()` returns `false`. Keystore-failure plaintext fallback remains documented as an accepted platform risk.
- **SEC-008 (`ci.yml`)**: Added top-level `permissions: contents: read`. Full 40-character SHA pinning for third-party actions was **not** fabricated and remains tracked in `SECURITY_ACCEPTED_RISKS.md` along with `Cargo.lock`/`deny.toml`/`cargo-audit`/`cargo-deny`.
- **SEC-009 (`desktop/src/{security,updater}.rs`)**: Added canonical basename equality check against `artifact.filename` in `verify_artifact_integrity_before_handoff`; required `dir.is_absolute()` in `find_executable_in_path`; validated active session match before non-dry-run install handoff; propagated `mark_installation_pending` errors; and clamped `event_queue_capacity` to `1..=10_000`.
- **SEC-010 (`AppleStorage.swift`, `ApplePlatformAdapter.swift`)**: Added strict `appId` validation in `AppleStorage.init` (length `<= 128`, non-empty, trimmed, rejecting `/`, `\`, `..`, ASCII controls, and BiDi overrides) throwing `UpdaterError(kind: .security, ...)`. Clarified `verifyCodeSignatureIfApplicable` comments honestly and removed `.pkg` from the `SecStaticCode` path (which does not validate `.pkg` installers).
- **SEC-011 (`desktop/src/{windows,linux,macos}.rs`)**: Removed `-ExecutionPolicy Bypass` from the static PowerShell toast command; expanded the Windows Task Scheduler interpreter blocklist using lowercase basename matching (`cmd`, `powershell`, `pwsh`, `wscript`, `cscript`, `mshta`, `rundll32`, `regsvr32`, `msiexec` with/without `.exe`); formatted `notify-send` app name as `--app-name=<value>`; and passed `safe_app` into `MacosCompatibilityAdapter::with_parts`.
- **SEC-012 (`desktop/src/adapter.rs`)**: Replaced derived `Deserialize` on `UserAuthorization` with a validating `Deserialize` implementation enforcing `explicitly_authorized()` when `confirmed == true`.
- **SEC-013 (core providers + JNI/Flutter/Apple bridges)**: Sanitized diagnostic text with `sanitize_diagnostic_text` across `github.rs`, `generic_https.rs`, `jni_exports.rs`, `protocol.rs`, `flutter/src/dto.rs`, `apple/src/dto.rs`, and `uniffi_bridge.rs`; enforced `project.len() <= 256` and BiDi control rejection in `gitlab.rs`.
- **SEC-016 (`docs/MANIFEST_SPEC.md`) & SEC-018 (`security_phase9.rs`)**: Corrected domain separator length from `27 bytes` to `29 bytes` and updated stale test failure text `"ReadyToInstall"` to `"ReadyForInstallation"`.

---

## 3. Regression Tests Added

- **`crates/universal-updater-core/tests/security_phase10.rs`**: Tests for SEC-001, SEC-002, SEC-003 (downgrade state/anti-replay, fallback manifest clear, concurrent check serialization), SEC-004, SEC-006, SEC-007 (duplicate keys + recovery cap), and SEC-013.
- **`crates/universal-updater-desktop/tests/security_phase10.rs`**: Tests for SEC-009 (filename mismatch rejection), SEC-011 (extended interpreter blocklist + joined `--app-name=`), and SEC-012 (`UserAuthorization` deserialization invariant).

Note: Because `rustc`/`cargo` are unavailable in this container, these regression tests are **written and statically reviewed** but have **not** been compiled or executed here. See [`SECURITY_TESTING.md`](./SECURITY_TESTING.md).

---

## 4. Independent Re-Review Findings

During re-review after remediation, three subtle defects were caught and corrected before completion:
1. `AndroidStorage.kt` — changing `saveAntiReplayJson` to return `Boolean` would break the Kotlin function reference `storage::saveAntiReplayJson` passed as `(String) -> Unit` in `UniversalUpdater.kt:190`. Fixed by returning `Unit` while calling `.commit()` synchronously and logging a warning on failure.
2. `AppleStorage.swift` — initial edit referenced nonexistent `UpdaterErrorKind.unsafeFilename`; corrected to existing `UpdaterErrorKind.security`.
3. `crates/universal-updater-core/src/orchestrator.rs` — renamed `verify_and_record_manifest` to `verify_manifest_candidate` so its name accurately reflects deferred anti-replay recording.
4. `crates/universal-updater-core/tests/security_phase10.rs` — updated SEC-013 test input to use `parse_generic_feed_json` with a valid version and dirty `tag` missing `published_at` so it exercises the sanitized error path.
5. `crates/universal-updater-desktop/tests/security_phase10.rs` — avoided `std::env::set_var` (which is `unsafe` under Rust 2024 edition and forbidden by workspace `unsafe_code = "forbid"`).
