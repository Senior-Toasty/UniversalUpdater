//! Native GNU/Linux desktop integration adapter.
//!
//! Responsibilities isolated here:
//! - XDG Base Directory resolution (ignoring relative env vars per spec).
//! - Linux distribution (`/etc/os-release`) and desktop session detection.
//! - Owner-only (`0o700`) directories and (`0o600`) non-executable temp files.
//! - Hardened `systemd` user `.service` and `.timer` unit generation & `systemctl --user`.
//! - Desktop notifications via `notify-send` using `--` option termination.
//! - Safe verified artifact reveal via `xdg-open` on the parent directory.
//! - Explicit package-manager handoff adapters (`AppImage`, `deb`/`apt`, `rpm`/`dnf`,
//!   `Flatpak`, `Snap`, `ArchiveReveal`) that return reviewable command arrays and
//!   never silently elevate or install downloaded artifacts.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use universal_updater_core::{Architecture, Platform, PlatformTarget, VerifiedUpdateArtifact};

use crate::adapter::{
    DesktopCapabilities, DesktopOs, DesktopPlatformAdapter, DesktopPlatformInfo,
    DesktopStoragePaths, HandoffMode, HandoffOutcome, HandoffRequest, LinuxPackageManagerKind,
    NotificationOutcome, NotificationRequest, NotificationUrgency, ScheduleConfig,
    ScheduleOutcome,
};
use crate::error::{DesktopError, DesktopResult};
use crate::security::{
    SecureTempFile, create_private_temp_file, ensure_private_directory, find_executable_in_path,
    sanitize_app_id, sanitize_unit_name, systemd_quote_exec,
    verify_artifact_integrity_before_handoff,
};

/// Parsed Linux distribution metadata from `/etc/os-release`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinuxDistroInfo {
    /// Lowercase `ID` (e.g., `ubuntu`, `fedora`, `arch`, `alpine`).
    pub id: Option<String>,
    /// Whitespace-separated `ID_LIKE` ancestry list.
    pub id_like: Vec<String>,
    /// `VERSION_ID` when present.
    pub version_id: Option<String>,
    /// Human-readable `PRETTY_NAME` when present.
    pub pretty_name: Option<String>,
}

/// Parses `/etc/os-release` key/value text without invoking shells.
#[must_use]
pub fn parse_os_release(content: &str) -> LinuxDistroInfo {
    let mut info = LinuxDistroInfo::default();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, raw_val)) = trimmed.split_once('=') else {
            continue;
        };
        let val = unquote_os_release_value(raw_val.trim());
        match key.trim() {
            "ID" if !val.is_empty() => info.id = Some(val.to_ascii_lowercase()),
            "ID_LIKE" if !val.is_empty() => {
                info.id_like = val
                    .split_whitespace()
                    .map(str::to_ascii_lowercase)
                    .collect();
            }
            "VERSION_ID" if !val.is_empty() => info.version_id = Some(val),
            "PRETTY_NAME" if !val.is_empty() => info.pretty_name = Some(val),
            _ => {}
        }
    }
    info
}

fn unquote_os_release_value(raw: &str) -> String {
    if raw.len() >= 2
        && ((raw.starts_with('"') && raw.ends_with('"'))
            || (raw.starts_with('\'') && raw.ends_with('\'')))
    {
        raw[1..raw.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
    } else {
        raw.to_owned()
    }
}

/// Detects active Linux desktop environment and display server from session env vars.
#[must_use]
pub fn detect_linux_desktop_env_from_env(
    xdg_current_desktop: Option<&str>,
    desktop_session: Option<&str>,
    wayland_display: Option<&str>,
    display: Option<&str>,
) -> (Option<String>, String) {
    let de = xdg_current_desktop
        .filter(|s| !s.trim().is_empty())
        .or_else(|| desktop_session.filter(|s| !s.trim().is_empty()))
        .map(|s| s.trim().to_owned());

    let display_server = if wayland_display.is_some_and(|s| !s.trim().is_empty()) {
        "wayland".to_owned()
    } else if display.is_some_and(|s| !s.trim().is_empty()) {
        "x11".to_owned()
    } else {
        "headless".to_owned()
    };

    (de, display_server)
}

/// Maps `std::env::consts::ARCH` into [`Architecture`].
#[must_use]
pub fn detect_linux_architecture(raw_arch: &str) -> Architecture {
    match raw_arch.trim().to_ascii_lowercase().as_str() {
        "aarch64" | "arm64" => Architecture::Arm64,
        "arm" | "armv7" | "armv7l" => Architecture::Armv7,
        "x86_64" | "amd64" => Architecture::X86_64,
        "x86" | "i686" | "i386" => Architecture::X86,
        other => Architecture::Other(other.to_owned()),
    }
}

/// Resolves XDG-compliant app-private storage directories per the XDG Base Directory Specification.
///
/// Relative paths in `XDG_*` variables are ignored in favor of `$HOME` defaults as required by spec.
pub fn resolve_xdg_paths_from_env(
    app_id: &str,
    home: Option<&str>,
    xdg_data_home: Option<&str>,
    xdg_cache_home: Option<&str>,
    xdg_state_home: Option<&str>,
    xdg_config_home: Option<&str>,
    xdg_runtime_dir: Option<&str>,
) -> DesktopResult<DesktopStoragePaths> {
    let safe_app = sanitize_app_id(app_id)?;
    let home_dir = home
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.starts_with('/') && !s.contains(".."))
        .map(PathBuf::from);

    let data_base = resolve_xdg_base(xdg_data_home, home_dir.as_deref(), ".local/share")?;
    let cache_base = resolve_xdg_base(xdg_cache_home, home_dir.as_deref(), ".cache")?;
    let state_base = resolve_xdg_base(xdg_state_home, home_dir.as_deref(), ".local/state")?;
    let config_base = resolve_xdg_base(xdg_config_home, home_dir.as_deref(), ".config")?;

    let data_dir = data_base.join(&safe_app).join("universal-updater");
    let downloads_dir = data_dir.join("downloads");
    let sessions_dir = downloads_dir.join(".sessions");
    let verified_dir = data_dir.join("verified");
    let state_dir = state_base.join(&safe_app).join("universal-updater");
    let cache_dir = cache_base.join(&safe_app).join("universal-updater");
    let config_dir = config_base.join(&safe_app).join("universal-updater");
    let temp_dir = xdg_abs_path(xdg_runtime_dir)
        .map(|rt| rt.join(&safe_app).join("universal-updater"))
        .unwrap_or_else(|| cache_dir.join("tmp"));

    Ok(DesktopStoragePaths {
        data_dir,
        downloads_dir,
        verified_dir,
        sessions_dir,
        state_dir,
        cache_dir,
        config_dir,
        temp_dir,
    })
}

fn xdg_abs_path(raw: Option<&str>) -> Option<PathBuf> {
    let s = raw?.trim();
    if s.is_empty() || !s.starts_with('/') || s.contains('\0') || s.contains("..") {
        return None;
    }
    Some(PathBuf::from(s))
}

fn resolve_xdg_base(
    env_override: Option<&str>,
    home: Option<&Path>,
    fallback_rel: &str,
) -> DesktopResult<PathBuf> {
    if let Some(path) = xdg_abs_path(env_override) {
        return Ok(path);
    }
    let home_dir = home.ok_or_else(|| {
        DesktopError::Validation(
            "unable to resolve XDG base directory: HOME and XDG_*_HOME are unset or relative"
                .to_owned(),
        )
    })?;
    Ok(home_dir.join(fallback_rel))
}

/// Builds a hardened `systemd` user `.service` unit for background update checks.
pub fn build_systemd_service_unit(config: &ScheduleConfig) -> DesktopResult<String> {
    config.validate()?;
    let exec_path = config.executable_path.to_string_lossy();
    let mut parts = vec![systemd_quote_exec(&exec_path)?];
    for arg in &config.arguments {
        parts.push(systemd_quote_exec(arg)?);
    }
    let exec_start = parts.join(" ");
    let desc = config.description.replace(['\r', '\n', '\0'], " ");

    Ok(format!(
        "[Unit]\n\
         Description={desc}\n\
         After=network-online.target\n\
         Wants=network-online.target\n\
         \n\
         [Service]\n\
         Type=oneshot\n\
         ExecStart={exec_start}\n\
         NoNewPrivileges=true\n\
         PrivateTmp=true\n\
         ProtectSystem=strict\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n"
    ))
}

/// Builds a `systemd` user `.timer` unit enforcing `MIN_CHECK_INTERVAL`.
pub fn build_systemd_timer_unit(config: &ScheduleConfig) -> DesktopResult<String> {
    config.validate()?;
    let unit_name = sanitize_unit_name(&config.task_name)?;
    let desc = config.description.replace(['\r', '\n', '\0'], " ");
    let seconds = config.interval.as_secs().max(900);

    Ok(format!(
        "[Unit]\n\
         Description={desc} (Timer)\n\
         \n\
         [Timer]\n\
         OnBootSec=5m\n\
         OnUnitActiveSec={seconds}s\n\
         RandomizedDelaySec=5m\n\
         Persistent=true\n\
         Unit={unit_name}.service\n\
         \n\
         [Install]\n\
         WantedBy=timers.target\n"
    ))
}

/// Builds a flag-injection-safe argument vector for `notify-send`.
///
/// Always places `--` before title and body so leading `-` characters are never
/// parsed as CLI flags.
pub fn build_notify_send_args(request: &NotificationRequest) -> DesktopResult<Vec<String>> {
    request.validate()?;
    let urgency = match request.urgency {
        NotificationUrgency::Low => "low",
        NotificationUrgency::Normal => "normal",
        NotificationUrgency::Critical => "critical",
    };
    let mut args = vec![
        "--app-name".to_owned(),
        request.app_name.clone(),
        "--urgency".to_owned(),
        urgency.to_owned(),
    ];
    if let Some(timeout) = request.timeout {
        let millis = timeout.as_millis().min(60_000);
        args.push("--expire-time".to_owned());
        args.push(millis.to_string());
    }
    args.push("--".to_owned());
    args.push(request.title.clone());
    args.push(request.body.clone());
    Ok(args)
}

/// Prepared reviewable package-manager handoff command (never executed silently).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageManagerCommand {
    /// Adapter identifier.
    pub manager: LinuxPackageManagerKind,
    /// Executable program name (no shell wrapper).
    pub program: String,
    /// Explicit argument list.
    pub arguments: Vec<String>,
    /// User-facing guidance for explicit installation.
    pub instructions: String,
}

/// Explicit Linux package-manager handoff adapter trait.
pub trait LinuxPackageManagerAdapter: Send + Sync {
    /// Returns the package format / manager kind handled by this adapter.
    fn kind(&self) -> LinuxPackageManagerKind;

    /// Validates the artifact extension and returns a safe, reviewable command
    /// without invoking the package manager automatically.
    fn prepare_handoff(&self, verified_path: &Path) -> DesktopResult<PackageManagerCommand>;
}

/// Adapter for portable Linux `.AppImage` artifacts (never auto-`chmod` or auto-run).
pub struct AppImageAdapter;

impl LinuxPackageManagerAdapter for AppImageAdapter {
    fn kind(&self) -> LinuxPackageManagerKind {
        LinuxPackageManagerKind::AppImage
    }

    fn prepare_handoff(&self, verified_path: &Path) -> DesktopResult<PackageManagerCommand> {
        require_extension(verified_path, &["appimage"], "AppImage")?;
        let path_str = verified_path.to_string_lossy().into_owned();
        Ok(PackageManagerCommand {
            manager: self.kind(),
            program: "xdg-open".to_owned(),
            arguments: vec![parent_dir_string(verified_path)?],
            instructions: format!(
                "Verified AppImage is staged at {path_str}. Review it in your file manager and grant execute permission explicitly before launching."
            ),
        })
    }
}

/// Adapter for Debian/Ubuntu `.deb` packages using `pkexec apt install -- <path>`.
pub struct DebAptAdapter;

impl LinuxPackageManagerAdapter for DebAptAdapter {
    fn kind(&self) -> LinuxPackageManagerKind {
        LinuxPackageManagerKind::DebApt
    }

    fn prepare_handoff(&self, verified_path: &Path) -> DesktopResult<PackageManagerCommand> {
        require_extension(verified_path, &["deb"], "Debian/APT")?;
        let path_str = verified_path.to_string_lossy().into_owned();
        Ok(PackageManagerCommand {
            manager: self.kind(),
            program: "pkexec".to_owned(),
            arguments: vec![
                "apt".to_owned(),
                "install".to_owned(),
                "--".to_owned(),
                path_str,
            ],
            instructions:
                "Run with user authorization via polkit (pkexec) to install the verified .deb package."
                    .to_owned(),
        })
    }
}

/// Adapter for Fedora/RHEL/openSUSE `.rpm` packages using `pkexec dnf install -- <path>`.
pub struct RpmDnfAdapter;

impl LinuxPackageManagerAdapter for RpmDnfAdapter {
    fn kind(&self) -> LinuxPackageManagerKind {
        LinuxPackageManagerKind::RpmDnf
    }

    fn prepare_handoff(&self, verified_path: &Path) -> DesktopResult<PackageManagerCommand> {
        require_extension(verified_path, &["rpm"], "RPM/DNF")?;
        let path_str = verified_path.to_string_lossy().into_owned();
        Ok(PackageManagerCommand {
            manager: self.kind(),
            program: "pkexec".to_owned(),
            arguments: vec![
                "dnf".to_owned(),
                "install".to_owned(),
                "--".to_owned(),
                path_str,
            ],
            instructions:
                "Run with user authorization via polkit (pkexec) to install the verified .rpm package."
                    .to_owned(),
        })
    }
}

/// Adapter for Flatpak bundles (`.flatpak`) using user-scoped `flatpak install --user`.
pub struct FlatpakAdapter;

impl LinuxPackageManagerAdapter for FlatpakAdapter {
    fn kind(&self) -> LinuxPackageManagerKind {
        LinuxPackageManagerKind::Flatpak
    }

    fn prepare_handoff(&self, verified_path: &Path) -> DesktopResult<PackageManagerCommand> {
        require_extension(verified_path, &["flatpak", "flatpakref"], "Flatpak")?;
        let path_str = verified_path.to_string_lossy().into_owned();
        Ok(PackageManagerCommand {
            manager: self.kind(),
            program: "flatpak".to_owned(),
            arguments: vec![
                "install".to_owned(),
                "--user".to_owned(),
                "--".to_owned(),
                path_str,
            ],
            instructions: "Install the verified Flatpak bundle in user scope after explicit confirmation.".to_owned(),
        })
    }
}

/// Adapter for Snap packages (`.snap`) using `snap install -- <path>`.
pub struct SnapAdapter;

impl LinuxPackageManagerAdapter for SnapAdapter {
    fn kind(&self) -> LinuxPackageManagerKind {
        LinuxPackageManagerKind::Snap
    }

    fn prepare_handoff(&self, verified_path: &Path) -> DesktopResult<PackageManagerCommand> {
        require_extension(verified_path, &["snap"], "Snap")?;
        let path_str = verified_path.to_string_lossy().into_owned();
        Ok(PackageManagerCommand {
            manager: self.kind(),
            program: "snap".to_owned(),
            arguments: vec!["install".to_owned(), "--".to_owned(), path_str],
            instructions: "Install the verified Snap package after explicit user confirmation."
                .to_owned(),
        })
    }
}

/// Resolves an explicit package-manager adapter by kind.
#[must_use]
pub fn package_manager_adapter(
    kind: LinuxPackageManagerKind,
) -> Option<Box<dyn LinuxPackageManagerAdapter>> {
    match kind {
        LinuxPackageManagerKind::AppImage => Some(Box::new(AppImageAdapter)),
        LinuxPackageManagerKind::DebApt => Some(Box::new(DebAptAdapter)),
        LinuxPackageManagerKind::RpmDnf => Some(Box::new(RpmDnfAdapter)),
        LinuxPackageManagerKind::Flatpak => Some(Box::new(FlatpakAdapter)),
        LinuxPackageManagerKind::Snap => Some(Box::new(SnapAdapter)),
        LinuxPackageManagerKind::ArchiveReveal => None,
    }
}

fn require_extension(path: &Path, allowed: &[&str], label: &str) -> DesktopResult<()> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if allowed.contains(&ext.as_str()) {
        Ok(())
    } else {
        Err(DesktopError::PackageManager(format!(
            "{label} adapter rejected unexpected artifact extension '.{ext}'"
        )))
    }
}

fn parent_dir_string(path: &Path) -> DesktopResult<String> {
    path.parent()
        .map(|p| p.to_string_lossy().into_owned())
        .ok_or_else(|| DesktopError::UnsafePath("artifact path has no parent directory".to_owned()))
}

fn detect_available_package_managers() -> Vec<String> {
    let mut found = Vec::new();
    for (bin, label) in [
        ("apt", "deb_apt"),
        ("dnf", "rpm_dnf"),
        ("flatpak", "flatpak"),
        ("snap", "snap"),
    ] {
        if find_executable_in_path(bin).is_some() {
            found.push(label.to_owned());
        }
    }
    found.push("appimage".to_owned());
    found
}

/// Native GNU/Linux desktop integration adapter.
pub struct LinuxDesktopAdapter {
    app_id: String,
    info: DesktopPlatformInfo,
    capabilities: DesktopCapabilities,
    paths: DesktopStoragePaths,
}

impl LinuxDesktopAdapter {
    /// Constructs a [`LinuxDesktopAdapter`] from live environment variables and `/etc/os-release`.
    pub fn from_env(app_id: &str) -> DesktopResult<Self> {
        let safe_app = sanitize_app_id(app_id)?;
        let paths = resolve_xdg_paths_from_env(
            &safe_app,
            std::env::var("HOME").ok().as_deref(),
            std::env::var("XDG_DATA_HOME").ok().as_deref(),
            std::env::var("XDG_CACHE_HOME").ok().as_deref(),
            std::env::var("XDG_STATE_HOME").ok().as_deref(),
            std::env::var("XDG_CONFIG_HOME").ok().as_deref(),
            std::env::var("XDG_RUNTIME_DIR").ok().as_deref(),
        )?;
        let distro = std::fs::read_to_string("/etc/os-release")
            .ok()
            .map(|c| parse_os_release(&c))
            .unwrap_or_default();
        let (de, display_server) = detect_linux_desktop_env_from_env(
            std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref(),
            std::env::var("DESKTOP_SESSION").ok().as_deref(),
            std::env::var("WAYLAND_DISPLAY").ok().as_deref(),
            std::env::var("DISPLAY").ok().as_deref(),
        );
        let has_systemctl = find_executable_in_path("systemctl").is_some();
        let has_notify_send = find_executable_in_path("notify-send").is_some();
        let is_headless = display_server == "headless";
        let arch = detect_linux_architecture(std::env::consts::ARCH);

        let info = DesktopPlatformInfo {
            os: DesktopOs::Linux,
            target: PlatformTarget::new(Platform::Linux, arch),
            os_version: distro.version_id,
            distro_id: distro.id,
            distro_like: distro.id_like,
            desktop_environment: de,
            display_server: Some(display_server),
        };
        let available_pm = detect_available_package_managers();
        let capabilities = DesktopCapabilities {
            os: DesktopOs::Linux,
            supports_background_scheduler: has_systemctl,
            scheduler_mechanism: has_systemctl.then(|| "systemd-user-timer".to_owned()),
            supports_notifications: has_notify_send && !is_headless,
            notification_mechanism: (has_notify_send && !is_headless)
                .then(|| "freedesktop-notify-send".to_owned()),
            supports_package_manager_handoff: true,
            available_package_managers: available_pm,
            supports_direct_self_install: false,
            requires_user_authorization: true,
            enforces_os_code_signing: false,
            delegates_to_phase6_swift_sdk: false,
            notes: "Linux uses XDG-compliant owner-only paths, optional systemd user timers, freedesktop notifications when a graphical session exists, and explicit package-manager command preparation. Downloaded artifacts are never auto-executed or installed without user authorization.".to_owned(),
        };

        Ok(Self {
            app_id: safe_app,
            info,
            capabilities,
            paths,
        })
    }

    /// Constructs a [`LinuxDesktopAdapter`] with explicit metadata and paths for deterministic tests.
    #[must_use]
    pub fn with_parts(
        app_id: String,
        info: DesktopPlatformInfo,
        capabilities: DesktopCapabilities,
        paths: DesktopStoragePaths,
    ) -> Self {
        Self {
            app_id,
            info,
            capabilities,
            paths,
        }
    }

    /// Returns the sanitized application identifier owned by this adapter.
    #[must_use]
    pub fn app_id(&self) -> &str {
        &self.app_id
    }

    fn systemd_user_dir(&self) -> PathBuf {
        self.paths
            .config_dir
            .parent()
            .and_then(Path::parent)
            .map(|cfg_root| cfg_root.join("systemd").join("user"))
            .unwrap_or_else(|| self.paths.config_dir.join("systemd-user"))
    }
}

#[async_trait]
impl DesktopPlatformAdapter for LinuxDesktopAdapter {
    fn platform_info(&self) -> &DesktopPlatformInfo {
        &self.info
    }

    fn capabilities(&self) -> &DesktopCapabilities {
        &self.capabilities
    }

    fn storage_paths(&self) -> &DesktopStoragePaths {
        &self.paths
    }

    fn ensure_secure_storage(&self) -> DesktopResult<()> {
        for dir in [
            &self.paths.data_dir,
            &self.paths.downloads_dir,
            &self.paths.verified_dir,
            &self.paths.sessions_dir,
            &self.paths.state_dir,
            &self.paths.cache_dir,
            &self.paths.config_dir,
            &self.paths.temp_dir,
        ] {
            ensure_private_directory(dir)?;
        }
        Ok(())
    }

    fn create_secure_temp_file(
        &self,
        prefix: &str,
        suffix: &str,
    ) -> DesktopResult<SecureTempFile> {
        create_private_temp_file(&self.paths.temp_dir, prefix, suffix)
    }

    async fn validate_artifact_for_handoff(
        &self,
        artifact: &VerifiedUpdateArtifact,
        allowed_root: &Path,
    ) -> DesktopResult<PathBuf> {
        verify_artifact_integrity_before_handoff(artifact, allowed_root).await
    }

    fn schedule_background_check(&self, config: &ScheduleConfig) -> DesktopResult<ScheduleOutcome> {
        let unit_name = sanitize_unit_name(&config.task_name)?;
        let service_text = build_systemd_service_unit(config)?;
        let timer_text = build_systemd_timer_unit(config)?;
        let service_file = format!("{unit_name}.service");
        let timer_file = format!("{unit_name}.timer");

        if config.dry_run {
            return Ok(ScheduleOutcome::DryRunPreview {
                identifier: timer_file.clone(),
                artifacts: vec![(service_file, service_text), (timer_file, timer_text)],
            });
        }

        if !self.capabilities.supports_background_scheduler {
            return Ok(ScheduleOutcome::Unsupported {
                reason: "systemd (systemctl) is not available in this Linux environment"
                    .to_owned(),
            });
        }

        #[cfg(target_os = "linux")]
        {
            use std::process::Command;

            let unit_dir = self.systemd_user_dir();
            ensure_private_directory(&unit_dir)?;
            write_unit_file_atomic(&unit_dir.join(&service_file), &service_text, "service")?;
            write_unit_file_atomic(&unit_dir.join(&timer_file), &timer_text, "timer")?;

            let reload = Command::new("systemctl")
                .args(["--user", "daemon-reload"])
                .output()
                .map_err(|e| DesktopError::Scheduler(format!("failed to run systemctl: {e}")))?;
            if !reload.status.success() {
                let stderr = String::from_utf8_lossy(&reload.stderr);
                return Err(DesktopError::Scheduler(format!(
                    "systemctl --user daemon-reload failed: {}",
                    stderr.trim()
                )));
            }

            let enable = Command::new("systemctl")
                .args(["--user", "enable", "--now", &timer_file])
                .output()
                .map_err(|e| DesktopError::Scheduler(format!("failed to enable timer: {e}")))?;
            if !enable.status.success() {
                let stderr = String::from_utf8_lossy(&enable.stderr);
                return Err(DesktopError::Scheduler(format!(
                    "systemctl --user enable --now failed: {}",
                    stderr.trim()
                )));
            }

            Ok(ScheduleOutcome::Registered {
                identifier: timer_file,
                mechanism: "systemd-user-timer".to_owned(),
            })
        }

        #[cfg(not(target_os = "linux"))]
        {
            Ok(ScheduleOutcome::Unsupported {
                reason: "systemd user timer registration requires Linux runtime".to_owned(),
            })
        }
    }

    fn remove_background_check(&self, task_name: &str) -> DesktopResult<ScheduleOutcome> {
        let unit_name = sanitize_unit_name(task_name)?;
        let service_file = format!("{unit_name}.service");
        let timer_file = format!("{unit_name}.timer");

        #[cfg(target_os = "linux")]
        {
            use std::process::Command;

            if find_executable_in_path("systemctl").is_none() {
                return Ok(ScheduleOutcome::Unsupported {
                    reason: "systemctl is not available in this Linux environment".to_owned(),
                });
            }
            let _ = Command::new("systemctl")
                .args(["--user", "disable", "--now", &timer_file])
                .output();
            let unit_dir = self.systemd_user_dir();
            let _ = std::fs::remove_file(unit_dir.join(&timer_file));
            let _ = std::fs::remove_file(unit_dir.join(&service_file));
            let _ = Command::new("systemctl")
                .args(["--user", "daemon-reload"])
                .output();

            Ok(ScheduleOutcome::Removed {
                identifier: timer_file,
            })
        }

        #[cfg(not(target_os = "linux"))]
        {
            let _ = service_file;
            Ok(ScheduleOutcome::Unsupported {
                reason: format!("cannot remove systemd timer '{timer_file}' on non-Linux host"),
            })
        }
    }

    fn send_notification(&self, request: &NotificationRequest) -> DesktopResult<NotificationOutcome> {
        let args = build_notify_send_args(request)?;
        if !self.capabilities.supports_notifications {
            return Ok(NotificationOutcome::Unavailable {
                reason: "no freedesktop notification daemon/display session available".to_owned(),
            });
        }

        #[cfg(target_os = "linux")]
        {
            use std::process::Command;

            let output = Command::new("notify-send")
                .args(&args)
                .output()
                .map_err(|e| {
                    DesktopError::Notification(format!("failed to invoke notify-send: {e}"))
                })?;
            if output.status.success() {
                Ok(NotificationOutcome::Sent {
                    mechanism: "freedesktop-notify-send".to_owned(),
                })
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr);
                Ok(NotificationOutcome::Unavailable {
                    reason: format!("notify-send failed: {}", stderr.trim()),
                })
            }
        }

        #[cfg(not(target_os = "linux"))]
        {
            Ok(NotificationOutcome::Preview {
                mechanism: "freedesktop-notify-send".to_owned(),
                payload: args.join(" "),
            })
        }
    }

    async fn handoff_verified_artifact(
        &self,
        request: &HandoffRequest,
    ) -> DesktopResult<HandoffOutcome> {
        let session_id = request.artifact.session_id.to_string();
        if !request.authorization.confirmed_by_user() {
            return Err(DesktopError::UserAuthorizationRequired(
                "Linux installation handoff requires explicit user approval".to_owned(),
            ));
        }

        let canon_path = self
            .validate_artifact_for_handoff(&request.artifact, &self.paths.data_dir)
            .await?;

        if request.dry_run {
            return Ok(HandoffOutcome::DryRunVerified {
                session_id,
                path: canon_path,
                mode: format!("{:?}", request.mode),
            });
        }

        match &request.mode {
            HandoffMode::PackageManager { kind } => {
                if let Some(adapter) = package_manager_adapter(*kind) {
                    let cmd = adapter.prepare_handoff(&canon_path)?;
                    Ok(HandoffOutcome::PackageManagerCommandPrepared {
                        session_id,
                        manager: cmd.manager.as_str().to_owned(),
                        program: cmd.program,
                        arguments: cmd.arguments,
                        instructions: cmd.instructions,
                    })
                } else {
                    reveal_in_linux_file_manager(session_id, canon_path)
                }
            }
            HandoffMode::RevealInFileManager | HandoffMode::OpenWithOsDefault => {
                reveal_in_linux_file_manager(session_id, canon_path)
            }
            HandoffMode::Phase6SwiftHandoff => Err(DesktopError::UnsupportedPlatformFeature(
                "macOS Phase 6 Swift handoff is unsupported on Linux".to_owned(),
            )),
        }
    }
}

fn reveal_in_linux_file_manager(
    session_id: String,
    canon_path: PathBuf,
) -> DesktopResult<HandoffOutcome> {
    let parent = canon_path
        .parent()
        .ok_or_else(|| DesktopError::UnsafePath("artifact has no parent directory".to_owned()))?;

    #[cfg(target_os = "linux")]
    {
        use std::process::Command;

        if find_executable_in_path("xdg-open").is_none() {
            return Err(DesktopError::UnsupportedPlatformFeature(
                "xdg-open is not available to reveal verified artifact".to_owned(),
            ));
        }
        Command::new("xdg-open")
            .arg(parent)
            .spawn()
            .map_err(|e| DesktopError::HandoffRejected(format!("failed to run xdg-open: {e}")))?;
        Ok(HandoffOutcome::RevealedInFileManager {
            session_id,
            path: canon_path,
            mechanism: "xdg-open".to_owned(),
        })
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = parent;
        Err(DesktopError::UnsupportedPlatformFeature(
            "xdg-open file-manager reveal requires Linux runtime".to_owned(),
        ))
    }
}

#[cfg(target_os = "linux")]
fn write_unit_file_atomic(path: &Path, contents: &str, label: &str) -> DesktopResult<()> {
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(DesktopError::UnsafePath(format!(
            "refusing to overwrite symlinked systemd {label} unit '{}'",
            path.display()
        )));
    }

    let parent = path.parent().ok_or_else(|| {
        DesktopError::UnsafePath(format!("systemd {label} unit path has no parent directory"))
    })?;
    let filename = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| DesktopError::UnsafePath("invalid systemd unit filename".to_owned()))?;
    let nonce = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0);
    let temp_path = parent.join(format!(".{filename}.{}.{nonce}.tmp", std::process::id()));

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp_path)
        .map_err(|e| {
            DesktopError::Scheduler(format!(
                "failed to create temp systemd {label} unit: {e}"
            ))
        })?;

    let write_res = file
        .write_all(contents.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = write_res {
        let _ = fs::remove_file(&temp_path);
        return Err(DesktopError::Scheduler(format!(
            "failed to write systemd {label} unit: {e}"
        )));
    }

    if let Err(e) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(DesktopError::Scheduler(format!(
            "failed to commit systemd {label} unit: {e}"
        )));
    }

    if let Ok(dir) = fs::File::open(parent) {
        let _ = dir.sync_all();
    }
    Ok(())
}
