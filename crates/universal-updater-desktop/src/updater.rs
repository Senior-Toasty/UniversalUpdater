//! High-level public [`DesktopUpdater`] API coordinating `universal-updater-core`
//! with a [`DesktopPlatformAdapter`].

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use universal_updater_core::{
    AntiReplayState, CleanupReport, DownloadConfig, EventSubscription, GitHubReleasesConfig,
    GitHubReleasesProvider, OrchestratedCheckOutcome, RecoveryOutcome, ReleaseChannel, SessionId,
    TrustedKeyStore, UpdateOrchestrator, UpdatePolicy, UpdateState, UrlPolicy,
    VerifiedUpdateArtifact, Version,
};

use crate::adapter::{
    DesktopCapabilities, DesktopPlatformAdapter, DesktopPlatformInfo, DesktopStoragePaths,
    HandoffOutcome, HandoffRequest, NotificationOutcome, NotificationRequest, ScheduleConfig,
    ScheduleOutcome,
};
use crate::error::{DesktopError, DesktopResult};
use crate::security::{SecureTempFile, sanitize_app_id};

/// Trusted Ed25519 public key pinned by the desktop application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopTrustedKey {
    /// Key identifier matching `ManifestPayload::key_id`.
    pub key_id: String,
    /// Hex-encoded 32-byte Ed25519 public key (64 lowercase hex characters).
    pub public_key_hex: String,
}

/// Optional GitHub Releases provider configuration for desktop hosts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopGitHubProviderConfig {
    /// Provider identifier (defaults to `"github"`).
    #[serde(default = "default_github_id")]
    pub id: String,
    /// Repository owner or organization.
    pub owner: String,
    /// Repository name.
    pub repo: String,
    /// Optional API base URL override.
    pub api_base_url: Option<String>,
    /// Optional bearer token (never leaked cross-origin to CDN downloads).
    pub access_token: Option<String>,
}

fn default_github_id() -> String {
    "github".to_owned()
}

/// Configuration used to initialize [`DesktopUpdater`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesktopUpdaterConfig {
    /// Application identifier (e.g., `com.example.desktop`).
    pub app_id: String,
    /// Installed semantic version string.
    pub installed_version: String,
    /// Active release channel (`stable` or `prerelease`).
    #[serde(default)]
    pub channel: ReleaseChannel,
    /// Optional minimum supported version enforced by policy.
    pub min_supported_version: Option<String>,
    /// Allow downgrades (defaults to `false`; keep `false` in production).
    #[serde(default)]
    pub allow_downgrade: bool,
    /// Require Ed25519-signed manifests (defaults to `true`).
    #[serde(default = "default_true")]
    pub require_signed_manifest: bool,
    /// Trusted Ed25519 verifying keys.
    #[serde(default)]
    pub trusted_keys: Vec<DesktopTrustedKey>,
    /// Optional GitHub Releases provider configuration.
    pub github_provider: Option<DesktopGitHubProviderConfig>,
    /// Optional persisted anti-replay watermark restored from OS-protected storage.
    pub anti_replay: Option<AntiReplayState>,
    /// Optional maximum concurrent downloads (defaults to 2).
    pub max_concurrent_downloads: Option<usize>,
    /// Optional maximum asset size in bytes.
    pub max_asset_size: Option<u64>,
    /// Optional persisted session TTL in seconds.
    pub session_ttl_seconds: Option<u64>,
    /// Optional bounded event queue capacity.
    pub event_queue_capacity: Option<usize>,
    /// Initial offline connectivity hint.
    #[serde(default)]
    pub is_offline: bool,
    /// Allow loopback HTTP URLs strictly when built with `test-insecure-http`.
    #[serde(default)]
    pub allow_loopback_http_for_tests: bool,
}

fn default_true() -> bool {
    true
}

/// Detects and constructs the default [`DesktopPlatformAdapter`] for the current OS.
pub fn detect_desktop_adapter(app_id: &str) -> DesktopResult<Arc<dyn DesktopPlatformAdapter>> {
    #[cfg(target_os = "windows")]
    {
        Ok(Arc::new(crate::windows::WindowsDesktopAdapter::from_env(
            app_id,
        )?))
    }
    #[cfg(target_os = "linux")]
    {
        Ok(Arc::new(crate::linux::LinuxDesktopAdapter::from_env(
            app_id,
        )?))
    }
    #[cfg(target_os = "macos")]
    {
        Ok(Arc::new(crate::macos::MacosCompatibilityAdapter::from_env(
            app_id,
        )?))
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        let _ = sanitize_app_id(app_id)?;
        Err(DesktopError::UnsupportedPlatformFeature(format!(
            "unsupported desktop OS '{}'",
            std::env::consts::OS
        )))
    }
}

/// Primary desktop SDK entry point wrapping `universal_updater_core::UpdateOrchestrator`
/// with a native [`DesktopPlatformAdapter`].
pub struct DesktopUpdater {
    orchestrator: UpdateOrchestrator,
    adapter: Arc<dyn DesktopPlatformAdapter>,
}

impl DesktopUpdater {
    /// Initializes [`DesktopUpdater`] using the automatically detected OS adapter.
    pub fn new(config: DesktopUpdaterConfig) -> DesktopResult<Self> {
        let adapter = detect_desktop_adapter(&config.app_id)?;
        Self::with_adapter(config, adapter)
    }

    /// Initializes [`DesktopUpdater`] with an explicit [`DesktopPlatformAdapter`]
    /// (recommended for custom host policies and isolated tests).
    pub fn with_adapter(
        config: DesktopUpdaterConfig,
        adapter: Arc<dyn DesktopPlatformAdapter>,
    ) -> DesktopResult<Self> {
        let safe_app = sanitize_app_id(&config.app_id)?;
        adapter.ensure_secure_storage()?;

        let installed = Version::parse(&config.installed_version).map_err(DesktopError::Core)?;
        let target = adapter.platform_info().target.clone();
        let download_dir = adapter.storage_paths().downloads_dir.clone();

        let mut trusted_keys = TrustedKeyStore::new();
        for entry in &config.trusted_keys {
            trusted_keys
                .add_key_hex(&entry.key_id, &entry.public_key_hex)
                .map_err(DesktopError::Core)?;
        }

        let mut policy = UpdatePolicy {
            channel: config.channel,
            allow_downgrade: config.allow_downgrade,
            require_signed_manifest: config.require_signed_manifest,
            ..UpdatePolicy::default()
        };
        if let Some(ref min_ver) = config.min_supported_version {
            policy.min_supported_version =
                Some(Version::parse(min_ver).map_err(DesktopError::Core)?);
        }
        if let Some(max_asset) = config.max_asset_size {
            policy.max_asset_size = max_asset;
        }
        policy.validate().map_err(DesktopError::Core)?;

        let url_policy = build_url_policy(config.allow_loopback_http_for_tests);
        let dl_config = DownloadConfig {
            url_policy: url_policy.clone(),
            max_asset_size: policy.max_asset_size,
            max_concurrent_downloads: config.max_concurrent_downloads.unwrap_or(2).max(1),
            request_timeout: policy.request_timeout,
            read_timeout: policy.download_read_timeout,
            retry_policy: policy.retry_policy.clone(),
            ..DownloadConfig::default()
        };

        let mut builder = UpdateOrchestrator::builder(&safe_app, installed, target, &download_dir)
            .with_trusted_keys(trusted_keys)
            .with_policy(policy)
            .with_url_policy(url_policy.clone())
            .with_download_config(dl_config)
            .with_offline(config.is_offline);

        if let Some(capacity) = config.event_queue_capacity {
            builder = builder.with_event_queue_capacity(capacity.clamp(1, 10_000));
        }
        if let Some(ttl_secs) = config.session_ttl_seconds {
            builder = builder.with_session_ttl(Duration::from_secs(ttl_secs));
        }
        if let Some(anti_replay) = config.anti_replay {
            builder = builder.with_anti_replay_state(anti_replay);
        }
        if let Some(gh) = config.github_provider {
            let mut gh_cfg = GitHubReleasesConfig::new(gh.owner, gh.repo)
                .with_url_policy(url_policy)
                .with_timeout(Duration::from_secs(30));
            if let Some(base) = gh.api_base_url {
                gh_cfg = gh_cfg.with_api_base_url(base);
            }
            if let Some(token) = gh.access_token {
                gh_cfg = gh_cfg.with_access_token(token);
            }
            let provider = GitHubReleasesProvider::new(gh_cfg)
                .map_err(DesktopError::Core)?
                .with_id(gh.id);
            builder = builder.with_provider(Arc::new(provider));
        }

        let orchestrator = builder.build().map_err(DesktopError::Core)?;
        Ok(Self {
            orchestrator,
            adapter,
        })
    }

    /// Returns detected OS, architecture, distribution, and display session info.
    #[must_use]
    pub fn platform_info(&self) -> &DesktopPlatformInfo {
        self.adapter.platform_info()
    }

    /// Returns honest capability flags for the active desktop environment.
    #[must_use]
    pub fn capabilities(&self) -> &DesktopCapabilities {
        self.adapter.capabilities()
    }

    /// Returns OS-conventional storage directories owned by this updater.
    #[must_use]
    pub fn storage_paths(&self) -> &DesktopStoragePaths {
        self.adapter.storage_paths()
    }

    /// Creates an owner-only, non-executable temporary file inside updater storage.
    pub fn create_secure_temp_file(
        &self,
        prefix: &str,
        suffix: &str,
    ) -> DesktopResult<SecureTempFile> {
        self.adapter.create_secure_temp_file(prefix, suffix)
    }

    /// Subscribes to ordered orchestration and download progress events.
    #[must_use]
    pub fn subscribe_events(&self) -> EventSubscription {
        self.orchestrator.subscribe()
    }

    /// Returns the current lifecycle state machine state.
    pub async fn status(&self) -> UpdateState {
        self.orchestrator.state().await
    }

    /// Returns the currently verified artifact ready for handoff, if any.
    pub async fn verified_artifact(&self) -> Option<VerifiedUpdateArtifact> {
        self.orchestrator.verified_artifact().await
    }

    /// Exports the current anti-replay watermark for OS-protected persistence.
    pub async fn export_anti_replay_state(&self) -> AntiReplayState {
        self.orchestrator.export_anti_replay_state().await
    }

    /// Switches the active release channel (`Stable` or `Prerelease`).
    pub async fn set_channel(&self, channel: ReleaseChannel) {
        self.orchestrator.set_channel(channel).await;
    }

    /// Updates the host-reported offline hint.
    pub async fn set_offline(&self, offline: bool) {
        self.orchestrator.set_offline(offline).await;
    }

    /// Checks the configured default provider for updates.
    pub async fn check_for_updates(&self) -> DesktopResult<OrchestratedCheckOutcome> {
        self.orchestrator
            .check_for_updates()
            .await
            .map_err(DesktopError::Core)
    }

    /// Evaluates and cryptographically verifies a raw signed manifest JSON payload.
    pub async fn check_with_manifest(
        &self,
        raw_manifest_json: &[u8],
    ) -> DesktopResult<OrchestratedCheckOutcome> {
        self.orchestrator
            .check_with_manifest(raw_manifest_json, Utc::now())
            .await
            .map_err(DesktopError::Core)
    }

    /// Downloads, verifies SHA-256 integrity, and stages the available update artifact.
    pub async fn download_update(&self) -> DesktopResult<VerifiedUpdateArtifact> {
        self.orchestrator
            .start_update()
            .await
            .map_err(DesktopError::Core)
    }

    /// Pauses the active download while preserving partial data for resume.
    pub async fn pause_download(&self) -> DesktopResult<()> {
        self.orchestrator
            .pause_download()
            .await
            .map_err(DesktopError::Core)
    }

    /// Resumes a paused or interrupted verified download.
    pub async fn resume_download(&self) -> DesktopResult<VerifiedUpdateArtifact> {
        self.orchestrator
            .resume_download()
            .await
            .map_err(DesktopError::Core)
    }

    /// Cancels the active operation or current non-terminal update session.
    pub async fn cancel_update(&self, reason: Option<String>) -> DesktopResult<bool> {
        self.orchestrator
            .cancel_session(reason)
            .await
            .map_err(DesktopError::Core)
    }

    /// Recovers persisted sessions after process crash or restart, re-verifying hashes.
    pub async fn recover_sessions(&self) -> DesktopResult<Vec<RecoveryOutcome>> {
        self.orchestrator
            .recover_sessions(Utc::now())
            .await
            .map_err(DesktopError::Core)
    }

    /// Deletes expired, abandoned, or corrupt persisted session entries.
    pub async fn cleanup_expired_sessions(&self) -> DesktopResult<CleanupReport> {
        self.orchestrator
            .cleanup_expired_sessions(Utc::now())
            .await
            .map_err(DesktopError::Core)
    }

    /// Registers or previews periodic background update checks on the desktop OS.
    pub fn schedule_background_checks(
        &self,
        config: &ScheduleConfig,
    ) -> DesktopResult<ScheduleOutcome> {
        self.adapter.schedule_background_check(config)
    }

    /// Removes a previously registered background update-check task.
    pub fn remove_background_checks(&self, task_name: &str) -> DesktopResult<ScheduleOutcome> {
        self.adapter.remove_background_check(task_name)
    }

    /// Delivers a desktop notification if supported in the active session.
    pub fn notify(&self, request: &NotificationRequest) -> DesktopResult<NotificationOutcome> {
        self.adapter.send_notification(request)
    }

    /// Re-verifies integrity and authorization before handing off a verified update
    /// artifact to the platform installer/file-manager/package-manager boundary.
    ///
    /// Preserves recovery information and records failure state if handoff fails.
    pub async fn request_install_handoff(
        &self,
        request: &HandoffRequest,
    ) -> DesktopResult<HandoffOutcome> {
        let sid = request.artifact.session_id.clone();
        if !request.dry_run {
            let active_sid = self.orchestrator.active_session_id().await;
            if active_sid.as_ref() != Some(&sid) {
                return Err(DesktopError::Core(
                    universal_updater_core::UpdaterError::PreconditionFailed(
                        "handoff artifact session does not match active verified session"
                            .to_owned(),
                    ),
                ));
            }
        }
        match self.adapter.handoff_verified_artifact(request).await {
            Ok(outcome) => {
                if !request.dry_run {
                    match outcome {
                        HandoffOutcome::Cancelled { ref reason, .. } => {
                            let _ = self
                                .orchestrator
                                .mark_installation_failed(&sid, reason)
                                .await;
                        }
                        HandoffOutcome::DryRunVerified { .. } => {}
                        HandoffOutcome::RevealedInFileManager { .. }
                        | HandoffOutcome::PackageManagerCommandPrepared { .. }
                        | HandoffOutcome::OpenedWithUserConsent { .. }
                        | HandoffOutcome::DelegatedToPhase6SwiftSdk { .. } => {
                            self.orchestrator
                                .mark_installation_pending(&sid)
                                .await
                                .map_err(DesktopError::Core)?;
                        }
                    }
                }
                Ok(outcome)
            }
            Err(err) => {
                if !request.dry_run && !matches!(err, DesktopError::UserAuthorizationRequired(_)) {
                    let _ = self
                        .orchestrator
                        .mark_installation_failed(&sid, &err.to_string())
                        .await;
                }
                Err(err)
            }
        }
    }

    /// Records completion of an OS-authorized installation.
    pub async fn mark_installation_completed(&self, session_id: &SessionId) -> DesktopResult<()> {
        self.orchestrator
            .mark_installation_completed(session_id)
            .await
            .map_err(DesktopError::Core)
    }

    /// Records failure or user cancellation of an installation handoff.
    pub async fn mark_installation_failed(
        &self,
        session_id: &SessionId,
        reason: &str,
    ) -> DesktopResult<()> {
        self.orchestrator
            .mark_installation_failed(session_id, reason)
            .await
            .map_err(DesktopError::Core)
    }
}

fn build_url_policy(allow_loopback_http: bool) -> UrlPolicy {
    #[cfg(feature = "test-insecure-http")]
    {
        if allow_loopback_http {
            return UrlPolicy::allow_loopback_http_for_tests();
        }
    }
    let _ = allow_loopback_http;
    UrlPolicy::strict_https()
}
