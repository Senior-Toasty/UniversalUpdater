//! High-level public API facade coordinating providers, policies, manifests,
//! downloads, verification, and the update state machine.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use tokio::sync::{Mutex, RwLock, broadcast};

use crate::download::{
    CancellationToken, DownloadConfig, DownloadEngine, DownloadRequest, DownloadResult,
    RecoverableDownload, StorageSpaceChecker, verify_downloaded_asset,
};
use crate::error::{Result, UpdaterError};
use crate::manifest::{
    AntiReplayState, ManifestExpectation, VerifiedManifest, verify_manifest_json,
};
use crate::platform::PlatformTarget;
use crate::policy::{NetworkFailurePolicy, ReleaseChannel, UpdateEligibility, UpdatePolicy};
use crate::provider::{ReleaseInfo, ReleaseQuery, UpdateProvider};
use crate::security::{TrustedKeyStore, UrlPolicy};
use crate::state::{UpdateEvent, UpdateState, UpdateStateMachine};
use crate::version::Version;

const EVENT_BUFFER_CAPACITY: usize = 128;

/// Outcome of an update check operation.
#[derive(Debug, Clone)]
pub struct UpdateCheckOutcome {
    /// Release metadata returned by the provider (or cache fallback).
    pub release: ReleaseInfo,
    /// Cryptographically verified manifest when available and verified.
    pub verified_manifest: Option<VerifiedManifest>,
    /// Policy eligibility decision.
    pub eligibility: UpdateEligibility,
    /// True when the result came from cached metadata due to offline/network fallback.
    pub from_cache: bool,
}

/// Configuration snapshot used to construct an [`Updater`].
#[derive(Debug, Clone)]
pub struct UpdaterConfig {
    /// Unique application identifier (e.g., `com.example.app`).
    pub app_id: String,
    /// Currently installed version reported by the host platform.
    pub installed_version: Version,
    /// Target device platform and CPU architecture.
    pub target: PlatformTarget,
    /// Directory where temporary `.part` and verified artifacts are written.
    pub download_dir: PathBuf,
    /// Trusted Ed25519 signing key store.
    pub trusted_keys: TrustedKeyStore,
    /// Active update policy.
    pub policy: UpdatePolicy,
    /// URL validation policy (strict HTTPS by default).
    pub url_policy: UrlPolicy,
    /// Optional last cached release metadata for offline fallback.
    pub cached_release: Option<ReleaseInfo>,
    /// Persisted anti-replay state restored from tamper-resistant host storage.
    pub anti_replay: AntiReplayState,
    /// Optional hint that the host currently has no network connectivity.
    pub is_offline: bool,
}

/// Builder for constructing a configured [`Updater`].
pub struct UpdaterBuilder {
    config: UpdaterConfig,
    providers: Vec<Arc<dyn UpdateProvider>>,
    space_checker: Option<Arc<dyn StorageSpaceChecker>>,
}

impl UpdaterBuilder {
    /// Starts building an updater for a single application instance.
    #[must_use]
    pub fn new(
        app_id: impl Into<String>,
        installed_version: Version,
        target: PlatformTarget,
        download_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            config: UpdaterConfig {
                app_id: app_id.into(),
                installed_version,
                target,
                download_dir: download_dir.into(),
                trusted_keys: TrustedKeyStore::new(),
                policy: UpdatePolicy::default(),
                url_policy: UrlPolicy::strict_https(),
                cached_release: None,
                anti_replay: AntiReplayState::new(),
                is_offline: false,
            },
            providers: Vec::new(),
            space_checker: None,
        }
    }

    /// Sets the trusted Ed25519 signing key store.
    #[must_use]
    pub fn with_trusted_keys(mut self, keys: TrustedKeyStore) -> Self {
        self.config.trusted_keys = keys;
        self
    }

    /// Sets the initial [`UpdatePolicy`].
    #[must_use]
    pub fn with_policy(mut self, policy: UpdatePolicy) -> Self {
        self.config.policy = policy;
        self
    }

    /// Sets the [`UrlPolicy`] (defaults to strict HTTPS).
    #[must_use]
    pub fn with_url_policy(mut self, url_policy: UrlPolicy) -> Self {
        self.config.url_policy = url_policy;
        self
    }

    /// Restores persisted [`AntiReplayState`] from host storage.
    #[must_use]
    pub fn with_anti_replay_state(mut self, state: AntiReplayState) -> Self {
        self.config.anti_replay = state;
        self
    }

    /// Supplies a previously cached release for offline fallback.
    #[must_use]
    pub fn with_cached_release(mut self, release: ReleaseInfo) -> Self {
        self.config.cached_release = Some(release);
        self
    }

    /// Registers an update provider. The first registered provider becomes default.
    #[must_use]
    pub fn with_provider(mut self, provider: Arc<dyn UpdateProvider>) -> Self {
        self.providers.push(provider);
        self
    }

    /// Installs a host-supplied storage free-space checker.
    #[must_use]
    pub fn with_storage_checker(mut self, checker: Arc<dyn StorageSpaceChecker>) -> Self {
        self.space_checker = Some(checker);
        self
    }

    /// Validates configuration and builds the [`Updater`].
    pub fn build(self) -> Result<Updater> {
        if self.config.app_id.trim().is_empty() {
            return Err(UpdaterError::InvalidConfig(
                "app_id must not be empty".to_owned(),
            ));
        }
        self.config.policy.validate()?;

        let dl_config = DownloadConfig {
            retry_policy: self.config.policy.retry_policy.clone(),
            request_timeout: self.config.policy.request_timeout,
            read_timeout: self.config.policy.download_read_timeout,
            max_asset_size: self.config.policy.max_asset_size,
            url_policy: self.config.url_policy.clone(),
            ..DownloadConfig::default()
        };
        let mut downloader = DownloadEngine::new(dl_config)?;
        if let Some(checker) = self.space_checker {
            downloader = downloader.with_storage_checker(checker);
        }

        let mut provider_map = BTreeMap::new();
        let mut default_provider_id = None;
        for provider in self.providers {
            let id = provider.id().to_owned();
            if default_provider_id.is_none() {
                default_provider_id = Some(id.clone());
            }
            provider_map.insert(id, provider);
        }

        let (event_tx, _) = broadcast::channel(EVENT_BUFFER_CAPACITY);

        Ok(Updater {
            app_id: self.config.app_id,
            installed_version: self.config.installed_version,
            target: self.config.target,
            download_dir: self.config.download_dir,
            url_policy: self.config.url_policy,
            trusted_keys: RwLock::new(self.config.trusted_keys),
            policy: RwLock::new(self.config.policy),
            providers: RwLock::new(provider_map),
            default_provider_id: RwLock::new(default_provider_id),
            anti_replay: RwLock::new(self.config.anti_replay),
            cached_release: RwLock::new(self.config.cached_release),
            active_manifest: RwLock::new(None),
            is_offline: RwLock::new(self.config.is_offline),
            state_machine: Mutex::new(UpdateStateMachine::new()),
            active_cancel: Mutex::new(None),
            active_op: Mutex::new(None),
            downloader,
            event_tx,
        })
    }
}

/// Primary entry point for checking, verifying, downloading, and monitoring updates.
///
/// The core never automatically installs downloaded files; once the state reaches
/// [`UpdateState::Verified`], the host platform adapter must invoke its own
/// OS-authorized installation flow.
pub struct Updater {
    app_id: String,
    installed_version: Version,
    target: PlatformTarget,
    download_dir: PathBuf,
    url_policy: UrlPolicy,
    trusted_keys: RwLock<TrustedKeyStore>,
    policy: RwLock<UpdatePolicy>,
    providers: RwLock<BTreeMap<String, Arc<dyn UpdateProvider>>>,
    default_provider_id: RwLock<Option<String>>,
    anti_replay: RwLock<AntiReplayState>,
    cached_release: RwLock<Option<ReleaseInfo>>,
    active_manifest: RwLock<Option<VerifiedManifest>>,
    is_offline: RwLock<bool>,
    state_machine: Mutex<UpdateStateMachine>,
    active_cancel: Mutex<Option<CancellationToken>>,
    active_op: Mutex<Option<&'static str>>,
    downloader: DownloadEngine,
    event_tx: broadcast::Sender<UpdateEvent>,
}

impl Updater {
    /// Creates a new [`UpdaterBuilder`].
    #[must_use]
    pub fn builder(
        app_id: impl Into<String>,
        installed_version: Version,
        target: PlatformTarget,
        download_dir: impl Into<PathBuf>,
    ) -> UpdaterBuilder {
        UpdaterBuilder::new(app_id, installed_version, target, download_dir)
    }

    /// Registers an update provider dynamically.
    pub async fn register_provider(&self, provider: Arc<dyn UpdateProvider>) {
        let id = provider.id().to_owned();
        self.providers.write().await.insert(id.clone(), provider);
        let mut default_id = self.default_provider_id.write().await;
        if default_id.is_none() {
            *default_id = Some(id);
        }
    }

    /// Returns the identifiers of all registered release providers.
    pub async fn list_providers(&self) -> Vec<String> {
        self.providers.read().await.keys().cloned().collect()
    }

    /// Selects a registered provider as the default used by [`Updater::check_for_updates`].
    pub async fn select_default_provider(&self, provider_id: &str) -> Result<()> {
        if !self.providers.read().await.contains_key(provider_id) {
            return Err(UpdaterError::ProviderNotFound(provider_id.to_owned()));
        }
        *self.default_provider_id.write().await = Some(provider_id.to_owned());
        Ok(())
    }

    /// Lists available eligible releases from the chosen (or default) provider.
    ///
    /// Returned metadata is **untrusted** until verified via `check_with_provider`
    /// or `check_with_manifest`.
    pub async fn list_releases(&self, provider_id: Option<&str>) -> Result<Vec<ReleaseInfo>> {
        let (provider, policy) = self.resolve_provider_and_policy(provider_id).await?;
        let query = ReleaseQuery {
            channel: policy.channel,
            include_prerelease: policy.channel.allows_prerelease(),
            target: self.target.clone(),
            max_response_bytes: policy.max_metadata_size,
        };
        provider.list_releases(&query).await
    }

    /// Fetches normalized release metadata from the chosen (or default) provider
    /// without advancing update state or bypassing manifest verification.
    pub async fn fetch_release_metadata(&self, provider_id: Option<&str>) -> Result<ReleaseInfo> {
        let (provider, policy) = self.resolve_provider_and_policy(provider_id).await?;
        let query = ReleaseQuery {
            channel: policy.channel,
            include_prerelease: policy.channel.allows_prerelease(),
            target: self.target.clone(),
            max_response_bytes: policy.max_metadata_size,
        };
        provider.fetch_latest_release(&query).await
    }

    async fn resolve_provider_and_policy(
        &self,
        provider_id: Option<&str>,
    ) -> Result<(Arc<dyn UpdateProvider>, UpdatePolicy)> {
        let id = match provider_id {
            Some(id) => id.to_owned(),
            None => self
                .default_provider_id
                .read()
                .await
                .clone()
                .ok_or_else(|| {
                    UpdaterError::ProviderNotFound("no default provider registered".to_owned())
                })?,
        };
        let provider = self
            .providers
            .read()
            .await
            .get(&id)
            .cloned()
            .ok_or_else(|| UpdaterError::ProviderNotFound(id))?;
        let policy = self.policy.read().await.clone();
        Ok((provider, policy))
    }

    /// Replaces the active [`UpdatePolicy`] after validating its invariants.
    ///
    /// Note: download-engine transport limits (`max_asset_size`, timeouts, retry
    /// policy) are captured when [`UpdaterBuilder::build`] creates the internal
    /// [`DownloadEngine`]; rebuild the updater to apply new transport limits.
    pub async fn configure_policy(&self, policy: UpdatePolicy) -> Result<()> {
        policy.validate()?;
        *self.policy.write().await = policy;
        Ok(())
    }

    /// Updates only the active [`ReleaseChannel`].
    pub async fn set_channel(&self, channel: ReleaseChannel) {
        self.policy.write().await.channel = channel;
    }

    /// Updates the host-reported offline flag.
    pub async fn set_offline(&self, offline: bool) {
        *self.is_offline.write().await = offline;
    }

    /// Replaces the trusted Ed25519 key store (e.g., after key rotation/revocation).
    ///
    /// Callers must preserve any previously revoked key IDs in `keys`; replacing
    /// the store discards prior revocation tombstones not present in the new store.
    pub async fn set_trusted_keys(&self, keys: TrustedKeyStore) {
        *self.trusted_keys.write().await = keys;
    }

    /// Returns a snapshot of the current [`UpdateState`].
    pub async fn state(&self) -> UpdateState {
        self.state_machine.lock().await.current()
    }

    /// Subscribes to lifecycle [`UpdateEvent`] notifications.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<UpdateEvent> {
        self.event_tx.subscribe()
    }

    /// Returns the most recently fetched or cached [`ReleaseInfo`], if any.
    pub async fn latest_release(&self) -> Option<ReleaseInfo> {
        self.cached_release.read().await.clone()
    }

    /// Returns the currently verified manifest candidate, if any.
    pub async fn verified_manifest(&self) -> Option<VerifiedManifest> {
        self.active_manifest.read().await.clone()
    }

    /// Exports the current [`AntiReplayState`] so the host can persist it safely.
    pub async fn export_anti_replay_state(&self) -> AntiReplayState {
        self.anti_replay.read().await.clone()
    }

    /// Checks the default registered provider for updates using current policy.
    pub async fn check_for_updates(&self) -> Result<UpdateCheckOutcome> {
        let provider_id = self
            .default_provider_id
            .read()
            .await
            .clone()
            .ok_or_else(|| {
                UpdaterError::ProviderNotFound("no default provider registered".to_owned())
            })?;
        self.check_with_provider(&provider_id, Utc::now()).await
    }

    /// Checks a named provider for updates at timestamp `now`.
    pub async fn check_with_provider(
        &self,
        provider_id: &str,
        now: DateTime<Utc>,
    ) -> Result<UpdateCheckOutcome> {
        self.acquire_op("check_provider").await?;
        let res = self.check_with_provider_inner(provider_id, now).await;
        self.release_op().await;
        res
    }

    async fn check_with_provider_inner(
        &self,
        provider_id: &str,
        now: DateTime<Utc>,
    ) -> Result<UpdateCheckOutcome> {
        let provider = self
            .providers
            .read()
            .await
            .get(provider_id)
            .cloned()
            .ok_or_else(|| UpdaterError::ProviderNotFound(provider_id.to_owned()))?;

        let policy = self.policy.read().await.clone();
        self.transition_emit(UpdateState::Checking).await?;

        let offline = *self.is_offline.read().await;
        if offline {
            return self
                .handle_offline_or_network_fallback(
                    &policy,
                    policy.on_offline,
                    UpdaterError::Network("device is offline".to_owned()),
                    now,
                )
                .await;
        }

        let query = ReleaseQuery {
            channel: policy.channel,
            include_prerelease: policy.channel.allows_prerelease(),
            target: self.target.clone(),
            max_response_bytes: policy.max_metadata_size,
        };

        let release = match provider.fetch_latest_release(&query).await {
            Ok(rel) => rel,
            Err(err) if err.is_retryable() => {
                return self
                    .handle_offline_or_network_fallback(
                        &policy,
                        policy.on_network_failure,
                        err,
                        now,
                    )
                    .await;
            }
            Err(err) => {
                self.fail_emit(&err).await;
                return Err(err);
            }
        };

        // If a signed manifest is present or required, fetch and verify it before trusting metadata.
        let verified_manifest = match &release.manifest_asset {
            Some(manifest_asset) => {
                let raw = match provider
                    .fetch_manifest_bytes(&manifest_asset.download_url, policy.max_metadata_size)
                    .await
                {
                    Ok(bytes) => bytes,
                    Err(err) => {
                        self.fail_emit(&err).await;
                        return Err(err);
                    }
                };
                match self.verify_manifest_candidate(&raw, &policy, now).await {
                    Ok(verified) => Some(verified),
                    Err(err) => {
                        self.fail_emit(&err).await;
                        return Err(err);
                    }
                }
            }
            None if policy.require_signed_manifest => {
                let err = UpdaterError::InvalidManifest(
                    "release does not contain a required signed update manifest".to_owned(),
                );
                self.fail_emit(&err).await;
                return Err(err);
            }
            None => None,
        };

        let (candidate_version, candidate_min_supported, candidate_prerelease) =
            match &verified_manifest {
                Some(vm) => (
                    &vm.payload().version,
                    vm.payload().min_supported_version.as_ref(),
                    vm.payload().channel.allows_prerelease(),
                ),
                None => (&release.version, None, release.is_prerelease),
            };

        let eligibility = policy.evaluate_eligibility(
            &self.installed_version,
            candidate_version,
            candidate_prerelease,
            candidate_min_supported,
            now,
        );

        if matches!(eligibility, UpdateEligibility::RejectedDowngrade) {
            *self.active_manifest.write().await = None;
            let err = UpdaterError::DowngradeRejected {
                current: self.installed_version.to_string(),
                candidate: candidate_version.to_string(),
            };
            self.fail_emit(&err).await;
            return Err(err);
        }

        if let Some(ref vm) = verified_manifest {
            self.anti_replay.write().await.record(vm);
        }
        *self.cached_release.write().await = Some(release.clone());
        *self.active_manifest.write().await = verified_manifest.clone();

        match &eligibility {
            UpdateEligibility::Available { mandatory } => {
                self.transition_emit(UpdateState::UpdateAvailable).await?;
                self.emit(UpdateEvent::UpdateDetected {
                    version: candidate_version.clone(),
                    mandatory: *mandatory,
                    release_notes: verified_manifest
                        .as_ref()
                        .and_then(|m| m.payload().release_notes.clone())
                        .or_else(|| release.release_notes.clone()),
                });
            }
            _ => {
                self.transition_emit(UpdateState::UpToDate).await?;
            }
        }

        Ok(UpdateCheckOutcome {
            release,
            verified_manifest,
            eligibility,
            from_cache: false,
        })
    }

    /// Evaluates a raw signed manifest JSON document directly (offline/push-feed path).
    pub async fn check_with_manifest(
        &self,
        raw_manifest_json: &[u8],
        now: DateTime<Utc>,
    ) -> Result<(VerifiedManifest, UpdateEligibility)> {
        self.acquire_op("check_manifest").await?;
        let res = self.check_with_manifest_inner(raw_manifest_json, now).await;
        self.release_op().await;
        res
    }

    async fn check_with_manifest_inner(
        &self,
        raw_manifest_json: &[u8],
        now: DateTime<Utc>,
    ) -> Result<(VerifiedManifest, UpdateEligibility)> {
        let policy = self.policy.read().await.clone();
        self.transition_emit(UpdateState::Checking).await?;

        let verified = match self
            .verify_manifest_candidate(raw_manifest_json, &policy, now)
            .await
        {
            Ok(v) => v,
            Err(err) => {
                self.fail_emit(&err).await;
                return Err(err);
            }
        };

        let payload = verified.payload();
        let eligibility = policy.evaluate_eligibility(
            &self.installed_version,
            &payload.version,
            payload.channel.allows_prerelease(),
            payload.min_supported_version.as_ref(),
            now,
        );

        if matches!(eligibility, UpdateEligibility::RejectedDowngrade) {
            *self.active_manifest.write().await = None;
            let err = UpdaterError::DowngradeRejected {
                current: self.installed_version.to_string(),
                candidate: payload.version.to_string(),
            };
            self.fail_emit(&err).await;
            return Err(err);
        }

        self.anti_replay.write().await.record(&verified);
        *self.active_manifest.write().await = Some(verified.clone());

        match &eligibility {
            UpdateEligibility::Available { mandatory } => {
                self.transition_emit(UpdateState::UpdateAvailable).await?;
                self.emit(UpdateEvent::UpdateDetected {
                    version: payload.version.clone(),
                    mandatory: *mandatory,
                    release_notes: payload.release_notes.clone(),
                });
            }
            _ => {
                self.transition_emit(UpdateState::UpToDate).await?;
            }
        }

        Ok((verified, eligibility))
    }

    /// Downloads and cryptographically verifies the asset described by a [`VerifiedManifest`].
    ///
    /// Transitions: `UpdateAvailable|Failed|Cancelled|DownloadPaused -> Downloading -> Downloaded -> Verifying -> Verified`.
    /// On cancellation or failure, transitions to `Cancelled` or `Failed` respectively.
    pub async fn download_verified_update(
        &self,
        manifest: &VerifiedManifest,
    ) -> Result<DownloadResult> {
        self.acquire_op("download").await?;
        let res = self.download_verified_update_inner(manifest).await;
        self.release_op().await;
        res
    }

    async fn download_verified_update_inner(
        &self,
        manifest: &VerifiedManifest,
    ) -> Result<DownloadResult> {
        let cancel = CancellationToken::new();
        *self.active_cancel.lock().await = Some(cancel.clone());

        self.transition_emit(UpdateState::Downloading).await?;

        let request = DownloadRequest::from_verified_manifest(manifest, self.download_dir.clone());
        let event_tx = self.event_tx.clone();

        let result = self
            .downloader
            .download(&request, cancel, move |progress| {
                let _ = event_tx.send(UpdateEvent::DownloadProgress(progress));
            })
            .await;

        *self.active_cancel.lock().await = None;

        match result {
            Ok(dl) => {
                self.transition_emit(UpdateState::Downloaded).await?;
                self.transition_emit(UpdateState::Verifying).await?;

                // Perform an explicit verification pass before emitting Verified.
                if let Err(err) = verify_downloaded_asset(&dl.path, manifest, true).await {
                    self.fail_emit(&err).await;
                    return Err(err);
                }

                self.transition_emit(UpdateState::Verified).await?;
                self.emit(UpdateEvent::AssetVerified {
                    path: dl.path.clone(),
                    sha256: dl.sha256.clone(),
                    size: dl.size,
                });
                Ok(dl)
            }
            Err(UpdaterError::Paused) => {
                if self.state().await != UpdateState::DownloadPaused {
                    let _ = self.transition_emit(UpdateState::DownloadPaused).await;
                }
                Err(UpdaterError::Paused)
            }
            Err(UpdaterError::Cancelled) => {
                let _ = self.transition_emit(UpdateState::Cancelled).await;
                Err(UpdaterError::Cancelled)
            }
            Err(err) => {
                self.fail_emit(&err).await;
                Err(err)
            }
        }
    }

    /// Cancels an active download if one is running.
    pub async fn cancel_download(&self) -> bool {
        let guard = self.active_cancel.lock().await;
        if let Some(ref token) = *guard {
            token.cancel();
            true
        } else {
            false
        }
    }

    /// Requests pausing an active download while preserving partial data for resume.
    ///
    /// Uses [`CancellationToken::pause`] so partial files are preserved even when
    /// `cleanup_on_cancel` is `true`.
    pub async fn pause_download(&self) -> Result<()> {
        let guard = self.active_cancel.lock().await;
        let has_active = if let Some(ref token) = *guard {
            token.pause();
            true
        } else {
            false
        };
        drop(guard);
        if !has_active || self.state().await != UpdateState::DownloadPaused {
            self.transition_emit(UpdateState::DownloadPaused).await?;
        }
        Ok(())
    }

    /// Resumes a paused or interrupted verified update download.
    pub async fn resume_download(&self, manifest: &VerifiedManifest) -> Result<DownloadResult> {
        self.download_verified_update(manifest).await
    }

    /// Scans the configured download directory for interrupted/paused downloads
    /// recoverable after an application restart.
    pub async fn recover_interrupted_downloads(&self) -> Result<Vec<RecoverableDownload>> {
        self.downloader
            .recover_interrupted(&self.download_dir)
            .await
    }

    /// Independently verifies an already-downloaded file against a [`VerifiedManifest`].
    pub async fn verify_asset(
        &self,
        path: &Path,
        manifest: &VerifiedManifest,
        delete_on_failure: bool,
    ) -> Result<String> {
        self.acquire_op("verify").await?;
        let res = self
            .verify_asset_inner(path, manifest, delete_on_failure)
            .await;
        self.release_op().await;
        res
    }

    async fn verify_asset_inner(
        &self,
        path: &Path,
        manifest: &VerifiedManifest,
        delete_on_failure: bool,
    ) -> Result<String> {
        self.transition_emit(UpdateState::Verifying).await?;
        let meta = match tokio::fs::symlink_metadata(path).await {
            Ok(m) if !m.file_type().is_symlink() && m.file_type().is_file() => m,
            Ok(_) => {
                let err = UpdaterError::UnsafeFilename(
                    "artifact path must be a regular non-symlink file".to_owned(),
                );
                self.fail_emit(&err).await;
                return Err(err);
            }
            Err(e) => {
                let err = UpdaterError::from_io(e, 0);
                self.fail_emit(&err).await;
                return Err(err);
            }
        };
        match verify_downloaded_asset(path, manifest, delete_on_failure).await {
            Ok(digest) => {
                self.transition_emit(UpdateState::Verified).await?;
                self.emit(UpdateEvent::AssetVerified {
                    path: path.to_path_buf(),
                    sha256: digest.clone(),
                    size: meta.len(),
                });
                Ok(digest)
            }
            Err(err) => {
                self.fail_emit(&err).await;
                Err(err)
            }
        }
    }

    async fn acquire_op(&self, kind: &'static str) -> Result<()> {
        let mut guard = self.active_op.lock().await;
        if let Some(existing) = *guard {
            return Err(UpdaterError::OperationInProgress(format!(
                "{existing} operation is already running"
            )));
        }
        *guard = Some(kind);
        Ok(())
    }

    async fn release_op(&self) {
        *self.active_op.lock().await = None;
    }

    async fn verify_manifest_candidate(
        &self,
        raw_json: &[u8],
        policy: &UpdatePolicy,
        now: DateTime<Utc>,
    ) -> Result<VerifiedManifest> {
        let keys = self.trusted_keys.read().await;
        let anti_replay = self.anti_replay.read().await;

        let expectation = ManifestExpectation {
            app_id: &self.app_id,
            installed_version: &self.installed_version,
            target: &self.target,
            policy,
        };

        verify_manifest_json(
            raw_json,
            &keys,
            &expectation,
            &anti_replay,
            &self.url_policy,
            now,
        )
    }

    async fn handle_offline_or_network_fallback(
        &self,
        policy: &UpdatePolicy,
        behavior: NetworkFailurePolicy,
        err: UpdaterError,
        now: DateTime<Utc>,
    ) -> Result<UpdateCheckOutcome> {
        // Never leave a stale verified manifest attached across fallback or error paths.
        *self.active_manifest.write().await = None;
        if behavior == NetworkFailurePolicy::UseCachedRelease
            && let Some(cached) = self.cached_release.read().await.clone()
        {
            let eligibility = policy.evaluate_eligibility(
                &self.installed_version,
                &cached.version,
                cached.is_prerelease,
                None,
                now,
            );
            let target_state = if eligibility.is_available() {
                UpdateState::UpdateAvailable
            } else {
                UpdateState::UpToDate
            };
            self.transition_emit(target_state).await?;
            return Ok(UpdateCheckOutcome {
                release: cached,
                verified_manifest: None,
                eligibility,
                from_cache: true,
            });
        }
        self.fail_emit(&err).await;
        Err(err)
    }

    async fn transition_emit(&self, next: UpdateState) -> Result<()> {
        let event = self.state_machine.lock().await.transition(next)?;
        self.emit(event);
        Ok(())
    }

    async fn fail_emit(&self, err: &UpdaterError) {
        if let Ok(event) = self.state_machine.lock().await.fail(err) {
            self.emit(event);
        }
        self.emit(UpdateEvent::Error {
            kind: err.kind(),
            message: err.to_string(),
            retryable: err.is_retryable(),
        });
    }

    fn emit(&self, event: UpdateEvent) {
        let _ = self.event_tx.send(event);
    }
}
