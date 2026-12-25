//! Desktop platform abstraction trait, capability descriptors, authorization
//! tokens, scheduling/notification models, and handoff contracts.

use std::path::{Path, PathBuf};
use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use universal_updater_core::{
    MIN_CHECK_INTERVAL, PlatformTarget, VerifiedUpdateArtifact, Version,
};

use crate::error::{DesktopError, DesktopResult};
use crate::security::SecureTempFile;

/// Desktop operating system family.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopOs {
    /// Microsoft Windows (10/11+, x86_64/arm64/x86).
    Windows,
    /// GNU/Linux desktop or server environment.
    Linux,
    /// Apple macOS (delegates native integration to Phase 6 Swift SDK).
    Macos,
    /// Unsupported operating system.
    Unsupported(String),
}

impl DesktopOs {
    /// Returns the canonical lowercase identifier for this desktop OS.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Unsupported(name) => name.as_str(),
        }
    }
}

/// Detected runtime platform metadata for asset selection and diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopPlatformInfo {
    /// Operating system family.
    pub os: DesktopOs,
    /// Platform/architecture target passed directly into `universal-updater-core`.
    pub target: PlatformTarget,
    /// Optional OS version string when detectable safely.
    pub os_version: Option<String>,
    /// Optional Linux distribution ID from `/etc/os-release` (e.g., `ubuntu`, `fedora`).
    pub distro_id: Option<String>,
    /// Optional Linux `ID_LIKE` ancestry values (e.g., `debian`, `rhel`).
    pub distro_like: Vec<String>,
    /// Optional desktop environment name (e.g., `GNOME`, `KDE`, `Windows Shell`, `Aqua`).
    pub desktop_environment: Option<String>,
    /// Optional display server identifier (`wayland`, `x11`, `win32`, `quartz`, `headless`).
    pub display_server: Option<String>,
}

/// Honest, per-platform desktop capability matrix.
///
/// Direct silent self-installation is always `false`, and user authorization is
/// always `true`, across every supported desktop OS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopCapabilities {
    /// Desktop OS these capabilities apply to.
    pub os: DesktopOs,
    /// True when the OS supports registering periodic background check tasks.
    pub supports_background_scheduler: bool,
    /// Name of the native scheduler mechanism (e.g., `windows-task-scheduler`, `systemd-user-timer`).
    pub scheduler_mechanism: Option<String>,
    /// True when native desktop notifications are supported in the active session.
    pub supports_notifications: bool,
    /// Name of the notification mechanism (e.g., `windows-toast`, `freedesktop-notify-send`).
    pub notification_mechanism: Option<String>,
    /// True when explicit package-manager handoff adapters are available.
    pub supports_package_manager_handoff: bool,
    /// Available package-manager adapter identifiers detected on this host.
    pub available_package_managers: Vec<String>,
    /// Always `false`: downloaded installers are never executed silently.
    pub supports_direct_self_install: bool,
    /// Always `true`: user authorization is required prior to handoff.
    pub requires_user_authorization: bool,
    /// True when OS-level code signing / Gatekeeper / Authenticode applies.
    pub enforces_os_code_signing: bool,
    /// True when macOS UI/Keychain/Gatekeeper handoff delegates to Phase 6 Swift SDK.
    pub delegates_to_phase6_swift_sdk: bool,
    /// Plain-language summary of platform limitations and security behavior.
    pub notes: String,
}

/// App-private, OS-conventional storage directories used by desktop adapters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopStoragePaths {
    /// Root application data directory owned by the updater.
    pub data_dir: PathBuf,
    /// Download staging directory passed to `universal-updater-core`.
    pub downloads_dir: PathBuf,
    /// Directory containing verified artifacts awaiting handoff.
    pub verified_dir: PathBuf,
    /// Durable session persistence directory (`<downloads_dir>/.sessions`).
    pub sessions_dir: PathBuf,
    /// Persistent state directory (e.g., anti-replay watermark backup).
    pub state_dir: PathBuf,
    /// Ephemeral cache directory.
    pub cache_dir: PathBuf,
    /// Optional configuration directory.
    pub config_dir: PathBuf,
    /// App-private temporary working directory (never shared world-writable `/tmp`).
    pub temp_dir: PathBuf,
}

/// Configuration for registering periodic background update **checks**.
///
/// Background tasks only check for updates and optionally notify the user.
/// They never silently download or execute installers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleConfig {
    /// Logical task identifier suffix (sanitized per OS naming rules).
    pub task_name: String,
    /// Absolute path to the host application's updater/check executable.
    pub executable_path: PathBuf,
    /// Explicit CLI arguments passed to `executable_path` (no shell interpretation).
    pub arguments: Vec<String>,
    /// Interval between background update checks (must be >= [`MIN_CHECK_INTERVAL`]).
    pub interval: Duration,
    /// Human-readable description displayed in OS task managers.
    pub description: String,
    /// On Windows/Linux laptops, avoid waking or running while on battery if supported.
    pub skip_on_battery: bool,
    /// When `true`, generate and validate native definitions without mutating OS state.
    pub dry_run: bool,
}

impl ScheduleConfig {
    /// Validates scheduling invariants shared across desktop platforms.
    pub fn validate(&self) -> DesktopResult<()> {
        if self.task_name.trim().is_empty() {
            return Err(DesktopError::Validation(
                "schedule task_name must not be empty".to_owned(),
            ));
        }
        if !self.executable_path.is_absolute() {
            return Err(DesktopError::UnsafePath(
                "schedule executable_path must be absolute".to_owned(),
            ));
        }
        if self.interval < MIN_CHECK_INTERVAL {
            return Err(DesktopError::Validation(format!(
                "schedule interval {:?} is below minimum {:?}",
                self.interval, MIN_CHECK_INTERVAL
            )));
        }
        for arg in &self.arguments {
            if arg.contains('\0') || arg.contains('\r') || arg.contains('\n') {
                return Err(DesktopError::UnsafePath(
                    "schedule argument contains control characters".to_owned(),
                ));
            }
        }
        if self.description.contains('\0')
            || self.description.contains('\r')
            || self.description.contains('\n')
        {
            return Err(DesktopError::Validation(
                "schedule description contains control characters".to_owned(),
            ));
        }
        Ok(())
    }
}

/// Outcome of a background scheduling operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ScheduleOutcome {
    /// Native OS task/timer was registered successfully.
    Registered {
        /// Platform-specific task or unit identifier.
        identifier: String,
        /// Scheduler backend used.
        mechanism: String,
    },
    /// Native OS task/timer was removed successfully.
    Removed {
        /// Platform-specific task or unit identifier.
        identifier: String,
    },
    /// Generated native definition without mutating OS scheduler state.
    DryRunPreview {
        /// Platform-specific task or unit identifier.
        identifier: String,
        /// Rendered native XML or systemd unit content(s).
        artifacts: Vec<(String, String)>,
    },
    /// Active OS or session does not support scheduling (reported honestly).
    Unsupported {
        /// Explanation of why scheduling is unavailable.
        reason: String,
    },
}

/// Urgency level for desktop update notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationUrgency {
    /// Low-priority informational notification.
    Low,
    /// Standard update notification.
    #[default]
    Normal,
    /// Mandatory or security update notification.
    Critical,
}

/// Request to deliver a desktop notification to the signed-in user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationRequest {
    /// Human-readable application display name.
    pub app_name: String,
    /// Notification headline.
    pub title: String,
    /// Notification body text.
    pub body: String,
    /// Optional target release version referenced by this notification.
    pub version: Option<Version>,
    /// Urgency hint mapped to OS notification levels.
    pub urgency: NotificationUrgency,
    /// Optional timeout hint for transient desktop toasts.
    pub timeout: Option<Duration>,
}

impl NotificationRequest {
    /// Validates notification text against control characters and empty titles.
    pub fn validate(&self) -> DesktopResult<()> {
        if self.title.trim().is_empty() {
            return Err(DesktopError::Validation(
                "notification title must not be empty".to_owned(),
            ));
        }
        if self.app_name.trim().is_empty() {
            return Err(DesktopError::Validation(
                "notification app_name must not be empty".to_owned(),
            ));
        }
        for field in [&self.app_name, &self.title, &self.body] {
            if field.contains('\0') {
                return Err(DesktopError::Validation(
                    "notification text contains NUL byte".to_owned(),
                ));
            }
        }
        Ok(())
    }
}

/// Outcome of attempting to show a desktop notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum NotificationOutcome {
    /// Notification was dispatched to the OS notification daemon/service.
    Sent {
        /// Notification backend used.
        mechanism: String,
    },
    /// Notification payload was rendered for preview/testing without OS dispatch.
    Preview {
        /// Backend that would consume the payload.
        mechanism: String,
        /// Rendered payload or argument summary.
        payload: String,
    },
    /// Notification backend is not present in this session (e.g., headless server).
    Unavailable {
        /// Explanation of why notifications could not be delivered.
        reason: String,
    },
}

/// Explicit attestation that the user has authorized an installation handoff.
///
/// The private field prevents accidental construction via struct literals, and
/// deserialization enforces the same invariant as [`Self::explicitly_authorized`].
/// Adapters reject handoff calls unless `confirmed_by_user()` is `true`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UserAuthorization {
    confirmed: bool,
    summary: String,
}

impl<'de> Deserialize<'de> for UserAuthorization {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct RawUserAuthorization {
            confirmed: bool,
            summary: String,
        }

        let raw = RawUserAuthorization::deserialize(deserializer)?;
        if raw.confirmed {
            Self::explicitly_authorized(raw.summary).map_err(serde::de::Error::custom)
        } else {
            Ok(Self::denied(raw.summary))
        }
    }
}

impl UserAuthorization {
    /// Creates an explicit authorization token after presenting update details to the user.
    pub fn explicitly_authorized(summary: impl Into<String>) -> DesktopResult<Self> {
        let text = summary.into();
        if text.trim().is_empty() {
            return Err(DesktopError::Validation(
                "user authorization summary must not be empty".to_owned(),
            ));
        }
        Ok(Self {
            confirmed: true,
            summary: text,
        })
    }

    /// Creates a declined authorization token (causes handoff to return cancelled/error).
    #[must_use]
    pub fn denied(reason: impl Into<String>) -> Self {
        Self {
            confirmed: false,
            summary: reason.into(),
        }
    }

    /// Returns `true` only when the user explicitly approved the handoff.
    #[must_use]
    pub fn confirmed_by_user(&self) -> bool {
        self.confirmed
    }

    /// Returns the human-readable authorization note recorded for auditing.
    #[must_use]
    pub fn summary(&self) -> &str {
        &self.summary
    }
}

/// Supported Linux package-manager adapter kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinuxPackageManagerKind {
    /// Portable AppImage binary (revealed to user; never silently chmod/executed).
    AppImage,
    /// Debian/Ubuntu `.deb` package handed off via `apt` / `pkexec`.
    DebApt,
    /// Fedora/RHEL/openSUSE `.rpm` package handed off via `dnf` / `pkexec`.
    RpmDnf,
    /// Flatpak bundle or ref installed via `flatpak`.
    Flatpak,
    /// Snap package installed via `snap`.
    Snap,
    /// Generic tarball/archive revealed in the file manager.
    ArchiveReveal,
}

impl LinuxPackageManagerKind {
    /// Returns the canonical identifier for this package-manager adapter.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AppImage => "appimage",
            Self::DebApt => "deb_apt",
            Self::RpmDnf => "rpm_dnf",
            Self::Flatpak => "flatpak",
            Self::Snap => "snap",
            Self::ArchiveReveal => "archive_reveal",
        }
    }
}

/// Requested desktop installation handoff mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum HandoffMode {
    /// Highlight/reveal the verified artifact in the native file manager (safest default).
    RevealInFileManager,
    /// Request the OS default handler after explicit user consent (never silent execution).
    OpenWithOsDefault,
    /// Prepare or invoke an explicit Linux package-manager adapter (reviewable command).
    PackageManager {
        /// Selected explicit package manager.
        kind: LinuxPackageManagerKind,
    },
    /// Delegate macOS verification, Keychain, Gatekeeper, and Finder handoff to Phase 6 Swift SDK.
    Phase6SwiftHandoff,
}

/// Parameters for requesting a verified artifact installation handoff.
#[derive(Debug, Clone)]
pub struct HandoffRequest {
    /// Verified artifact produced by `universal-updater-core`.
    pub artifact: VerifiedUpdateArtifact,
    /// Explicit user authorization attestation.
    pub authorization: UserAuthorization,
    /// Requested handoff strategy.
    pub mode: HandoffMode,
    /// When `true`, perform all verification checks and return a preview without launching OS UI.
    pub dry_run: bool,
}

/// Result of a verified desktop installation handoff request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum HandoffOutcome {
    /// Verified artifact was highlighted in Windows Explorer / Linux file manager.
    RevealedInFileManager {
        /// Correlating session identifier.
        session_id: String,
        /// Verified artifact path revealed to the user.
        path: PathBuf,
        /// Native tool or API used.
        mechanism: String,
    },
    /// Verified artifact metadata and OS command were prepared for user confirmation/execution.
    PackageManagerCommandPrepared {
        /// Correlating session identifier.
        session_id: String,
        /// Package-manager adapter identifier.
        manager: String,
        /// Executable program path or name (no shell wrapper).
        program: String,
        /// Explicit argument list passed safely without shell interpolation.
        arguments: Vec<String>,
        /// Human-readable guidance for the host UI or user.
        instructions: String,
    },
    /// Verified artifact was opened with the user's OS default handler after explicit consent.
    OpenedWithUserConsent {
        /// Correlating session identifier.
        session_id: String,
        /// Verified artifact path.
        path: PathBuf,
        /// Native mechanism used.
        mechanism: String,
    },
    /// macOS handoff is owned by Phase 6 (`apple/Sources/UniversalUpdater/Platform/ApplePlatformAdapter.swift`).
    DelegatedToPhase6SwiftSdk {
        /// Correlating session identifier.
        session_id: String,
        /// Verified artifact path validated against SHA-256 and containment.
        path: PathBuf,
        /// Integration instructions pointing to Phase 6.
        notes: String,
    },
    /// Dry-run completed all integrity and security checks without launching OS UI.
    DryRunVerified {
        /// Correlating session identifier.
        session_id: String,
        /// Verified artifact path.
        path: PathBuf,
        /// Handoff mode that passed verification.
        mode: String,
    },
    /// Handoff was declined by the user prior to OS transfer.
    Cancelled {
        /// Correlating session identifier.
        session_id: String,
        /// Reason reported for cancellation.
        reason: String,
    },
}

/// Cross-platform desktop adapter boundary.
///
/// Implementations isolate OS-specific paths, permissions, scheduling,
/// notifications, temp-file creation, and installation handoffs while leaving
/// all update intelligence inside `universal-updater-core`.
#[async_trait]
pub trait DesktopPlatformAdapter: Send + Sync {
    /// Returns detected OS, architecture, distribution, and desktop session info.
    fn platform_info(&self) -> &DesktopPlatformInfo;

    /// Returns honest capability flags for the active desktop environment.
    fn capabilities(&self) -> &DesktopCapabilities;

    /// Returns OS-conventional, app-private storage directories.
    fn storage_paths(&self) -> &DesktopStoragePaths;

    /// Creates app-private updater directories with restrictive permissions.
    fn ensure_secure_storage(&self) -> DesktopResult<()>;

    /// Creates an owner-only, non-executable temporary file inside `storage_paths().temp_dir`.
    fn create_secure_temp_file(
        &self,
        prefix: &str,
        suffix: &str,
    ) -> DesktopResult<SecureTempFile>;

    /// Re-verifies artifact containment, symlink safety, exact size, and SHA-256 digest.
    async fn validate_artifact_for_handoff(
        &self,
        artifact: &VerifiedUpdateArtifact,
        allowed_root: &Path,
    ) -> DesktopResult<PathBuf>;

    /// Registers or previews a periodic background update-check task.
    fn schedule_background_check(&self, config: &ScheduleConfig) -> DesktopResult<ScheduleOutcome>;

    /// Removes a previously registered background update-check task.
    fn remove_background_check(&self, task_name: &str) -> DesktopResult<ScheduleOutcome>;

    /// Delivers a desktop notification when supported by the active session.
    fn send_notification(&self, request: &NotificationRequest) -> DesktopResult<NotificationOutcome>;

    /// Validates authorization and artifact integrity before safe OS handoff.
    ///
    /// Implementations must never silently execute downloaded installers or
    /// bypass OS security controls (UAC/SmartScreen, polkit, Gatekeeper).
    async fn handoff_verified_artifact(
        &self,
        request: &HandoffRequest,
    ) -> DesktopResult<HandoffOutcome>;
}
