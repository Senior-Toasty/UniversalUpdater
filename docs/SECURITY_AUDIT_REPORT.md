# Independent Security Audit Report — UniversalUpdater (Phase 10)

> **Audit Status**: Initial Independent Audit Complete — Remediated (see [`SECURITY_REMEDIATION_REPORT.md`](./SECURITY_REMEDIATION_REPORT.md), [`SECURITY_TESTING.md`](./SECURITY_TESTING.md), and [`SECURITY_ACCEPTED_RISKS.md`](./SECURITY_ACCEPTED_RISKS.md))
> **Scope**: Full workspace — Rust shared core (`universal-updater-core`), JNI bridge (`universal-updater-jni`), Flutter bridge (`universal-updater-flutter`), Apple bridge (`universal-updater-apple`), Desktop integration (`universal-updater-desktop`), Android Kotlin SDK (`android/`), Apple Swift SDK (`apple/`), CI/CD workflows (`.github/workflows/ci.yml`), build scripts (`scripts/`), and technical specifications (`docs/`).
> **Rules Observed**: Zero source code modifications were made prior to recording this initial audit report. Previous phase security claims were treated as unverified until independently inspected in source code.

---

## 1. Executive Summary

An adversarial, source-level security audit was conducted across the `UniversalUpdater` multi-crate Rust 2024 workspace and platform adapters. The architecture demonstrates strong foundational engineering: strict Ed25519 signature verification over canonicalized manifests with domain separation, TLS 1.2+ enforcement, no `unsafe` Rust outside FFI export attributes, zero panicking `unwrap()`/`expect()`/`panic!()` calls in production Rust, proper Android `FileProvider` isolation, and no hardcoded credentials.

Despite these controls, the independent audit identified **18 findings**:

| Severity | Confirmed | Suspected / Unverified | Total |
| :--- | :---: | :---: | :---: |
| **Critical** | 0 | 0 | **0** |
| **High** | 3 | 0 | **3** |
| **Medium** | 7 | 0 | **7** |
| **Low** | 5 | 0 | **5** |
| **Informational** | 2 | 1 | **3** |
| **Total** | **17** | **1** | **18** |

> **Environment & Supply-Chain Transparency**: This audit container does not have `rustc`, `cargo`, `cargo-audit`, `cargo-deny`, `clang`, `swift`/`xcodebuild`, or the Android SDK/Gradle installed, nor is a `.git` repository or `Cargo.lock` committed. All findings below are proven by direct source inspection. Runtime compilation, unit/integration test execution, and transitive CVE scanning could **not** be executed in this environment and are explicitly documented as unverified pending CI execution (see `SEC-017`).

---

## 2. Detailed Security Findings

### SEC-001 — Credential Redaction Bypass on Multi-Word `Authorization:` Headers
- **Severity**: High
- **Status**: Confirmed
- **Affected File & Lines**: `crates/universal-updater-core/src/security.rs:306-349` (`redact_credential_substrings`)
- **Description**: Multi-word HTTP authorization headers (such as `Authorization: Bearer <token>` or `Authorization: Basic <base64>`) are only partially redacted. The function matches `"authorization:"`, replaces only the first whitespace-delimited token (the auth scheme keyword `"Bearer"` / `"Basic"`) with `"[REDACTED]"`, and advances the cursor, leaving the actual secret token in plaintext. Additional credential prefixes (`basic `, `x-api-key:`, `x-api-key=`, `api_key=`, `apikey=`, `password=`, `secret=`, `client_secret=`) are also absent from the redaction list.
- **Technical Evidence**: After matching `authorization:`, the scanner consumes a single non-delimiter token (`Bearer` or `Basic`) without inspecting whether that token is an authentication scheme name followed by the real credential value. Notably, the existing Phase 9 test assertion in `crates/universal-updater-core/tests/security_phase9.rs:1064` (`!clean.contains("dXNlcjpwYXNz")`) directly fails under this logic.
- **Reproduction / Validation Method**: Pass `"Authorization: Bearer secretTok123"` or `"Authorization: Basic dXNlcjpwYXNz"` or `"x-api-key: mykey123"` or `"password=hunter2"` into `sanitize_diagnostic_text` / `redact_credential_substrings` and observe the secret value remaining intact in the output.
- **Potential Impact**: Leakage of bearer tokens, Basic auth credentials, API keys, or secrets into tracing logs, persisted error metadata, crash reports, or platform event streams.
- **Recommended Remediation**: When matching `authorization:` or `proxy-authorization:`, detect known scheme words (`bearer`, `basic`, `token`, `digest`, `negotiate`) and redact the subsequent credential token as well. Expand the prefix list to cover `basic `, `x-api-key:`, `x-api-key=`, `api_key=`, `apikey=`, `password=`, `secret=`, and `client_secret=`.

---

### SEC-002 — Trailing-Dot FQDN & `0.0.0.0/8` Bypass in `UrlPolicy`
- **Severity**: High
- **Status**: Confirmed
- **Affected File & Lines**: `crates/universal-updater-core/src/security.rs:144-164`, `214-246` (`UrlPolicy`, `is_blocked_metadata_or_unspecified_host`)
- **Description**: Hostname and IPv4 SSRF/metadata blocking can be bypassed using trailing-dot FQDNs (e.g., `metadata.google.internal.`) or non-zero addresses within the `0.0.0.0/8` ("this host on this network") block (e.g., `0.0.0.1`–`0.255.255.255`), which Linux routes to loopback. In addition, `allowed_hosts` comparison does not normalize trailing dots.
- **Technical Evidence**: `is_blocked_metadata_or_unspecified_host` compares exact lowercase strings (`"metadata.google.internal"`, `"metadata.goog"`, `"instance-data"`) without trimming trailing `.`, and checks `Ipv4Addr::is_unspecified()` (which matches only `0.0.0.0`, not `octets()[0] == 0`). IPv4-mapped IPv6 addresses (`::ffff:0.x.x.x`) similarly inherit this gap.
- **Reproduction / Validation Method**: Pass `https://metadata.google.internal./computeMetadata/v1/`, `https://0.0.0.1/manifest.json`, or `https://[::ffff:0.0.0.1]/manifest.json` to `UrlPolicy::validate_url`.
- **Potential Impact**: Potential SSRF against cloud instance metadata services or local loopback services when server-controlled or configured URLs are validated.
- **Recommended Remediation**: Strip trailing `.` (via `.trim_end_matches('.')`) before comparing hostnames against both the metadata blocklist and `allowed_hosts`. Block the entire `0.0.0.0/8` range (`v4.octets()[0] == 0`) for both IPv4 literals and IPv4-mapped IPv6 addresses.

---

### SEC-003 — `Updater` Facade State, Anti-Replay, Concurrency & Policy-Sync Defects
- **Severity**: High
- **Status**: Confirmed
- **Affected File & Lines**: `crates/universal-updater-core/src/updater.rs:321-325`, `338-340`, `382-574`, `681-769`
- **Description**: The higher-level `Updater` facade exhibits several security-relevant state-management and concurrency flaws compared to `UpdateOrchestrator`:
  1. `active_manifest` is **not** cleared in `handle_offline_or_network_fallback` (`updater.rs:737-769`), leaving stale verified manifest state attached after a fallback transition.
  2. `active_manifest` and `cached_release` are assigned **before** the `UpdateEligibility::RejectedDowngrade` check (`updater.rs:466-506`, `549-567`).
  3. `anti_replay.record(&verified)` is invoked inside `verify_and_record_manifest` (`updater.rs:733`) **before** downgrade rejection, allowing rejected manifests to prematurely mutate anti-replay state.
  4. `Updater` lacks an active-operation concurrency guard (unlike `UpdateOrchestrator::acquire_operation`), permitting overlapping async checks/downloads to race on `active_cancel`, `active_manifest`, `cached_release`, and `state_machine`.
  5. `Updater::configure_policy` (`updater.rs:321-325`) mutates `self.policy` without updating `self.downloader` limits/timeouts/retries, causing silent policy divergence.
  6. `Updater::verify_asset` (`updater.rs:690`) calls `tokio::fs::metadata(path)` instead of `symlink_metadata(path)`, following symlinks during verification.
  7. `Updater::set_trusted_keys` (`updater.rs:338`) replaces the entire `TrustedKeyStore`, silently discarding previously recorded key-revocation tombstones unless the caller manually copied them.
- **Technical Evidence**: Direct line-by-line inspection of `crates/universal-updater-core/src/updater.rs`.
- **Reproduction / Validation Method**:
  - Submit a verified manifest representing a downgrade and inspect `active_manifest` / `cached_release` / anti-replay state.
  - Trigger concurrent `check_for_update` and `download_update` calls on the same `Updater`.
  - Pass a symlink to `Updater::verify_asset`.
  - Call `configure_policy` with stricter `max_artifact_size` after `Updater::new` and observe `self.downloader` retaining the old limit.
- **Potential Impact**: Stale manifest confusion after fallback or rejected downgrade, race conditions on cancellation tokens and state transitions, symlink-following during artifact verification, silent bypass of updated download policy limits, and accidental loss of key revocations.
- **Recommended Remediation**:
  - Clear `active_manifest` in `handle_offline_or_network_fallback`.
  - Validate downgrade eligibility **before** storing `active_manifest`/`cached_release` or advancing `anti_replay`.
  - Add an RAII active-operation concurrency guard (mirroring `UpdateOrchestrator`).
  - Switch `verify_asset` to `tokio::fs::symlink_metadata` and reject symlinks/non-regular files.
  - Clearly document (or synchronize) `configure_policy` and `set_trusted_keys` semantics to prevent accidental policy/revocation loss.

---

### SEC-004 — `UpdateOrchestrator` Retains Manifest State on `RejectedDowngrade` & Leaves `active_manifest` Set on Failure
- **Severity**: Medium
- **Status**: Confirmed
- **Affected File & Lines**: `crates/universal-updater-core/src/orchestrator.rs:656-740`, `835-881`, `1955-1984`
- **Description**: In both `check_with_provider` and `check_with_manifest`, `active_manifest`, `cached_release`, and `ctx.signed_manifest_json` are written before checking `UpdateEligibility::RejectedDowngrade`. When downgrade rejection triggers `fail_and_persist`, `fail_and_persist` never clears `self.active_manifest` or `ctx.signed_manifest_json`. Additionally, `fail_and_persist` line 1962 discards the `Result` of `self.state_machine.fail(err)` while unconditionally emitting an `UpdateFailed` event claiming `UpdateState::Failed`.
- **Technical Evidence**: Inspection of `orchestrator.rs:656-740`, `835-881`, and `1955-1984`.
- **Reproduction / Validation Method**: Process a validly signed manifest whose version is lower than the installed version; observe `active_manifest` / `signed_manifest_json` remaining populated after failure.
- **Potential Impact**: Downstream callers or recovery logic inspecting session state could observe stale manifest data from a rejected downgrade, or receive an `UpdateFailed` event inconsistent with the actual state-machine state.
- **Recommended Remediation**: Gate `active_manifest`, `cached_release`, `ctx.signed_manifest_json`, and anti-replay advancement on passing the downgrade check; clear `self.active_manifest` and `ctx.signed_manifest_json` inside `fail_and_persist` when failing prior to download/verification completion; only emit `UpdateState::Failed` when the state transition actually succeeds (otherwise report the current state).

---

### SEC-005 — Android Anti-Replay Persistence Falls Back to Plaintext `SharedPreferences` & Uses Async `.apply()`
- **Severity**: Medium
- **Status**: Confirmed
- **Affected File & Lines**: `android/universal-updater/src/main/kotlin/io/universalupdater/storage/AndroidStorage.kt:61-82`
- **Description**: `antiReplayPreferences()` catches any Android Keystore exception and silently falls back to unencrypted `Context.MODE_PRIVATE` `SharedPreferences` (`ANTI_REPLAY_FALLBACK_PREFS_NAME`). If Keystore later recovers, subsequent reads consult the encrypted store and silently drop watermarks persisted to the fallback file, enabling anti-replay rollback. Moreover, `saveAntiReplayJson` uses asynchronous `.apply()` instead of synchronous `.commit()`, risking loss of watermark updates if the process terminates before disk flush.
- **Technical Evidence**: `AndroidStorage.kt:61-82`.
- **Reproduction / Validation Method**: Inspect `saveAntiReplayJson` using `.apply()` and `antiReplayPreferences()` catching `Throwable`/`Exception` to return unencrypted preferences without migrating or reconciling state on Keystore recovery.
- **Potential Impact**: Replay/downgrade window if the app is killed immediately after saving a watermark or if Keystore experiences a transient failure followed by recovery.
- **Recommended Remediation**: Switch `saveAntiReplayJson` from `.apply()` to `.commit()` for synchronous durability and check its boolean return value; document the Keystore fallback trade-off honestly as an accepted platform risk (preserving compatibility on devices with broken Keystore while alerting integrators).

---

### SEC-006 — Unbounded `ProviderHttpClient` Options & Incomplete `FORBIDDEN_AUTH_HEADERS`
- **Severity**: Medium
- **Status**: Confirmed
- **Affected File & Lines**: `crates/universal-updater-core/src/provider/http.rs:59-72`, `185-221`
- **Description**: Direct construction of `ProviderHttpClient::new` bypasses `UpdatePolicy::validate()`, permitting `timeout == Duration::ZERO`, unbounded `retry_policy.max_retries` (up to `u32::MAX`), excessive `retry_policy.max_delay`, or control characters (CRLF) inside `user_agent`. Additionally, `FORBIDDEN_AUTH_HEADERS` omits `x-forwarded-for`, `referer`, `origin`, `te`, `upgrade`, and `expect`.
- **Technical Evidence**: `provider/http.rs:59-72` lists forbidden headers without those six names; `provider/http.rs:185-221` stores `timeout`, `retry_policy`, and `user_agent` without bounds/control-character checks.
- **Reproduction / Validation Method**: Construct `ProviderHttpClient::new` with `Duration::ZERO`, `max_retries: u32::MAX`, `user_agent: "app\r\nX-Injected: 1"`, or pass `"x-forwarded-for"` as a custom provider header.
- **Potential Impact**: Denial of service via infinite/extreme retry loops, header injection attempts if malformed `user_agent` bypasses downstream checks, or spoofing/smuggling via disallowed proxy/hop-by-hop headers.
- **Recommended Remediation**: Enforce `timeout > Duration::ZERO`, `retry_policy.max_retries <= MAX_RETRIES_LIMIT`, `retry_policy.max_delay <= MAX_RETRY_DELAY`, reject ASCII/Unicode control characters in `user_agent`, and add the six omitted headers to `FORBIDDEN_AUTH_HEADERS`.

---

### SEC-007 — Missing Duplicate JSON Key Checks in Providers & Unbounded `.part.meta` Discovery
- **Severity**: Medium
- **Status**: Confirmed
- **Affected File & Lines**:
  - `crates/universal-updater-core/src/provider/github.rs:274, 303, 338`
  - `crates/universal-updater-core/src/provider/gitlab.rs:327`
  - `crates/universal-updater-core/src/provider/generic_https.rs:286`
  - `crates/universal-updater-core/src/download/storage.rs:328, 366-427`
- **Description**: Provider JSON response parsers and the resumable download `.part.meta` loader deserialize directly with `serde_json::from_slice` without calling `reject_duplicate_json_keys` first. Furthermore, `discover_recoverable_downloads` scans the download directory without enforcing an entry count cap (unlike `MAX_SESSION_ENTRIES = 1024`).
- **Technical Evidence**: Direct inspection of each `serde_json::from_slice` call site and `discover_recoverable_downloads` loop.
- **Reproduction / Validation Method**: Supply a JSON payload with duplicate keys (e.g., `{"tag_name":"v1.0.0","tag_name":"v9.9.9"}`) or place >1024 `.part.meta` entries in the download directory.
- **Potential Impact**: Ambiguous parsing differentials across downstream tools/services (last-key-wins vs first-key-wins) and excessive memory/I/O consumption during startup recovery scanning.
- **Recommended Remediation**: Run `reject_duplicate_json_keys` prior to deserializing provider JSON responses and `.part.meta` metadata files; enforce a `MAX_RECOVERABLE_DOWNLOADS` cap in `discover_recoverable_downloads`.

---

### SEC-008 — CI Workflow Missing Least-Privilege `permissions`, Mutable Action Tags, and Supply-Chain Jobs
- **Severity**: Medium
- **Status**: Confirmed
- **Affected File & Lines**: `/.github/workflows/ci.yml`
- **Description**: The GitHub Actions CI workflow defines no top-level `permissions: contents: read`, references third-party actions via mutable tags (`@v4`, `@v3`, `@v1`, `@stable`) instead of full 40-character commit SHAs, and omits automated `cargo-audit` / `cargo-deny` dependency security checks.
- **Technical Evidence**: Inspection of `.github/workflows/ci.yml`.
- **Reproduction / Validation Method**: Inspect workflow YAML headers and `uses:` entries.
- **Potential Impact**: Over-privileged default `GITHUB_TOKEN` exposure and supply-chain compromise risk if an upstream action tag is silently moved.
- **Recommended Remediation**: Add explicit top-level `permissions: contents: read` immediately. Pin every action to its verified 40-character commit SHA once verified in an environment with GitHub access (never fabricate SHAs), and add `cargo-audit` / `cargo-deny` jobs alongside a committed `Cargo.lock` and `deny.toml`.

---

### SEC-009 — Desktop Install Handoff Session Validation, Relative `PATH` Hijack & Filename Check
- **Severity**: Medium
- **Status**: Confirmed
- **Affected File & Lines**:
  - `crates/universal-updater-desktop/src/updater.rs:196, 374-410`
  - `crates/universal-updater-desktop/src/security.rs:283-311, 355-376`
- **Description**:
  1. `DesktopUpdater::request_install_handoff` discards the result of `self.orchestrator.mark_installation_pending(&sid).await` via `let _ = ...` without confirming that `session_id` matches the active verified session **before** invoking `self.adapter.handoff_verified_artifact(request)`.
  2. `find_executable_in_path` does not check `dir.is_absolute()`, allowing `.`, empty, or relative `PATH` entries to resolve attacker-controlled binaries (`systemctl`, `notify-send`, `xdg-open`).
  3. `verify_artifact_integrity_before_handoff` does not confirm `canon_path.file_name() == Some(OsStr::new(&artifact.filename))`.
  4. `event_queue_capacity` is passed directly without an upper bound.
- **Technical Evidence**: Inspection of `desktop/src/updater.rs` and `desktop/src/security.rs`.
- **Reproduction / Validation Method**: Set `PATH=.:/usr/bin` and invoke `find_executable_in_path`; pass a valid verified file whose basename differs from `artifact.filename` to `verify_artifact_integrity_before_handoff`; call `request_install_handoff` with a mismatched/stale `session_id`.
- **Potential Impact**: Potential local binary hijacking via relative `PATH`, filename mismatch confusion during handoff, or invoking the platform handoff adapter after session transition failure.
- **Recommended Remediation**: Reject non-absolute `PATH` entries in `find_executable_in_path`; verify canonical filename matches `artifact.filename` in `verify_artifact_integrity_before_handoff`; validate `mark_installation_pending` success (when not `dry_run` or mismatched session) before calling the handoff adapter; clamp `event_queue_capacity`.

---

### SEC-010 — Apple Code-Signature Verification Gaps & Unsanitized `AppleStorage` `appId`
- **Severity**: Medium
- **Status**: Confirmed
- **Affected File & Lines**:
  - `apple/Sources/UniversalUpdater/Platform/ApplePlatformAdapter.swift:222-242`
  - `apple/Sources/UniversalUpdater/Storage/AppleStorage.swift:54-60, 74-90`
- **Description**:
  1. `verifyCodeSignatureIfApplicable` skips `.dmg` images (the primary macOS distribution format documented in `platform.rs:215`), runs `SecStaticCodeCheckValidity` with a `nil` requirement (checking only self-consistency so ad-hoc/untrusted signatures pass), and applies `SecStaticCode` to `.pkg` installers (which require `pkgutil --check-signature` rather than static code checks).
  2. `AppleStorage.init` appends raw `appId` to filesystem paths without rejecting `..`, `/`, `\`, NUL, or BiDi/control characters.
  3. `KeychainAntiReplayStore.save` discards `OSStatus` errors without surfacing write failures.
- **Technical Evidence**: Direct inspection of `ApplePlatformAdapter.swift` and `AppleStorage.swift`.
- **Reproduction / Validation Method**: Initialize `AppleStorage(appId: "../escape")`; inspect `verifyCodeSignatureIfApplicable` handling of `.dmg`, `.pkg`, and `requirement: nil`.
- **Potential Impact**: Path traversal in Apple storage directories for untrusted `appId` values, false-positive/incomplete macOS code-signature assurance if integrators assume `verifyCodeSignatureIfApplicable` verifies Developer ID / notarization, and silent Keychain anti-replay write failures.
- **Recommended Remediation**: Validate `appId` strictly in `AppleStorage.init` (reject empty, `/`, `\`, `..`, control/BiDi chars) and sanitize fallback path construction. Clearly document the `.dmg`/`.pkg`/designated-requirement/notarization limitation in `ApplePlatformAdapter.swift` and `docs/SECURITY_ACCEPTED_RISKS.md` until macOS/Xcode verification is available.

---

### SEC-011 — Desktop Windows/Linux/macOS Hardening Gaps
- **Severity**: Low
- **Status**: Confirmed
- **Affected File & Lines**:
  - `crates/universal-updater-desktop/src/windows.rs:159-168, 529-540`
  - `crates/universal-updater-desktop/src/linux.rs:257-262`
  - `crates/universal-updater-desktop/src/macos.rs:81`
- **Description**:
  1. `WindowsDesktopAdapter::send_notification` passes `-ExecutionPolicy Bypass` to PowerShell even though it executes a static inline `-Command` script.
  2. `build_task_scheduler_xml` shell blocklist omits bare/alias interpreter names (`cmd`, `powershell`, `pwsh`, `mshta.exe`, `rundll32.exe`, `regsvr32.exe`, `msiexec.exe`).
  3. `build_notify_send_args` passes `--app-name` and `request.app_name` as two separate arguments instead of `--app-name=<value>`, allowing leading-dash option ambiguity if unvalidated.
  4. `macos.rs:81` passes unsanitized `app_id` instead of the validated `safe_app` returned by `sanitize_app_id(app_id)?`.
- **Technical Evidence**: Direct inspection of `windows.rs`, `linux.rs`, and `macos.rs`.
- **Reproduction / Validation Method**: Inspect constructed command arguments and XML blocklist; pass `app_name = "--urgency=critical"` or `app_id` with trailing whitespace/special chars.
- **Potential Impact**: Unnecessary relaxation of PowerShell execution policy, incomplete defense-in-depth blocklist for scheduled tasks, option confusion in `notify-send`, and inconsistent `app_id` sanitization on macOS.
- **Recommended Remediation**: Remove `-ExecutionPolicy Bypass`, expand the blocked interpreter list (matching lowercase basename), format `--app-name={}`, and pass `safe_app` in `macos.rs`.

---

### SEC-012 — `UserAuthorization` Derives `Deserialize`, Bypassing Constructor Invariant
- **Severity**: Low
- **Status**: Confirmed
- **Affected File & Lines**: `crates/universal-updater-desktop/src/adapter.rs:286-291`
- **Description**: Doc comments state `UserAuthorization`'s private field prevents construction outside `explicitly_authorized()`, yet `#[derive(Deserialize)]` allows deserializing `{"confirmed": true, "summary": ""}` directly, bypassing non-empty summary validation and explicit-authorization semantics.
- **Technical Evidence**: `adapter.rs:286-291`.
- **Reproduction / Validation Method**: Call `serde_json::from_str::<UserAuthorization>(r#"{"confirmed":true,"summary":""}"#)`.
- **Potential Impact**: Invariant bypass if any future IPC/JSON boundary deserializes `UserAuthorization` directly from untrusted input.
- **Recommended Remediation**: Verify whether workspace crates/tests deserialize `UserAuthorization`; if unused, remove `Deserialize` (retaining `Serialize`), or implement a validating `Deserialize` impl requiring `confirmed == true` and non-empty sanitized summary.

---

### SEC-013 — Unsanitized Diagnostic Strings in Provider/Bridge Errors & GitLab `project` Bounds
- **Severity**: Low
- **Status**: Confirmed
- **Affected File & Lines**:
  - `crates/universal-updater-core/src/provider/github.rs:195-199`
  - `crates/universal-updater-core/src/provider/generic_https.rs:304`
  - `crates/universal-updater-core/src/provider/gitlab.rs:166-180`
  - `crates/universal-updater-jni/src/jni_exports.rs:152`
  - `crates/universal-updater-jni/src/protocol.rs:144`
  - `crates/universal-updater-flutter/src/dto.rs:145`
  - `crates/universal-updater-apple/src/dto.rs:153`
  - `crates/universal-updater-apple/src/uniffi_bridge.rs:47`
- **Description**: Untrusted server-supplied strings (`tag_name`, URL/tag values) or bridge error strings are interpolated directly into error messages without `sanitize_diagnostic_text`. In `gitlab.rs`, `project` is not checked against a maximum length or BiDi control characters.
- **Technical Evidence**: Direct inspection of listed files.
- **Reproduction / Validation Method**: Supply a tag or error message containing ANSI escapes, CRLF, or BiDi override characters (U+202E), or an oversized GitLab `project` string (>256 chars).
- **Potential Impact**: Log forging, terminal escape injection, or deceptive UI error text.
- **Recommended Remediation**: Wrap untrusted diagnostic substrings in `sanitize_diagnostic_text(..., 64)` / `(..., 1024)` and enforce length (`<= 256`) + BiDi control rejection on GitLab `project`.

---

### SEC-014 — Unbounded `event_queue_capacity` & Alpha Android Crypto Dependency Pin
- **Severity**: Low
- **Status**: Confirmed
- **Affected File & Lines**:
  - `crates/universal-updater-desktop/src/updater.rs:196` (and check bridge runtimes during remediation)
  - `android/gradle/libs.versions.toml:9`
- **Description**: `event_queue_capacity` lacks an upper ceiling in configuration, allowing callers/configs to request extremely large channel allocations. Separately, Android pins `androidx.security:security-crypto:1.1.0-alpha06` (an alpha artifact).
- **Technical Evidence**: `desktop/src/updater.rs:196` and `android/gradle/libs.versions.toml:9`.
- **Reproduction / Validation Method**: Inspect config defaults/clamping and Gradle version catalog.
- **Potential Impact**: Memory pressure / OOM if misconfigured with huge queue capacities; alpha crypto library maintenance/stability risk on Android.
- **Recommended Remediation**: Clamp `event_queue_capacity` to `1..=10_000` where configured; document the `security-crypto` alpha pin and upgrade evaluation in `docs/SECURITY_ACCEPTED_RISKS.md`.

---

### SEC-015 — Residual TOCTOU Window Without `O_NOFOLLOW` on `.part` Opens
- **Severity**: Low
- **Status**: Confirmed
- **Affected File & Lines**: `crates/universal-updater-core/src/download/mod.rs:868, 952, 1064, 1079, 1095, 1163, 1179`; `crates/universal-updater-core/src/download/storage.rs:433`
- **Description**: Filesystem operations verify symlink absence via `symlink_metadata` prior to opening `.part` files or removing `meta_path`, which leaves a narrow OS-level TOCTOU race window on POSIX systems without `O_NOFOLLOW` (`libc::O_NOFOLLOW` via `OpenOptionsExt::custom_flags`).
- **Technical Evidence**: Inspection of `download/mod.rs` and `download/storage.rs`. `libc` is not a workspace dependency.
- **Reproduction / Validation Method**: Static inspection of `OpenOptions` / `remove_file` call sites.
- **Potential Impact**: Exploitable only by a local attacker with write access inside the app's private update cache directory (already a high-privilege boundary).
- **Recommended Remediation**: Document as an accepted residual risk unless `libc` (or `rustix`) is later approved as a dependency to apply `O_NOFOLLOW` atomically on Unix.

---

### SEC-016 — Documentation Contradiction in `docs/MANIFEST_SPEC.md`
- **Severity**: Informational
- **Status**: Confirmed
- **Affected File & Lines**: `docs/MANIFEST_SPEC.md:36`
- **Description**: Specification states `UNIVERSALUPDATER-MANIFEST-V1\0 (27 bytes)`, whereas the actual byte length of `"UNIVERSALUPDATER-MANIFEST-V1\0"` is **29 bytes** (28 ASCII characters + 1 NUL byte).
- **Technical Evidence**: `"UNIVERSALUPDATER-MANIFEST-V1".len() + 1 == 29`.
- **Reproduction / Validation Method**: Count ASCII bytes of the domain-separation string.
- **Potential Impact**: Interoperability confusion for third-party verifiers implementing the manifest specification from documentation.
- **Recommended Remediation**: Correct `27 bytes` to `29 bytes`.

---

### SEC-017 — Missing `Cargo.lock`, `deny.toml`, and Unavailable Build/Scanner Toolchains
- **Severity**: Informational
- **Status**: Suspected / Unverified
- **Affected File & Lines**: Repository root (missing `Cargo.lock`, `deny.toml`, `.git`); CI & container environment
- **Description**: Neither `Cargo.lock` nor `deny.toml` is present in the repository, so transitive dependency versions, license compliance, and known RustSec advisories cannot be resolved or verified. Additionally, this audit environment lacks `rustc`, `cargo`, `cargo-audit`, `cargo-deny`, `swift`/`xcodebuild`, and Android SDK/Gradle.
- **Technical Evidence**: Directory listing of workspace root and shell environment checks.
- **Reproduction / Validation Method**: Check root directory contents; attempt to invoke toolchain binaries.
- **Potential Impact**: Unaudited transitive dependencies and inability to confirm compilation or dynamic test execution within this container.
- **Recommended Remediation**: Commit `Cargo.lock` and `deny.toml`, enable `cargo-audit` and `cargo-deny` in CI, and execute full Rust/Android/Apple/Desktop build & test suites in appropriate CI runners.

---

### SEC-018 — Stale Assertion Label in Phase 9 Security Test
- **Severity**: Informational
- **Status**: Confirmed
- **Affected File & Lines**: `crates/universal-updater-core/tests/security_phase9.rs:1000`
- **Description**: Assertion message references `"ReadyToInstall"`, while the actual enum variant is `UpdateState::ReadyForInstallation`.
- **Technical Evidence**: `security_phase9.rs:1000`.
- **Reproduction / Validation Method**: Inspect line 1000 of `security_phase9.rs`.
- **Potential Impact**: Minor diagnostic confusion if that test fails.
- **Recommended Remediation**: Update the message to `"ReadyForInstallation"`.

---

## 3. Code Quality Review (CodeRabbit-Style Findings)

- **State / Policy Consistency**: `Updater` (`updater.rs`) diverges from `UpdateOrchestrator` (`orchestrator.rs`) in concurrency locking, downgrade ordering, fallback cleanup, and `symlink_metadata` usage (covered by SEC-003, SEC-004). Centralizing or mirroring invariants reduces drift.
- **Error Handling**: Discarded `Result` values (`let _ = self.orchestrator.mark_installation_pending(...)` in `desktop/src/updater.rs` and `self.state_machine.fail(err)` in `orchestrator.rs:1962`) hide transition failures from callers and events.
- **Diagnostic Hygiene**: Multiple bridge/provider error sites omit `sanitize_diagnostic_text` (SEC-013).
- **Resource Bounds**: Unbounded `event_queue_capacity` (SEC-014), missing `MAX_RECOVERABLE_DOWNLOADS` (SEC-007), and missing `ProviderHttpClient::new` timeout/retry caps (SEC-006).
- **Unsafe Rust & Panics**: Clean — **0** `unsafe {` blocks in production Rust (`#[unsafe(no_mangle)]` only in `universal-updater-jni`), **0** `unwrap()`/`expect()`/`panic!()`/`todo!()`/`unimplemented!()` in production Rust.
- **Documentation Accuracy**: `docs/MANIFEST_SPEC.md:36` domain-separation byte length mismatch (SEC-016) and stale test message (SEC-018).
- **Test Gaps**: Phase 9 credential redaction test failed to catch the multi-word header bug (in fact, source inspection shows `security_phase9.rs:1064` would fail once compiled); missing regression tests for trailing-dot FQDN, `0.0.0.0/8`, `Updater` facade downgrade/fallback/concurrency, duplicate JSON keys in providers/meta, and desktop relative `PATH` rejection.

---

## 4. Positive Security Controls & Rejected False Positives

The following areas were explicitly inspected and found **sound** (no vulnerability confirmed):

- **Hardcoded Secrets**: Static scan across `crates/`, `android/`, `apple/`, `scripts/`, and `.github/` found **0** AWS keys, GitHub/GitLab tokens, private keys, or embedded secrets.
- **TLS Enforcement**: Zero occurrences of `danger_accept_invalid_certs` or `insecure_skip_verify`; `min_tls_version(TLS_1_2)` enforced on HTTP clients.
- **Debug/Test Insecure HTTP Isolation**: `test-insecure-http` is strictly feature-gated off in production builds across all 5 crates.
- **Rust Memory Safety**: No `unsafe {` blocks anywhere in Rust crates; only required Rust 2024 `#[unsafe(no_mangle)]` FFI export attributes in `universal-updater-jni`.
- **Android Component Isolation**: `InstallResultReceiver` and `UpdaterFileProvider` are `android:exported="false"`; `universal_updater_file_paths.xml` scopes `FileProvider` strictly to `universal_updater/verified/`; explicit `Intent` used with `FLAG_MUTABLE` (required by Android 12+ `PackageInstaller` status callbacks).
- **Windows Notification Scripting**: `WINDOWS_TOAST_POWERSHELL_SCRIPT` uses a static script body reading environment variables (`UU_APP_ID`, `UU_TOAST_XML`) with no string interpolation into PowerShell code.
- **Linux Package Manager Handoff**: Uses `--` option termination and never silently auto-executes downloaded artifacts.
- **Docs Preview Server**: `scripts/preview-docs.mjs` escapes HTML in fallback README rendering and enforces strict path-traversal containment (`resolved.startsWith(DOC_ROOT + path.sep)`).
- **Build Scripts**: `scripts/*.sh` enforce `set -euo pipefail` with properly quoted variable expansions.
- **Flutter Native Directory**: Verified that no top-level `/flutter` directory exists in this repository; only the Rust bridge crate `crates/universal-updater-flutter/` is present.

---

## 5. Remediation Scope

Confirmed findings **SEC-001 through SEC-014, SEC-016, and SEC-018** are queued for direct source remediation and regression testing (without adding new crates or fabricating unavailable SHA pins). **SEC-005** (Keystore fallback trade-off), **SEC-010** (macOS `.dmg`/`.pkg`/designated-requirement/notarization validation), **SEC-014** (`security-crypto` alpha pin), **SEC-015** (`O_NOFOLLOW` TOCTOU residual risk), and **SEC-017** (missing `Cargo.lock`/`deny.toml`/unavailable toolchains) will also be documented transparently in `docs/SECURITY_ACCEPTED_RISKS.md`.
