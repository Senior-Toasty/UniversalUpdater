# Accepted & Deferred Security Risks — UniversalUpdater (Phase 10)

This document records confirmed residual risks, unverified supply-chain gaps, and platform limitations that remain open after Phase 10 remediation. Each entry states why it was not closed directly in this environment, its risk profile, and the required follow-up action.

---

## 1. Android Keystore Fallback to Plaintext `SharedPreferences` (`SEC-005`)
- **Severity**: Medium
- **Status**: Accepted Platform Compatibility Risk (Partially Remediated)
- **Location**: `android/universal-updater/src/main/kotlin/io/universalupdater/storage/AndroidStorage.kt`
- **Mitigation Applied**: `saveAntiReplayJson` now writes synchronously via `.commit()` instead of `.apply()` to avoid losing watermarks on abrupt process termination, and logs a warning if `commit()` fails.
- **Residual Risk**: On devices where Android Keystore throws an exception, `antiReplayPreferences()` still falls back to plaintext `Context.MODE_PRIVATE` preferences (`ANTI_REPLAY_FALLBACK_PREFS_NAME`). If Keystore later recovers, subsequent reads consult the encrypted store and can miss watermarks saved to the fallback file, creating a rollback window.
- **Recommended Follow-Up**: For high-security deployments, fail closed on Keystore errors or reconcile/migrate fallback watermarks (taking the monotonic maximum sequence) on recovery.

## 2. CI Action Tag Pinning & Missing `Cargo.lock` / `deny.toml` (`SEC-008`, `SEC-017`)
- **Severity**: Medium (`SEC-008`) / Informational (`SEC-017`)
- **Status**: Open — Requires GitHub/Rust-Enabled Environment
- **Location**: `.github/workflows/ci.yml`, repository root
- **Mitigation Applied**: Added top-level `permissions: contents: read` to `.github/workflows/ci.yml`.
- **Residual Risk**:
  - Third-party GitHub Actions still reference mutable version tags (`@v4`, `@v3`, `@v1`, `@stable`); commit SHAs were deliberately **not** fabricated without access to upstream repositories.
  - No `Cargo.lock` or `deny.toml` is committed, so transitive crate versions, licenses, and RustSec advisories could not be checked.
- **Recommended Follow-Up**: Commit `Cargo.lock` and `deny.toml`, pin every action in `.github/workflows/ci.yml` to a verified 40-character commit SHA, and add CI jobs running `cargo audit` and `cargo deny check`.

## 3. macOS `.dmg`/`.pkg` Signature Authority & Notarization (`SEC-010`)
- **Severity**: Medium
- **Status**: Open — Requires macOS / Xcode Verification
- **Location**: `apple/Sources/UniversalUpdater/Platform/ApplePlatformAdapter.swift`
- **Mitigation Applied**: `AppleStorage.init` now strictly validates `appId` against path traversal/separators/control/BiDi characters; `.pkg` was removed from the incompatible `SecStaticCode` path; and `verifyCodeSignatureIfApplicable` comments were corrected to state honestly that `requirement: nil` performs self-consistency checking only.
- **Residual Risk**: `.dmg` disk images are not mounted/verified, `.pkg` signatures are not checked via `pkgutil --check-signature`, and no designated requirement / Team ID / Developer ID authority or Gatekeeper notarization check is enforced in-process. `KeychainAntiReplayStore.save` also does not yet surface `OSStatus` failures to callers.
- **Recommended Follow-Up**: Implement macOS-tested `SecRequirement` (Team ID / Apple anchor), `pkgutil --check-signature`, `hdiutil`/`spctl` checks, and `KeychainAntiReplayStore` error propagation on a macOS CI runner with Xcode.

## 4. Alpha Android Crypto Dependency (`SEC-014`)
- **Severity**: Low
- **Status**: Open — Requires Android Gradle Verification
- **Location**: `android/gradle/libs.versions.toml:9`
- **Residual Risk**: Pins `androidx.security:security-crypto:1.1.0-alpha06` (an alpha release). Note: `event_queue_capacity` clamping (the other half of SEC-014) is **remediated**.
- **Recommended Follow-Up**: Evaluate migration to a stable release or Android Keystore + Tink directly once Android Gradle builds are available.

## 5. POSIX `O_NOFOLLOW` TOCTOU Window (`SEC-015`)
- **Severity**: Low
- **Status**: Accepted Residual Risk
- **Location**: `crates/universal-updater-core/src/download/mod.rs`, `crates/universal-updater-core/src/download/storage.rs`
- **Residual Risk**: Download/storage code checks `symlink_metadata` before opening `.part` files and removing `.part.meta`, leaving a narrow POSIX TOCTOU window without `libc::O_NOFOLLOW` (`OpenOptionsExt::custom_flags`). Exploitation requires local write access inside the app's private update cache directory.
- **Recommended Follow-Up**: If adding a low-level Unix dependency (`libc` or `rustix`) is approved in a future hardening phase, apply `O_NOFOLLOW` on Unix file opens and `unlink` operations.

## 6. Native Toolchain & Flutter Directory Gaps
- **Missing `/flutter` directory**: Confirmed no top-level `/flutter` Dart package exists in this repository (only the Rust bridge crate `crates/universal-updater-flutter/`).
- **Unavailable build/test/scan environments**: See [`SECURITY_TESTING.md`](./SECURITY_TESTING.md) for the exact list of checks not executed in this container.
