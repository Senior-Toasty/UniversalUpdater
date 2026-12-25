//! Native desktop integration SDK for **UniversalUpdater** covering Windows,
//! Linux, and macOS compatibility (reusing Phase 6 Swift/UniFFI on macOS).
//!
//! Design invariants:
//! - All update intelligence (SemVer, policy, Ed25519 manifest verification,
//!   downgrade/replay defense, HTTPS resumable downloads, SHA-256 verification,
//!   14-state lifecycle machine, and durable session recovery) remains strictly
//!   inside `universal-updater-core`.
//! - Pure safe Rust (`forbid(unsafe_code)` inherited from workspace).
//! - Never executes downloaded installers silently or bypasses OS security
//!   controls (UAC/SmartScreen, polkit, Gatekeeper).
//! - Requires explicit [`UserAuthorization`] before every installation handoff.

pub mod adapter;
pub mod error;
pub mod linux;
pub mod macos;
pub mod security;
pub mod updater;
pub mod windows;

pub use adapter::{
    DesktopCapabilities, DesktopOs, DesktopPlatformAdapter, DesktopPlatformInfo,
    DesktopStoragePaths, HandoffMode, HandoffOutcome, HandoffRequest, LinuxPackageManagerKind,
    NotificationOutcome, NotificationRequest, NotificationUrgency, ScheduleConfig,
    ScheduleOutcome, UserAuthorization,
};
pub use error::{DesktopError, DesktopErrorKind, DesktopResult};
pub use linux::{
    AppImageAdapter, DebAptAdapter, FlatpakAdapter, LinuxDesktopAdapter, LinuxDistroInfo,
    LinuxPackageManagerAdapter, PackageManagerCommand, RpmDnfAdapter, SnapAdapter,
    build_notify_send_args, build_systemd_service_unit, build_systemd_timer_unit,
    detect_linux_architecture, detect_linux_desktop_env_from_env, package_manager_adapter,
    parse_os_release, resolve_xdg_paths_from_env,
};
pub use macos::{MacosCompatibilityAdapter, resolve_macos_paths_from_home};
pub use security::{
    SecureTempFile, create_private_temp_file, ensure_private_directory, find_executable_in_path,
    sanitize_app_id, sanitize_unit_name, systemd_quote_exec, validate_contained_regular_file,
    verify_artifact_integrity_before_handoff, xml_escape,
};
pub use updater::{
    DesktopGitHubProviderConfig, DesktopTrustedKey, DesktopUpdater, DesktopUpdaterConfig,
    detect_desktop_adapter,
};
pub use windows::{
    WINDOWS_TOAST_POWERSHELL_SCRIPT, WindowsDesktopAdapter, build_explorer_select_args,
    build_schtasks_create_args, build_schtasks_delete_args, build_task_scheduler_xml,
    build_windows_toast_xml, detect_windows_architecture_from_env, resolve_windows_paths_from_env,
};
