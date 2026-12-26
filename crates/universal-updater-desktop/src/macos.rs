//! macOS compatibility adapter reusing the Phase 6 Swift/UniFFI architecture.
//!
//! This module does **not** create a competing macOS update engine, duplicate
//! Keychain storage, or bypass Gatekeeper/code-signing checks. Native macOS
//! applications must use:
//! - `crates/universal-updater-apple` (UniFFI XCFramework bridge), and
//! - `apple/Sources/UniversalUpdater/` (`UniversalUpdater` actor, `AppleStorage`,
//!   `KeychainAntiReplayStore`, and `ApplePlatformAdapter`).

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
    verify_artifact_integrity_before_handoff,
};

/// Resolves standard macOS app-private paths aligned with Phase 6 `AppleStorage.swift`.
pub fn resolve_macos_paths_from_home(
    app_id: &str,
    home: &str,
) -> DesktopResult<DesktopStoragePaths> {
    let safe_app = sanitize_app_id(app_id)?;
    let trimmed = home.trim();
    if trimmed.is_empty() || !trimmed.starts_with('/') || trimmed.contains("..") {
        return Err(DesktopError::UnsafePath(
            "macOS HOME directory must be an absolute path without '..'".to_owned(),
        ));
    }
    let home_dir = PathBuf::from(trimmed);
    let data_dir = home_dir
        .join("Library")
        .join("Application Support")
        .join(&safe_app)
        .join("UniversalUpdater");
    let cache_dir = home_dir
        .join("Library")
        .join("Caches")
        .join(&safe_app)
        .join("UniversalUpdater");
    let downloads_dir = data_dir.join("downloads");
    let sessions_dir = downloads_dir.join(".sessions");

    Ok(DesktopStoragePaths {
        verified_dir: data_dir.join("verified"),
        state_dir: data_dir.join("state"),
        config_dir: data_dir.join("config"),
        temp_dir: cache_dir.join("tmp"),
        downloads_dir,
        sessions_dir,
        cache_dir,
        data_dir,
    })
}

/// Compatibility adapter exposing Phase 6 macOS conventions through the unified
/// [`DesktopPlatformAdapter`] trait without duplicating update or Keychain logic.
pub struct MacosCompatibilityAdapter {
    app_id: String,
    info: DesktopPlatformInfo,
    capabilities: DesktopCapabilities,
    paths: DesktopStoragePaths,
}

impl MacosCompatibilityAdapter {
    /// Constructs a macOS compatibility adapter from `$HOME`.
    pub fn from_env(app_id: &str) -> DesktopResult<Self> {
        let home = std::env::var("HOME").map_err(|_| {
            DesktopError::Validation("HOME environment variable is not set".to_owned())
        })?;
        let safe_app = sanitize_app_id(app_id)?;
        let paths = resolve_macos_paths_from_home(&safe_app, &home)?;
        let arch = match std::env::consts::ARCH {
            "aarch64" | "arm64" => Architecture::Arm64,
            "x86_64" => Architecture::X86_64,
            _ => Architecture::Universal,
        };
        Ok(Self::with_parts(safe_app, arch, paths))
    }

    /// Constructs a macOS compatibility adapter with explicit architecture and paths.
    #[must_use]
    pub fn with_parts(app_id: String, arch: Architecture, paths: DesktopStoragePaths) -> Self {
        let info = DesktopPlatformInfo {
            os: DesktopOs::Macos,
            target: PlatformTarget::new(Platform::Macos, arch),
            os_version: None,
            distro_id: None,
            distro_like: Vec::new(),
            desktop_environment: Some("Aqua".to_owned()),
            display_server: Some("quartz".to_owned()),
        };
        let capabilities = DesktopCapabilities {
            os: DesktopOs::Macos,
            supports_background_scheduler: false,
            scheduler_mechanism: Some("launchd-user-agent (host-app configured)".to_owned()),
            supports_notifications: false,
            notification_mechanism: Some("UNUserNotificationCenter (via Phase 6 host app)".to_owned()),
            supports_package_manager_handoff: false,
            available_package_managers: Vec::new(),
            supports_direct_self_install: false,
            requires_user_authorization: true,
            enforces_os_code_signing: true,
            delegates_to_phase6_swift_sdk: true,
            notes: "macOS reuses Phase 6 (crates/universal-updater-apple + apple/ Swift Package) for Keychain anti-replay storage, SecStaticCodeCheckValidity code-signature checks, Gatekeeper compliance, and Finder reveal handoffs.".to_owned(),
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
impl DesktopPlatformAdapter for MacosCompatibilityAdapter {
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

    fn create_secure_temp_file(&self, prefix: &str, suffix: &str) -> DesktopResult<SecureTempFile> {
        create_private_temp_file(&self.paths.temp_dir, prefix, suffix)
    }

    async fn validate_artifact_for_handoff(
        &self,
        artifact: &VerifiedUpdateArtifact,
        allowed_root: &Path,
    ) -> DesktopResult<PathBuf> {
        verify_artifact_integrity_before_handoff(artifact, allowed_root).await
    }

    fn schedule_background_check(
        &self,
        _config: &ScheduleConfig,
    ) -> DesktopResult<ScheduleOutcome> {
        Ok(ScheduleOutcome::Unsupported {
            reason: "macOS background scheduling (launchd/BGAppRefresh) is owned by the Phase 6 host app, not universal-updater-desktop".to_owned(),
        })
    }

    fn remove_background_check(&self, _task_name: &str) -> DesktopResult<ScheduleOutcome> {
        Ok(ScheduleOutcome::Unsupported {
            reason: "macOS background scheduling removal is owned by the Phase 6 host app"
                .to_owned(),
        })
    }

    fn send_notification(
        &self,
        _request: &NotificationRequest,
    ) -> DesktopResult<NotificationOutcome> {
        Ok(NotificationOutcome::Unavailable {
            reason: "macOS notifications require UNUserNotificationCenter in the signed Phase 6 Swift host app".to_owned(),
        })
    }

    async fn handoff_verified_artifact(
        &self,
        request: &HandoffRequest,
    ) -> DesktopResult<HandoffOutcome> {
        let session_id = request.artifact.session_id.to_string();
        if !request.authorization.confirmed_by_user() {
            return Err(DesktopError::UserAuthorizationRequired(
                "macOS installation handoff requires explicit user approval".to_owned(),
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

        match request.mode {
            HandoffMode::Phase6SwiftHandoff
            | HandoffMode::RevealInFileManager
            | HandoffMode::OpenWithOsDefault => Ok(HandoffOutcome::DelegatedToPhase6SwiftSdk {
                session_id,
                path: canon_path,
                notes: "Complete handoff through Phase 6 ApplePlatformAdapter.handoff(...) so SecStaticCodeCheckValidity, Gatekeeper compliance, and MainActor NSWorkspace Finder reveal run through the single macOS integration path.".to_owned(),
            }),
            HandoffMode::PackageManager { .. } => Err(DesktopError::UnsupportedPlatformFeature(
                "Linux package-manager adapters are unsupported on macOS".to_owned(),
            )),
        }
    }
}
