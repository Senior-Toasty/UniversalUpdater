# UniversalUpdater Security Architecture & Threat Model (Phase 9 & Phase 10)

> **Phase 10 Independent Audit & Remediation**: See [`SECURITY_AUDIT_REPORT.md`](./SECURITY_AUDIT_REPORT.md), [`SECURITY_REMEDIATION_REPORT.md`](./SECURITY_REMEDIATION_REPORT.md), [`SECURITY_TESTING.md`](./SECURITY_TESTING.md), and [`SECURITY_ACCEPTED_RISKS.md`](./SECURITY_ACCEPTED_RISKS.md) for the independent audit findings (`SEC-001`–`SEC-018`), fixes implemented, regression tests added, and remaining accepted risks.

## 1. Security Architecture Overview

UniversalUpdater centralizes all security-critical logic inside the shared Rust 2024 core crate (`crates/universal-updater-core`, `unsafe_code = "forbid"`). Platform adapters for Android (`universal-updater-jni`, `android/`), Flutter (`universal-updater-flutter`), Apple (`universal-updater-apple`, `apple/`), and Desktop (`universal-updater-desktop`) act as thin lifecycle, persistence, notification, and OS-authorized installation handoff shells.

Core trust invariants:
- **Fail-closed verification pipeline**: Every update artifact must pass strict Ed25519 manifest signature verification (over canonical binary bytes), key trust/revocation/expiry checks, scope matching, expiration/clock-skew validation, anti-replay and downgrade guards, HTTPS/redirect/size/content validation, and streaming constant-time SHA-256 verification before handoff.
- **No automatic execution**: The shared core and all platform adapters never silently install or execute downloaded artifacts.
- **Untrusted persistence**: Persisted sessions, `.part.meta` sidecars, and cached artifact records never confer trust across restarts. Recovery re-verifies the signed manifest and on-disk SHA-256 from scratch.
- **Single cryptographic stack**: Ed25519 (`ed25519-dalek` 2.1), SHA-256 (`sha2` 0.10), and TLS 1.2+ (`reqwest` 0.12 with `rustls-tls`). No duplicate or custom crypto primitives.

## 2. Threat Model

### Assets Protected
1. **Installed application binary integrity** — preventing execution of tampered, spoofed, or downgraded code.
2. **Release signing trust chain** — trusted Ed25519 public keys, revocation tombstones, and anti-replay sequence watermarks.
3. **Host credentials & tokens** — GitHub/GitLab/custom API bearer or private tokens supplied at runtime.
4. **Device filesystem & user data** — preventing arbitrary file overwrite, symlink traversal, or exposure of partial artifacts.
5. **Diagnostics & logs** — preventing secret tokens, URL queries, ANSI escapes, or BiDi spoof text from leaking into logs or UI.

### Trust Boundaries
1. **Remote provider / CDN -> `ProviderHttpClient` & `DownloadEngine`**: All network metadata, redirect targets, status codes, headers, and artifact streams are untrusted.
2. **Release manifest JSON -> `verify_manifest_json`**: Manifests are untrusted until duplicate-key checks, strict schema decoding, and strict Ed25519 signature verification succeed.
3. **Local disk (`.sessions`, `.part`, `.part.meta`, `.quarantine`) -> `FileSessionStore` & `discover_recoverable_downloads`**: Files may be truncated, corrupted, tampered with, or replaced with symlinks between runs.
4. **Host platform adapter -> Rust core**: Bridge DTOs, queue sizes, concurrency parameters, and callbacks are clamped/validated; credentials are redacted in `Debug` output.
5. **Verified artifact -> OS installer / file manager**: Android `PackageInstaller.Session`, macOS read-only `SecStaticCodeCheckValidity` + Finder reveal, Windows `explorer.exe /select,`, Linux `xdg-open` / explicit non-auto-executing package-manager commands.

### Attack Surfaces
- Provider REST APIs (GitHub, GitLab, Generic HTTPS, Self-Hosted) and redirect hops
- Signed manifest JSON envelopes and metadata fields
- Binary download streams, `Range`/`Content-Range`/`Content-Length`/`Retry-After` headers
- Local filesystem paths, asset filenames, symlinks, temporary files, and quarantine storage
- Persisted update sessions and anti-replay state across restarts
- Cross-language FFI/JNI bridge configurations and event queues
- Diagnostic logs, tracing events, and returned error messages

### Security-Control Matrix

| Threat ID | Threat / Attack Scenario | Mitigation & Implementation | Test Coverage |
| --- | --- | --- | --- |
| T-01 | Forged or tampered manifest signature | `verify_manifest` (`src/manifest.rs`) uses `ed25519_dalek::VerifyingKey::verify_strict` over domain-separated big-endian `canonical_signing_bytes()` before trusting any field. | `security_phase9::rejects_invalid_signature_wrong_signer_and_malformed_hex`, `core_unit_and_security.rs` |
| T-02 | Use of unknown, revoked, weak, or expired signing key | `TrustedKeyStore` (`src/security.rs`) rejects weak/small-order keys (`is_weak()`), records permanent revocation tombstones for both `key_id` and raw 32-byte key material, enforces optional `not_after` expiry via `get_at(key_id, now)`, and returns distinct errors. | `security_phase9::key_revocation_tombstones_expiry_rotation_and_weak_key_rejection` |
| T-03 | Duplicate JSON key / parser differential / nesting DoS / trailing data | `reject_duplicate_json_keys` (`src/security.rs`) performs streaming key tracking with `BTreeSet` per object, `MAX_JSON_DEPTH = 64`, `deserializer.end()`, and `#[serde(deny_unknown_fields)]`. Called on manifests and session loads. | `security_phase9::rejects_duplicate_json_keys_unicode_escapes_trailing_data_and_deep_nesting` |
| T-04 | Expired, future-dated, or malformed manifest metadata | Strict checks on `schema_version`, `published_at`/`expires_at` (`checked_add_signed`), `validate_identifier` (`MAX_IDENTIFIER_LEN = 128`, no control/BiDi chars), `release_notes` (`MAX_RELEASE_NOTES_LEN = 65536`), and `Version` (`MAX_VERSION_LEN = 256`). | `security_phase9::rejects_expired_future_malformed_metadata_replay_and_downgrade` |
| T-05 | Manifest replay or incomplete anti-replay bypass | Monotonic `sequence` enforcement; equal non-zero sequence **fails closed** when stored `last_verified_version` or `last_verified_sha256` is missing (`!version_matches \|\| !hash_matches`). | `security_phase9::rejects_expired_future_malformed_metadata_replay_and_downgrade` |
| T-06 | Anti-replay rollback during crash recovery | `UpdateOrchestrator::recover_sessions` (`src/orchestrator.rs`) merges persisted session watermarks via `merge_anti_replay` (retaining highest sequence and failing closed on conflicting version/SHA-256 at equal sequence) and selects candidates deterministically via `restorable_rank`. | `security_phase9::recovery_merges_anti_replay_and_rejects_replayed_or_corrupt_sessions` |
| T-07 | Version downgrade attack | `verify_manifest` rejects `candidate < installed` unless `policy.allow_downgrade == true`; `min_supported_version` invariant enforced. | `security_phase9::rejects_expired_future_malformed_metadata_replay_and_downgrade`, `orchestration_phase3.rs` |
| T-08 | Cleartext HTTP, TLS downgrade, or redirect abuse | `UrlPolicy` enforces HTTPS (`min_tls_version(TLS_1_2)` + `https_only`), blocks HTTPS->HTTP downgrades even in loopback test mode, caps redirects (`MAX_REDIRECTS = 5`), and supports host allowlisting via `with_allowed_hosts`. | `security_phase9::url_policy_blocks_http_metadata_unspecified_link_local_and_disallowed_hosts`, `security_phase9::redirect_limit_and_https_downgrade_are_enforced_by_url_policy` |
| T-09 | Server-controlled URL SSRF (cloud metadata / link-local / unspecified IP) | `UrlPolicy::is_blocked_metadata_or_unspecified_host` blocks `metadata.google.internal`, `metadata.goog`, `instance-data`, `169.254.169.254`, `169.254.170.2`, `100.100.100.200`, unspecified/link-local/broadcast IPv4, and unspecified/`fe80::/10`/IPv4-mapped IPv6 by default. | `security_phase9::url_policy_blocks_http_metadata_unspecified_link_local_and_disallowed_hosts` |
| T-10 | Credential leakage across redirects or forbidden header injection | `ProviderHttpClient` (`src/provider/http.rs`) uses `Policy::none()` with manual redirect loop stripping all auth headers cross-origin; `FORBIDDEN_AUTH_HEADERS` blocks `host`, `content-length`, `transfer-encoding`, `connection`, `accept-encoding`, `user-agent`, `proxy-authorization`, `cookie`, `content-type`, `accept`, `range`, `if-range`. | `security_phase9::provider_auth_rejects_forbidden_headers_and_redacts_debug`, `providers_phase8.rs` |
| T-11 | Oversized responses, HTML error pages, unexpected HTTP 206 | Streaming reads enforce `max_asset_size`/`max_metadata_size`, `Content-Length` validation, HTML sniffing rejection, `max_bytes == 0` guard, and explicit rejection of `206 Partial Content` when not resuming. | `security_phase9::download_engine_rejects_unexpected_206_and_oversized_and_html_responses`, `download_engine_phase2.rs` |
| T-12 | Path traversal, BiDi/control characters, or leading-dash filenames | `sanitize_asset_filename` (`src/security.rs`) rejects separators, `..`, trailing `.`, leading `-`, Windows reserved names, `< > " \| ? * : \0`, and Unicode control/BiDi chars. `AndroidStorage.stageVerifiedArtifact` mirrors these checks + canonical path containment. | `security_phase9::sanitizes_filenames_against_traversal_leading_dash_bidi_and_reserved` |
| T-13 | Symlink attacks & unsafe file permissions | `symlink_metadata` rejects symlinks/non-regular files across `compute_file_sha256`, `verify_file_integrity`, `download/storage.rs`, `FileSessionStore`, `ApplePlatformAdapter.validateMacOSArtifactFile`, and `AndroidStorage.stageVerifiedArtifact`. Unix modes: `0o700` private dirs (`.sessions`, `.quarantine`), `0o600` temp/session/quarantine/systemd unit files, `0o644` finalized verified artifacts; `create_new(true)` + parent dir `sync_all()`. | `security_phase9::rejects_symlinks_across_hashing_integrity_recovery_and_session_store`, `security_phase9::quarantine_and_session_files_use_private_permissions` |
| T-14 | Partial artifact exposure, quarantine collision, or corrupted recovery | Unique timestamp+counter `.invalid` filenames inside `.quarantine` (`0o700`/`0o600`); `.part` files never promoted until streaming SHA-256 matches; `FileSessionStore` rejects duplicate-key/corrupt JSON cleanly and unlinks symlink entries without following. | `security_phase9::quarantine_and_session_files_use_private_permissions`, `security_phase9::recovery_merges_anti_replay_and_rejects_replayed_or_corrupt_sessions` |
| T-15 | Unbounded retries, queues, memory growth, or concurrent races | `UpdatePolicy::validate()` enforces bounds; `DownloadEngine` caps in-memory tracking (`MAX_TRACKED_DOWNLOADS = 256`) and evicts terminal entries; bridges clamp `event_queue_capacity` (`1..=4096`) and `max_concurrent_downloads` (`1..=8`); `UpdateOrchestrator` rejects overlapping operations with `OperationInProgress`. | `security_phase9::policy_validate_enforces_phase9_resource_bounds`, `security_phase9::concurrent_checks_are_serialized_and_conflicts_rejected` |
| T-16 | Credential or control-char leakage in logs/diagnostics/Debug | `sanitize_diagnostic_text` strips control/BiDi/ANSI characters, truncates on valid UTF-8 boundaries, and redacts `bearer `, `private-token:`, `private-token=`, `access_token=`, `token=`, `authorization:`; `redact_url` strips query/fragment/userinfo; manual `Debug` redaction on `ProviderAuth` and JNI/Flutter/Apple GitHub provider config DTOs. | `security_phase9::sanitize_diagnostic_text_and_redact_url_prevent_secret_and_control_leakage`, `security_phase9::provider_auth_rejects_forbidden_headers_and_redacts_debug` |
| T-17 | Android APK certificate verification bypass on empty metadata | `ApkInstaller.beginInstallation` (`android/`) fails closed when `verifyCertificateMatch == true` and either installed or archive certificate digest sets are empty (not only when both are non-empty and disjoint). | Pending Android Gradle/Robolectric/device tests (requires Android SDK) |
| T-18 | Desktop Linux systemd unit symlink overwrite | `crates/universal-updater-desktop/src/linux.rs` writes `.service`/`.timer` units via `write_unit_file_atomic` (symlink rejection, `create_new(true)`, `0o600`, `sync_all`, atomic rename). | Pending Linux Rust test run (requires `rustc`/`cargo`) |

## 3. Cryptographic Key Lifecycle

1. **Generation (offline only)**: Generate Ed25519 keypairs in an air-gapped or HSM-backed release environment. Never enable the `signing` Cargo feature in client builds or embed private keys in apps or repositories.
2. **Registration**: Ship trusted 32-byte public keys via `TrustedKeyStore::add_key_hex`, `add_key_bytes`, or `add_key_with_expiry`. Weak/small-order subgroup points are rejected automatically.
3. **Rotation**: Add the new public key (`prod-YYYY-MM`) in a release before switching the signing pipeline to the new `key_id`. Keep both keys active during the overlap window.
4. **Revocation**: Call `revoke_key(old_id)` to remove the active key and record permanent tombstones for both the identifier and raw 32-byte public key material. Re-adding either the same ID or same raw bytes under an alias is rejected.
5. **Expiration**: Use `add_key_with_expiry` to bound key lifetimes; `get_at(key_id, now)` distinguishes `revoked`, `unknown`, and `expired` keys.

## 4. Manifest Security Specification

See [docs/MANIFEST_SPEC.md](MANIFEST_SPEC.md) for the full wire format and canonical binary encoding. Phase 9 adds:
- Duplicate JSON key rejection (including Unicode-escaped duplicates like `\u0061pp_id`), trailing-token rejection, and nesting ceiling (`MAX_JSON_DEPTH = 64`).
- Strict Ed25519 signature verification (`verify_strict`).
- Field length and BiDi/control-character validation on `key_id`, `app_id`, `release_notes`, and `Version`.
- Fail-closed equal-sequence anti-replay enforcement when stored `last_verified_version` or `last_verified_sha256` is absent.
- `checked_add_signed` arithmetic for clock-skew checks.

## 5. Recovery & Reliability Behavior

- **Interrupted downloads**: Partial `.part` files and `.part.meta` sidecars are validated with `symlink_metadata`, `require_regular_file`, and exact byte count (`bytes_written == resume_offset`) before issuing `Range`/`If-Range`. Unexpected `206` responses when not resuming restart safely or fail cleanly.
- **Session recovery**: `UpdateOrchestrator::recover_sessions` merges anti-replay watermarks monotonically across persisted sessions (failing closed on conflicting version/SHA-256 at equal non-zero sequence), selects at most one restorable session deterministically (state priority -> manifest sequence -> `updated_at` -> `session_id`), and independently re-verifies the signed manifest and on-disk SHA-256 before ever returning `ReadyForInstallation`.
- **Corrupted or expired cleanup**: Corrupt, oversized, symlinked, or duplicate-key session files are surfaced as `LoadedSessionEntry::Corrupt` and discarded safely; symlinked entries are unlinked without following the target.
- **Failure recovery**: `handle_check_fallback` clears any stale `active_manifest` so an earlier check cannot be reused after a failed check. Diagnostic errors written to sessions are sanitized and length-capped.

## 6. Resource & Concurrency Defaults

| Constant / Parameter | Default / Cap | Location |
| --- | --- | --- |
| `MAX_REDIRECTS` | `5` hops | `crates/universal-updater-core/src/security.rs` |
| `MAX_IDENTIFIER_LEN` | `128` bytes | `crates/universal-updater-core/src/security.rs` |
| `MAX_JSON_DEPTH` | `64` levels | `crates/universal-updater-core/src/security.rs` |
| `MAX_RELEASE_NOTES_LEN` | `65,536` bytes (64 KiB) | `crates/universal-updater-core/src/manifest.rs` |
| `MAX_VERSION_LEN` | `256` bytes | `crates/universal-updater-core/src/version.rs` |
| `MAX_RETRIES_LIMIT` | `10` attempts | `crates/universal-updater-core/src/policy.rs` |
| `MAX_RETRY_DELAY` | `300s` (5 min) | `crates/universal-updater-core/src/policy.rs` |
| `MAX_CLOCK_SKEW` | `86,400s` (24 h) | `crates/universal-updater-core/src/policy.rs` |
| `MAX_RETRY_AFTER_SECS` | `3,600s` (1 h) | `crates/universal-updater-core/src/provider/http.rs` |
| `DEFAULT_MAX_METADATA_SIZE` | `4 MiB` | `crates/universal-updater-core/src/policy.rs` |
| `DEFAULT_MAX_ASSET_SIZE` | `512 MiB` | `crates/universal-updater-core/src/policy.rs` |
| `MAX_METADATA_FILE_BYTES` | `256 KiB` | `crates/universal-updater-core/src/download/storage.rs` |
| `MAX_TRACKED_DOWNLOADS` | `256` entries | `crates/universal-updater-core/src/download/mod.rs` |
| `MAX_SESSION_FILE_BYTES` | `2 MiB` | `crates/universal-updater-core/src/session.rs` |
| `MAX_SESSION_ENTRIES` | `1,024` entries | `crates/universal-updater-core/src/session.rs` |
| Bridge `event_queue_capacity` | `1..=4,096` (default `256`) | JNI, Flutter, Apple bridges |
| Bridge `max_concurrent_downloads` | `1..=8` (default `2`) | JNI, Flutter, Apple bridges |

## 7. Platform Security Limitations & Remaining Risks

- **Android (`AndroidStorage.kt`)**: If Android Keystore / `EncryptedSharedPreferences` initialization fails on a device, `antiReplayPreferences()` currently falls back to plaintext `Context.MODE_PRIVATE` `SharedPreferences`. Rooted devices or backup-enabled apps could roll back the stored watermark unless `android:allowBackup="false"` and Keystore availability checks are enforced by the host app.
- **Android sideloading**: APK installation requires user-granted `REQUEST_INSTALL_PACKAGES` and OS confirmation via `PackageInstaller.Session`.
- **Android Gradle**: `stageVerifiedArtifact` uses `java.nio.file.Files.isSymbolicLink` guarded by `Build.VERSION.SDK_INT >= O` (matches `minSdk 26`).
- **Apple iOS / iPadOS**: Direct self-update and binary replacement are prohibited by Apple platform policy; handoff redirects to App Store / TestFlight / MDM.
- **Apple macOS**: The adapter performs read-only `SecStaticCodeCheckValidity` and reveals verified artifacts in Finder; it does not strip quarantine flags or invoke installers. Host apps remain responsible for Developer ID signing and notarization.
- **Flutter**: The Rust bridge crate (`universal-updater-flutter`) enforces all core checks and resource clamps, but the Dart/Flutter package (`flutter/universal_updater/`) is not yet implemented.
- **Desktop Windows / Linux**: Windows ACLs and native Linux desktop daemons (`systemd --user`, `notify-send`, `xdg-open`) require OS-specific runtime verification. Symlink defenses are strongest on Unix where `symlink_metadata`, `0o700`/`0o600`, and `create_new(true)` apply directly.
- **Anti-replay persistence & key revocation distribution**: The core enforces in-memory watermarks and revocation tombstones, but host applications must durably persist `AntiReplayState` and deliver updated key sets / revocation lists out-of-band (e.g., via app updates or a separate authenticated channel).
- **Host-side DNS rebinding / TOCTOU**: `UrlPolicy` validates literal IPs and metadata hostnames prior to request dispatch; it does not implement a custom DNS resolver pin against DNS rebinding to private RFC 1918 networks. Organizations using private self-hosted servers should combine `UrlPolicy::with_allowed_hosts(...)` with strict TLS certificates.

## 8. Dependency Audit Summary

Audited across all five workspace manifests (`Cargo.toml` and `crates/*/Cargo.toml`):
- **Single cryptographic stack**: `ed25519-dalek = "2.1"` (`default-features = false, features = ["std"]`), `sha2 = "0.10"`, `reqwest = "0.12"` (`default-features = false, features = ["json", "stream", "rustls-tls"]`). No OpenSSL/native-tls or duplicate signature/hash crates.
- **Core dependencies**: `async-trait = "0.1"`, `chrono = "0.4"` (`default-features = false`), `serde = "1"`, `serde_json = "1"`, `thiserror = "2"`, `tokio = "1"` (scoped features), `tracing = "0.1"`, `url = "2"`.
- **Bridge-only dependencies**: `jni = "0.21"` (`universal-updater-jni`, sole crate allowing `unsafe_code` for exported JNI symbols), optional `flutter_rust_bridge = "2"` (`universal-updater-flutter`), optional `uniffi = "0.28"` (`universal-updater-apple`).
- **Dev-only**: `proptest = "1"` (core), `ed25519-dalek = "2.1"` (tests in bridge/desktop crates), `signing` and `test-insecure-http` features enabled strictly via `[dev-dependencies]`.
- **Lockfile / advisory scan status**: No `Cargo.lock` exists in the repository root, and `cargo`, `cargo-audit`, and `cargo-deny` are **not installed** in this container. Transitive crate versions and live RUSTSEC advisories **could not be scanned** here and must be checked in CI or a developer environment with Rust installed.

## 9. Security Testing Instructions

Run the following on a host or CI runner with Rust 1.85+ (and `cargo-audit` / `cargo-deny` installed):

```bash
# Formatting, lints, and full test suite (including Phase 9 security tests)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo test -p universal-updater-core --test security_phase9
cargo test -p universal-updater-apple --features test-insecure-http
cargo test -p universal-updater-desktop --features test-insecure-http
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps

# Generate Cargo.lock and audit transitive dependencies
cargo generate-lockfile
cargo audit
cargo deny check advisories bans sources

# Platform adapter tests (require JDK/Android SDK or macOS/Xcode)
cd android && gradle :universal-updater:testDebugUnitTest
cd apple && swift test
```
