//! Native Microsoft Windows desktop integration adapter.
//!
//! Responsibilities isolated here:
//! - Windows architecture detection (including WOW64 emulation awareness).
//! - `%LOCALAPPDATA%` / `%APPDATA%` secure directory resolution.
//! - Windows Task Scheduler XML v1.2 generation (`LeastPrivilege`) and `schtasks.exe` handoff.
//! - Windows Toast notification XML generation and env-var-passed WinRT dispatch.
//! - Safe `explorer.exe /select,<path>` verified artifact handoff.
//!
//! Security invariants:
//! - Never silently executes `.exe`, `.msi`, or `.msix` payloads.
//! - Never disables SmartScreen, Defender, or UAC.
//! - Never interpolates untrusted text into shell or PowerShell source strings.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use universal_updater_core::{Architecture, Platform, PlatformTarget, VerifiedUpdateArtifact};

use crate::adapter::{
    DesktopCapabilities, DesktopOs, DesktopPlatformAdapter, DesktopPlatformInfo,
    DesktopStoragePaths, HandoffMode, HandoffOutcome, HandoffRequest, NotificationOutcome,
    NotificationRequest, ScheduleConfig, ScheduleOutcome,
};
use crate::error::{DesktopError, DesktopResult};
use crate::security::{
    SecureTempFile, create_private_temp_file, ensure_private_directory, sanitize_app_id,
    sanitize_unit_name, verify_artifact_integrity_before_handoff, xml_escape,
};

/// Static PowerShell script for displaying a Windows Toast notification.
///
/// Untrusted values (`UU_APP_ID`, `UU_TOAST_XML`) are read exclusively from
/// process environment variables — never interpolated into script source.
pub const WINDOWS_TOAST_POWERSHELL_SCRIPT: &str = r#"$ErrorActionPreference = 'Stop'
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument
$xml.LoadXml($env:UU_TOAST_XML)
$toast = New-Object Windows.UI.Notifications.ToastNotification $xml
$notifier = [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($env:UU_APP_ID)
$notifier.Show($toast)"#;

/// Detects the effective Windows OS CPU architecture using WOW64-aware environment
/// variables and `std::env::consts::ARCH`.
#[must_use]
pub fn detect_windows_architecture_from_env(
    compile_arch: &str,
    processor_arch: Option<&str>,
    processor_arch_wow64: Option<&str>,
) -> Architecture {
    let raw = processor_arch_wow64
        .filter(|s| !s.trim().is_empty())
        .or_else(|| processor_arch.filter(|s| !s.trim().is_empty()))
        .unwrap_or(compile_arch);

    match raw.trim().to_ascii_lowercase().as_str() {
        "arm64" | "aarch64" => Architecture::Arm64,
        "amd64" | "x86_64" | "x64" | "em64t" => Architecture::X86_64,
        "x86" | "i386" | "i686" | "ia32" => Architecture::X86,
        other => Architecture::Other(other.to_owned()),
    }
}

/// Resolves Windows app-private updater directories from environment variables.
///
/// Uses `%LOCALAPPDATA%\<app_id>\UniversalUpdater` for downloads, verified artifacts,
/// durable sessions, state, cache, and app-private temp files, and
/// `%APPDATA%\<app_id>\UniversalUpdater\config` for roaming configuration.
pub fn resolve_windows_paths_from_env(
    app_id: &str,
    local_app_data: Option<&str>,
    app_data: Option<&str>,
) -> DesktopResult<DesktopStoragePaths> {
    let safe_app = sanitize_app_id(app_id)?;
    let local_root = require_windows_root(local_app_data, "LOCALAPPDATA")?;
    let roaming_root = match app_data.filter(|s| !s.trim().is_empty()) {
        Some(raw) => require_windows_root(Some(raw), "APPDATA")?,
        None => local_root.clone(),
    };

    let data_dir = local_root.join(&safe_app).join("UniversalUpdater");
    let config_dir = roaming_root
        .join(&safe_app)
        .join("UniversalUpdater")
        .join("config");
    let downloads_dir = data_dir.join("downloads");
    let sessions_dir = downloads_dir.join(".sessions");

    Ok(DesktopStoragePaths {
        verified_dir: data_dir.join("verified"),
        state_dir: data_dir.join("state"),
        cache_dir: data_dir.join("cache"),
        temp_dir: data_dir.join("temp"),
        downloads_dir,
        sessions_dir,
        config_dir,
        data_dir,
    })
}

fn require_windows_root(raw: Option<&str>, env_name: &str) -> DesktopResult<PathBuf> {
    let val = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| DesktopError::Validation(format!("{env_name} is not set")))?;

    if val.contains('\0') || val.contains('\r') || val.contains('\n') {
        return Err(DesktopError::UnsafePath(format!(
            "{env_name} contains forbidden control characters"
        )));
    }
    if val.contains("..") {
        return Err(DesktopError::UnsafePath(format!(
            "{env_name} must not contain '..'"
        )));
    }
    if val.starts_with(r"\\") {
        return Err(DesktopError::UnsafePath(format!(
            "{env_name} must not point to an untrusted UNC network path"
        )));
    }

    let bytes = val.as_bytes();
    let is_windows_drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/');
    let is_posix_abs = val.starts_with('/');

    if !is_windows_drive && !is_posix_abs {
        return Err(DesktopError::UnsafePath(format!(
            "{env_name} must be an absolute local directory path"
        )));
    }

    Ok(PathBuf::from(val))
}

/// Formats a Windows Task Scheduler `PT{n}M` repetition interval from `Duration`.
fn format_task_scheduler_interval(interval: std::time::Duration) -> String {
    let mins = (interval.as_secs() / 60).max(15);
    if mins % 1440 == 0 {
        format!("P{}D", mins / 1440)
    } else if mins % 60 == 0 {
        format!("PT{}H", mins / 60)
    } else {
        format!("PT{mins}M")
    }
}

/// Builds a strictly escaped, `LeastPrivilege` Windows Task Scheduler 1.2 XML definition.
pub fn build_task_scheduler_xml(config: &ScheduleConfig) -> DesktopResult<String> {
    config.validate()?;
    let _ = sanitize_unit_name(&config.task_name)?;

    let exec_str = config.executable_path.to_string_lossy();
    let lower_name = config
        .executable_path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_else(|| exec_str.to_ascii_lowercase());
    if matches!(
        lower_name.as_str(),
        "cmd"
            | "cmd.exe"
            | "powershell"
            | "powershell.exe"
            | "pwsh"
            | "pwsh.exe"
            | "wscript"
            | "wscript.exe"
            | "cscript"
            | "cscript.exe"
            | "mshta"
            | "mshta.exe"
            | "rundll32"
            | "rundll32.exe"
            | "regsvr32"
            | "regsvr32.exe"
            | "msiexec"
            | "msiexec.exe"
    ) {
        return Err(DesktopError::SecurityPolicy(
            "refusing to schedule shell or script interpreter directly".to_owned(),
        ));
    }

    let escaped_desc = xml_escape(&config.description);
    let escaped_exec = xml_escape(&exec_str);
    let escaped_args = config
        .arguments
        .iter()
        .map(|a| quote_windows_arg(a))
        .collect::<Vec<_>>()
        .join(" ");
    let escaped_args_xml = xml_escape(&escaped_args);
    let interval_iso = format_task_scheduler_interval(config.interval);
    let disallow_batteries = if config.skip_on_battery {
        "true"
    } else {
        "false"
    };

    let args_tag = if escaped_args_xml.is_empty() {
        String::new()
    } else {
        format!("\n      <Arguments>{escaped_args_xml}</Arguments>")
    };

    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>{escaped_desc}</Description>
  </RegistrationInfo>
  <Triggers>
    <TimeTrigger>
      <Repetition>
        <Interval>{interval_iso}</Interval>
        <StopAtDurationEnd>false</StopAtDurationEnd>
      </Repetition>
      <StartBoundary>2026-01-01T00:00:00</StartBoundary>
      <Enabled>true</Enabled>
    </TimeTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>{disallow_batteries}</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>true</RunOnlyIfNetworkAvailable>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{escaped_exec}</Command>{args_tag}
    </Exec>
  </Actions>
</Task>"#
    ))
}

fn quote_windows_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_owned();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            for _ in 0..(backslashes * 2 + 1) {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            out.push(ch);
            backslashes = 0;
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Builds strict argument array for `schtasks.exe /Create`.
pub fn build_schtasks_create_args(task_name: &str, xml_path: &Path) -> DesktopResult<Vec<String>> {
    let safe_name = sanitize_unit_name(task_name)?;
    Ok(vec![
        "/Create".to_owned(),
        "/TN".to_owned(),
        format!("UniversalUpdater\\{safe_name}"),
        "/XML".to_owned(),
        xml_path.to_string_lossy().into_owned(),
        "/F".to_owned(),
    ])
}

/// Builds strict argument array for `schtasks.exe /Delete`.
pub fn build_schtasks_delete_args(task_name: &str) -> DesktopResult<Vec<String>> {
    let safe_name = sanitize_unit_name(task_name)?;
    Ok(vec![
        "/Delete".to_owned(),
        "/TN".to_owned(),
        format!("UniversalUpdater\\{safe_name}"),
        "/F".to_owned(),
    ])
}

/// Builds a strictly escaped Windows Toast notification XML payload.
pub fn build_windows_toast_xml(request: &NotificationRequest) -> DesktopResult<String> {
    request.validate()?;
    let title = xml_escape(&request.title);
    let body = xml_escape(&request.body);
    let scenario = match request.urgency {
        crate::adapter::NotificationUrgency::Critical => r#" scenario="reminder""#,
        _ => "",
    };
    Ok(format!(
        r#"<toast{scenario}><visual><binding template="ToastGeneric"><text>{title}</text><text>{body}</text></binding></visual></toast>"#
    ))
}

/// Builds safe arguments for revealing a verified artifact in Windows File Explorer.
///
/// Uses `/select,<path>` to highlight the file for manual user confirmation rather
/// than executing installers automatically.
pub fn build_explorer_select_args(artifact_path: &Path) -> DesktopResult<Vec<String>> {
    let raw = artifact_path.to_string_lossy();
    if raw.is_empty() || raw.contains('\0') || raw.contains('\r') || raw.contains('\n') {
        return Err(DesktopError::UnsafePath(
            "artifact path is empty or contains control characters".to_owned(),
        ));
    }
    Ok(vec![format!("/select,{raw}")])
}

/// Native Windows desktop integration adapter.
pub struct WindowsDesktopAdapter {
    app_id: String,
    info: DesktopPlatformInfo,
    capabilities: DesktopCapabilities,
    paths: DesktopStoragePaths,
}

impl WindowsDesktopAdapter {
    /// Constructs a [`WindowsDesktopAdapter`] from the live Windows environment.
    pub fn from_env(app_id: &str) -> DesktopResult<Self> {
        let safe_app = sanitize_app_id(app_id)?;
        let proc_arch = std::env::var("PROCESSOR_ARCHITECTURE").ok();
        let proc_wow64 = std::env::var("PROCESSOR_ARCHITEW6432").ok();
        let arch = detect_windows_architecture_from_env(
            std::env::consts::ARCH,
            proc_arch.as_deref(),
            proc_wow64.as_deref(),
        );
        let local_app_data = std::env::var("LOCALAPPDATA").ok();
        let app_data = std::env::var("APPDATA").ok();
        let paths =
            resolve_windows_paths_from_env(&safe_app, local_app_data.as_deref(), app_data.as_deref())?;

        Ok(Self::with_parts(safe_app, arch, paths))
    }

    /// Constructs a [`WindowsDesktopAdapter`] with explicit architecture and paths
    /// (useful for deterministic cross-platform tests).
    #[must_use]
    pub fn with_parts(
        app_id: String,
        arch: Architecture,
        paths: DesktopStoragePaths,
    ) -> Self {
        let info = DesktopPlatformInfo {
            os: DesktopOs::Windows,
            target: PlatformTarget::new(Platform::Windows, arch),
            os_version: None,
            distro_id: None,
            distro_like: Vec::new(),
            desktop_environment: Some("Windows Shell".to_owned()),
            display_server: Some("win32".to_owned()),
        };
        let capabilities = DesktopCapabilities {
            os: DesktopOs::Windows,
            supports_background_scheduler: true,
            scheduler_mechanism: Some("windows-task-scheduler".to_owned()),
            supports_notifications: true,
            notification_mechanism: Some("windows-toast".to_owned()),
            supports_package_manager_handoff: false,
            available_package_managers: Vec::new(),
            supports_direct_self_install: false,
            requires_user_authorization: true,
            enforces_os_code_signing: true,
            delegates_to_phase6_swift_sdk: false,
            notes: "Windows Task Scheduler runs LeastPrivilege update checks only. Verified installers (.msi/.exe/.msix) are revealed in Explorer for explicit user action; silent execution and UAC/SmartScreen bypass are never performed.".to_owned(),
        };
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
}

#[async_trait]
impl DesktopPlatformAdapter for WindowsDesktopAdapter {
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
        let xml = build_task_scheduler_xml(config)?;
        let safe_name = sanitize_unit_name(&config.task_name)?;
        let task_id = format!("UniversalUpdater\\{safe_name}");
        if config.dry_run {
            return Ok(ScheduleOutcome::DryRunPreview {
                identifier: task_id,
                artifacts: vec![(format!("{safe_name}.xml"), xml)],
            });
        }

        #[cfg(target_os = "windows")]
        {
            use std::io::Write;
            use std::process::Command;

            let mut tmp = self.create_secure_temp_file("task", ".xml")?;
            // Task Scheduler expects UTF-16LE with BOM for XML import.
            let mut bytes = Vec::with_capacity(2 + xml.len() * 2);
            bytes.extend_from_slice(&[0xFF, 0xFE]);
            for unit in xml.encode_utf16() {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            tmp.file_mut()?
                .write_all(&bytes)
                .map_err(|e| DesktopError::Io(format!("failed to write task XML: {e}")))?;

            let args = build_schtasks_create_args(&safe_name, tmp.path())?;
            let output = Command::new("schtasks.exe")
                .args(&args)
                .output()
                .map_err(|e| DesktopError::Scheduler(format!("failed to run schtasks.exe: {e}")))?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(DesktopError::Scheduler(format!(
                    "schtasks.exe /Create failed: {}",
                    stderr.trim()
                )));
            }
            Ok(ScheduleOutcome::Registered {
                identifier: task_id,
                mechanism: "windows-task-scheduler".to_owned(),
            })
        }

        #[cfg(not(target_os = "windows"))]
        {
            Ok(ScheduleOutcome::Unsupported {
                reason: "Windows Task Scheduler registration requires Windows runtime".to_owned(),
            })
        }
    }

    fn remove_background_check(&self, task_name: &str) -> DesktopResult<ScheduleOutcome> {
        let safe_name = sanitize_unit_name(task_name)?;
        let task_id = format!("UniversalUpdater\\{safe_name}");

        #[cfg(target_os = "windows")]
        {
            use std::process::Command;

            let args = build_schtasks_delete_args(&safe_name)?;
            let output = Command::new("schtasks.exe")
                .args(&args)
                .output()
                .map_err(|e| DesktopError::Scheduler(format!("failed to run schtasks.exe: {e}")))?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(DesktopError::Scheduler(format!(
                    "schtasks.exe /Delete failed: {}",
                    stderr.trim()
                )));
            }
            Ok(ScheduleOutcome::Removed {
                identifier: task_id,
            })
        }

        #[cfg(not(target_os = "windows"))]
        {
            Ok(ScheduleOutcome::Unsupported {
                reason: format!("cannot remove Windows task '{task_id}' on non-Windows host"),
            })
        }
    }

    fn send_notification(&self, request: &NotificationRequest) -> DesktopResult<NotificationOutcome> {
        let toast_xml = build_windows_toast_xml(request)?;

        #[cfg(target_os = "windows")]
        {
            use std::process::Command;

            let output = Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    WINDOWS_TOAST_POWERSHELL_SCRIPT,
                ])
                .env("UU_APP_ID", &self.app_id)
                .env("UU_TOAST_XML", &toast_xml)
                .output()
                .map_err(|e| {
                    DesktopError::Notification(format!("failed to invoke toast notifier: {e}"))
                })?;
            if output.status.success() {
                Ok(NotificationOutcome::Sent {
                    mechanism: "windows-toast".to_owned(),
                })
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr);
                Ok(NotificationOutcome::Unavailable {
                    reason: format!("Windows Toast API unavailable: {}", stderr.trim()),
                })
            }
        }

        #[cfg(not(target_os = "windows"))]
        {
            Ok(NotificationOutcome::Preview {
                mechanism: "windows-toast".to_owned(),
                payload: toast_xml,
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
                "Windows installation handoff requires explicit user approval".to_owned(),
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
            HandoffMode::RevealInFileManager | HandoffMode::OpenWithOsDefault => {
                let explorer_args = build_explorer_select_args(&canon_path)?;
                #[cfg(target_os = "windows")]
                {
                    use std::process::Command;

                    Command::new("explorer.exe")
                        .args(&explorer_args)
                        .spawn()
                        .map_err(|e| {
                            DesktopError::HandoffRejected(format!(
                                "failed to launch explorer.exe: {e}"
                            ))
                        })?;
                    Ok(HandoffOutcome::RevealedInFileManager {
                        session_id,
                        path: canon_path,
                        mechanism: "explorer.exe /select".to_owned(),
                    })
                }
                #[cfg(not(target_os = "windows"))]
                {
                    let _ = explorer_args;
                    Err(DesktopError::UnsupportedPlatformFeature(
                        "Windows Explorer handoff requires Windows runtime".to_owned(),
                    ))
                }
            }
            HandoffMode::PackageManager { .. } => Err(DesktopError::UnsupportedPlatformFeature(
                "Linux package-manager adapters are unsupported on Windows".to_owned(),
            )),
            HandoffMode::Phase6SwiftHandoff => Err(DesktopError::UnsupportedPlatformFeature(
                "macOS Phase 6 Swift handoff is unsupported on Windows".to_owned(),
            )),
        }
    }
}
