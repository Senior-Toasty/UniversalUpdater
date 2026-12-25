# Desktop Integration Guide (`UniversalUpdater` Phase 7)

This guide covers integrating the native desktop SDK (`crates/universal-updater-desktop`) on **Windows** and **Linux**, and documents how **macOS** reuses the Phase 6 Swift/UniFFI architecture (`crates/universal-updater-apple` and `apple/`).

All update intelligence — SemVer comparison, channel/mandatory/downgrade policies, Ed25519 signed manifest verification, anti-replay protection, HTTPS streaming/resumable downloads, SHA-256 verification, the 14-state lifecycle machine, and durable session recovery — remains centralized inside `crates/universal-updater-core`.

## 1. Architecture Overview

- **`DesktopPlatformAdapter` trait (`src/adapter.rs`)**: Isolates OS detection, capability reporting, app-private storage resolution, owner-only temporary file creation, background scheduling, desktop notifications, pre-handoff integrity re-verification, and installation handoffs.
- **`WindowsDesktopAdapter` (`src/windows.rs`)**:
  - WOW64-aware architecture detection (`ARM64`, `AMD64`/`x86_64`, `x86`).
  - App-private directories under `%LOCALAPPDATA%\<app_id>\UniversalUpdater` and roaming config under `%APPDATA%\<app_id>\UniversalUpdater\config` (rejects UNC paths, traversal, and reserved device names).
  - Windows Task Scheduler 1.2 XML generation (`LeastPrivilege`, XML-escaped, shell interpreters refused) and `schtasks.exe` registration/removal using strict argument arrays.
  - Windows Toast XML generation and static PowerShell WinRT dispatch reading `UU_APP_ID` and `UU_TOAST_XML` strictly from environment variables (zero source interpolation).
  - Explorer reveal handoff via `explorer.exe /select,<path>`. Never auto-executes `.exe`/`.msi`/`.msix` installers.
- **`LinuxDesktopAdapter` (`src/linux.rs`)**:
  - Strict XDG Base Directory resolution (relative `XDG_*` overrides ignored per spec; falls back to `$HOME` defaults).
  - `/etc/os-release` distribution parsing and desktop environment / display-server (`wayland`, `x11`, `headless`) detection.
  - Owner-only `0o700` directories and `0o600` non-executable temporary files created with `create_new(true)`.
  - Hardened `systemd` user `.service` (`NoNewPrivileges=true`, `PrivateTmp=true`, `ProtectSystem=strict`) and `.timer` units enforcing `MIN_CHECK_INTERVAL` (15 minutes).
  - Desktop notifications via `notify-send` using `--` option termination to prevent flag injection; reports `Unavailable` honestly on headless sessions.
  - Explicit package-manager handoff adapters (`AppImage`, `deb`/`apt`, `rpm`/`dnf`, `Flatpak`, `Snap`, `ArchiveReveal`) that validate extensions and return reviewable argument vectors without silently elevating or installing.
- **`MacosCompatibilityAdapter` (`src/macos.rs`)**:
  - Reuses Phase 6 (`crates/universal-updater-apple` + `apple/` Swift Package Manager SDK).
  - Mirrors `AppleStorage.swift` path conventions (`~/Library/Application Support/<app_id>/UniversalUpdater`).
  - Validates containment and SHA-256 and delegates final code-signature verification (`SecStaticCodeCheckValidity`), Gatekeeper compliance, and Finder reveal to `ApplePlatformAdapter.handoff(...)`.
- **`DesktopUpdater` (`src/updater.rs`)**: High-level SDK facade connecting `universal_updater_core::UpdateOrchestrator` to the active `DesktopPlatformAdapter`.

## 2. Supported Platform Matrix & Status

| Platform | Architectures | Storage Paths | Scheduler | Notifications | Handoff | Verification Status |
| --- | --- | --- | --- | --- | --- | --- |
| **Windows 10/11+** | `x86_64`, `arm64`, `x86` (WOW64-aware) | `%LOCALAPPDATA%` / `%APPDATA%` | Task Scheduler XML v1.2 + `schtasks.exe` (`LeastPrivilege`) | Toast XML + env-var WinRT script | `explorer.exe /select,<path>` | Implemented; native Windows runtime tests pending `windows-latest` CI |
| **Linux** | `x86_64`, `arm64`, `armv7` | XDG Base Directory (`0o700`/`0o600`) | `systemd --user` `.service`/`.timer` (optional) | `notify-send --` (graphical session) | `xdg-open` reveal + explicit package-manager command adapters | Implemented; Rust compilation & runtime tests pending Rust/CI host |
| **macOS 12+** | `arm64`, `x86_64` (universal via Phase 6) | `~/Library/Application Support` | Delegated to host app (`launchd`) | Delegated to host app (`UNUserNotificationCenter`) | Delegated to Phase 6 `ApplePlatformAdapter` | Compatibility adapter implemented; Xcode/Swift tests pending `macos-14` CI |

**Unsupported across all desktop platforms (by design)**:
- Silent/unattended execution of downloaded installers.
- Bypassing UAC, SmartScreen, polkit, Gatekeeper, notarization, or code signing.
- React, Electron, or web-based updater frameworks.

## 3. Security Guarantees

1. **Pure safe Rust**: `unsafe_code = "forbid"` inherited from the workspace root.
2. **No silent execution**: `DesktopCapabilities::supports_direct_self_install` is always `false`; `requires_user_authorization` is always `true`.
3. **Explicit user authorization**: `HandoffRequest` requires `UserAuthorization::explicitly_authorized(...)`; denied requests return `DesktopError::UserAuthorizationRequired` without marking the session failed.
4. **Pre-handoff re-verification**: Every handoff re-checks path containment, rejects symlinks, verifies exact byte length, and recomputes streaming SHA-256 against the signed manifest record.
5. **Path traversal & injection resistance**: Rejects `..`, Windows reserved device names, UNC network roots, control characters, shell interpreters in Task Scheduler XML, unescaped XML/systemd arguments, and flag injection in `notify-send`.
6. **Recovery preservation**: Failed handoffs transition to `Failed` while preserving persisted session records so callers can inspect errors, re-verify, or clean up.

## 4. Developer API Reference

| Symbol | Purpose |
| --- | --- |
| `DesktopUpdater::new(config)` | Initialize updater with auto-detected OS adapter |
| `DesktopUpdater::with_adapter(config, adapter)` | Initialize with explicit adapter (custom hosts / tests) |
| `platform_info()` / `capabilities()` / `storage_paths()` | Inspect detected OS, honest capabilities, and paths |
| `check_for_updates()` / `check_with_manifest(&bytes)` | Run update check via provider or signed manifest |
| `download_update()` / `pause_download()` / `resume_download()` / `cancel_update(reason)` | Manage verified streaming downloads |
| `subscribe_events()` | Subscribe to ordered `EventSubscription` (including progress) |
| `status()` / `verified_artifact()` / `export_anti_replay_state()` | Query state, verified artifact, and anti-replay state |
| `recover_sessions()` / `cleanup_expired_sessions()` | Post-crash recovery (with re-verification) and cleanup |
| `schedule_background_checks(&cfg)` / `remove_background_checks(name)` | Manage or dry-run native background check schedules |
| `notify(&req)` | Send desktop notification if supported by the active session |
| `request_install_handoff(&req)` | Verify authorization + integrity and execute safe OS handoff |
| `mark_installation_completed(&id)` / `mark_installation_failed(&id, reason)` | Record terminal handoff result |

## 5. Integration Examples

### Initialize, Check, Download, and Hand Off

```rust
use universal_updater_desktop::{
    DesktopTrustedKey, DesktopUpdater, DesktopUpdaterConfig, HandoffMode, HandoffRequest,
    UserAuthorization,
};

# async fn run() -> universal_updater_desktop::DesktopResult<()> {
let config = DesktopUpdaterConfig {
    app_id: "com.example.desktop".to_owned(),
    installed_version: "1.0.0".to_owned(),
    channel: universal_updater_core::ReleaseChannel::Stable,
    min_supported_version: None,
    allow_downgrade: false,
    require_signed_manifest: true,
    trusted_keys: vec![DesktopTrustedKey {
        key_id: "prod-2026-01".to_owned(),
        public_key_hex: "<64-char-ed25519-public-key-hex>".to_owned(),
    }],
    github_provider: None,
    anti_replay: None,
    max_concurrent_downloads: Some(2),
    max_asset_size: None,
    session_ttl_seconds: Some(7 * 24 * 3600),
    event_queue_capacity: Some(128),
    is_offline: false,
    allow_loopback_http_for_tests: false,
};

let updater = DesktopUpdater::new(config)?;
let outcome = updater.check_for_updates().await?;
if outcome.eligibility.is_available() {
    let artifact = updater.download_update().await?;
    // Prompt the user explicitly before calling request_install_handoff:
    let auth = UserAuthorization::explicitly_authorized("user clicked Install Update")?;
    let handoff = updater
        .request_install_handoff(&HandoffRequest {
            artifact,
            authorization: auth,
            mode: HandoffMode::RevealInFileManager,
            dry_run: false,
        })
        .await?;
    println!("Handoff result: {handoff:?}");
}
# Ok(())
# }
```

### Explicit Linux Package-Manager Adapter

```rust
use universal_updater_desktop::{HandoffMode, LinuxPackageManagerKind};

let mode = HandoffMode::PackageManager {
    kind: LinuxPackageManagerKind::DebApt, // or AppImage, RpmDnf, Flatpak, Snap, ArchiveReveal
};
```

This returns `HandoffOutcome::PackageManagerCommandPrepared` with `program = "pkexec"` and `arguments = ["apt", "install", "--", "<verified-path>"]` so the host application displays the action for explicit user confirmation rather than invoking package managers silently.

## 6. Build and Testing Instructions

```bash
# Formatting, clippy, tests, and docs (Linux, Windows, or macOS host with Rust)
cargo fmt --all -- --check
cargo clippy -p universal-updater-desktop --all-targets -- -D warnings
cargo test -p universal-updater-desktop --features test-insecure-http
RUSTDOCFLAGS="-D warnings" cargo doc -p universal-updater-desktop --no-deps
```

## 7. Known Limitations

- **Untested live OS integrations in current environment**: This development container has no `rustc`, `cargo`, `swift`, `xcodebuild`, Windows host, or graphical Linux session (`systemd --user`, `notify-send`, `xdg-open`). Verification here was static-only.
- **In-process WinRT/D-Bus bindings**: Windows Toast/Task Scheduler and Linux notifications/systemd use safe out-of-process OS utilities (`schtasks.exe`, PowerShell WinRT script via env vars, `systemctl --user`, `notify-send`, `xdg-open`) to stay 100% pure safe Rust (`unsafe_code = "forbid"`) with zero extra native dependencies.
- **Non-systemd Linux distros**: Distros without `systemd` (e.g., Alpine, Void, containers) report `ScheduleOutcome::Unsupported` honestly.
- **Headless Linux servers**: Sessions without `WAYLAND_DISPLAY`/`DISPLAY` or `notify-send` report `NotificationOutcome::Unavailable` honestly.
- **macOS direct scheduling/notifications**: Remain owned by the signed Phase 6 Swift host application (`launchd`, `UNUserNotificationCenter`, Keychain, Gatekeeper `SecStaticCodeCheckValidity`).
- **Windows Authenticode inspection**: Handoff relies on Windows SmartScreen/UAC/OS installer signature prompts; in-process `WinVerifyTrust` FFI is intentionally excluded while `unsafe_code = "forbid"` applies workspace-wide.
