//! Central asynchronous update orchestrator coordinating providers, policy,
//! signed manifests, the Phase 2 download engine, structured events, the
//! 14-state lifecycle machine, and durable session persistence/recovery.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::sync::{Mutex, RwLock};

use crate::download::{
    CancellationToken, DownloadConfig, DownloadEngine, DownloadRequest, ExistingFilePolicy,
    IntegrityFailurePolicy, StorageSpaceChecker, discover_recoverable_downloads,
    verify_file_integrity,
};
use crate::error::{ErrorKind, Result, UpdaterError};
use crate::events::{
    DEFAULT_EVENT_QUEUE_CAPACITY, EventBus, EventSubscription, OrchestratorEvent, SessionId,
    error_kind_label,
};
use crate::manifest::{
    AntiReplayState, ManifestExpectation, VerifiedManifest, verify_manifest_json,
};
use crate::platform::PlatformTarget;
use crate::policy::{NetworkFailurePolicy, ReleaseChannel, UpdateEligibility, UpdatePolicy};
use crate::provider::{ReleaseInfo, ReleaseQuery, UpdateProvider};
use crate::security::{
    TrustedKeyStore, UrlPolicy, sanitize_asset_filename, sanitize_diagnostic_text,
};
use crate::session::{
    CleanupReport, FileSessionStore, LoadedSessionEntry, PersistedArtifactRecord,
    PersistedErrorRecord, PersistedUpdateSession, RecoveryOutcome, SESSION_SCHEMA_VERSION,
    SessionStore, VerifiedUpdateArtifact,
};
use crate::state::{UpdateState, UpdateStateMachine};
use crate::version::Version;

/// Default time-to-live for persisted sessions before cleanup treats them as expired (7 days).
pub const DEFAULT_SESSION_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Result of a full orchestrator update check.
#[derive(Debug, Clone)]
pub struct OrchestratedCheckOutcome {
    /// Session identifier correlating all events and persistence for this check.
    pub session_id: SessionId,
    /// Release metadata returned by the provider (or cached fallback).
    pub release: Option<ReleaseInfo>,
    /// Verified signed manifest when present and cryptographically verified.
    pub verified_manifest: Option<VerifiedManifest>,
    /// Policy eligibility decision.
    pub eligibility: UpdateEligibility,
    /// True when the result came from cached fallback metadata.
    pub from_cache: bool,
    /// Current state machine state after the check finished.
    pub state: UpdateState,
}

#[derive(Debug, Clone)]
struct ActiveOperation {
    session_id: SessionId,
    kind: &'static str,
    cancel: CancellationToken,
    download_id: Option<crate::download::DownloadId>,
}

#[derive(Debug, Clone)]
struct SessionContext {
    session_id: SessionId,
    target_version: Option<Version>,
    channel: ReleaseChannel,
    mandatory: bool,
    selected_asset_filename: Option<String>,
    selected_asset_size: Option<u64>,
    download_id: Option<crate::download::DownloadId>,
    download_status: Option<crate::download::DownloadStatus>,
    signed_manifest_json: Option<String>,
    verified_artifact: Option<PersistedArtifactRecord>,
    last_error: Option<PersistedErrorRecord>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
}

/// Builder for constructing a configured [`UpdateOrchestrator`].
pub struct UpdateOrchestratorBuilder {
    app_id: String,
    installed_version: Version,
    target: PlatformTarget,
    download_dir: PathBuf,
    session_store: Option<Arc<dyn SessionStore>>,
    trusted_keys: TrustedKeyStore,
    policy: UpdatePolicy,
    url_policy: UrlPolicy,
    anti_replay: AntiReplayState,
    cached_release: Option<ReleaseInfo>,
    providers: Vec<Arc<dyn UpdateProvider>>,
    space_checker: Option<Arc<dyn StorageSpaceChecker>>,
    event_queue_capacity: usize,
    session_ttl: Duration,
    download_config_override: Option<DownloadConfig>,
    is_offline: bool,
}

impl UpdateOrchestratorBuilder {
    /// Starts configuring a new [`UpdateOrchestrator`].
    #[must_use]
    pub fn new(
        app_id: impl Into<String>,
        installed_version: Version,
        target: PlatformTarget,
        download_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            app_id: app_id.into(),
            installed_version,
            target,
            download_dir: download_dir.into(),
            session_store: None,
            trusted_keys: TrustedKeyStore::new(),
            policy: UpdatePolicy::default(),
            url_policy: UrlPolicy::strict_https(),
            anti_replay: AntiReplayState::new(),
            cached_release: None,
            providers: Vec::new(),
            space_checker: None,
            event_queue_capacity: DEFAULT_EVENT_QUEUE_CAPACITY,
            session_ttl: DEFAULT_SESSION_TTL,
            download_config_override: None,
            is_offline: false,
        }
    }

    /// Sets a custom platform-independent [`SessionStore`] (defaults to [`FileSessionStore`]
    /// inside `<download_dir>/.sessions`).
    #[must_use]
    pub fn with_session_store(mut self, store: Arc<dyn SessionStore>) -> Self {
        self.session_store = Some(store);
        self
    }

    /// Sets the trusted Ed25519 signing key store.
    #[must_use]
    pub fn with_trusted_keys(mut self, keys: TrustedKeyStore) -> Self {
        self.trusted_keys = keys;
        self
    }

    /// Sets the initial [`UpdatePolicy`].
    #[must_use]
    pub fn with_policy(mut self, policy: UpdatePolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Sets the [`UrlPolicy`] (defaults to strict HTTPS).
    #[must_use]
    pub fn with_url_policy(mut self, url_policy: UrlPolicy) -> Self {
        self.url_policy = url_policy;
        self
    }

    /// Supplies a custom Phase 2 [`DownloadConfig`].
    #[must_use]
    pub fn with_download_config(mut self, config: DownloadConfig) -> Self {
        self.download_config_override = Some(config);
        self
    }

    /// Restores persisted [`AntiReplayState`].
    #[must_use]
    pub fn with_anti_replay_state(mut self, state: AntiReplayState) -> Self {
        self.anti_replay = state;
        self
    }

    /// Supplies a previously cached release for offline/network fallback.
    #[must_use]
    pub fn with_cached_release(mut self, release: ReleaseInfo) -> Self {
        self.cached_release = Some(release);
        self
    }

    /// Registers an update provider. The first registered provider becomes the default.
    #[must_use]
    pub fn with_provider(mut self, provider: Arc<dyn UpdateProvider>) -> Self {
        self.providers.push(provider);
        self
    }

    /// Supplies a host-backed storage free-space checker.
    #[must_use]
    pub fn with_storage_checker(mut self, checker: Arc<dyn StorageSpaceChecker>) -> Self {
        self.space_checker = Some(checker);
        self
    }

    /// Sets the bounded queue capacity for emitted orchestration events (clamped to `1..=10_000`).
    #[must_use]
    pub fn with_event_queue_capacity(mut self, capacity: usize) -> Self {
        self.event_queue_capacity = capacity.clamp(1, 10_000);
        self
    }

    /// Sets the expiration TTL for persisted update sessions.
    #[must_use]
    pub fn with_session_ttl(mut self, ttl: Duration) -> Self {
        self.session_ttl = ttl;
        self
    }

    /// Sets the initial offline hint.
    #[must_use]
    pub fn with_offline(mut self, offline: bool) -> Self {
        self.is_offline = offline;
        self
    }

    /// Validates configuration and constructs the [`UpdateOrchestrator`].
    pub fn build(self) -> Result<UpdateOrchestrator> {
        if self.app_id.trim().is_empty() {
            return Err(UpdaterError::InvalidConfig(
                "app_id must not be empty".to_owned(),
            ));
        }
        self.policy.validate()?;

        let dl_config = match self.download_config_override {
            Some(cfg) => cfg,
            None => DownloadConfig {
                retry_policy: self.policy.retry_policy.clone(),
                request_timeout: self.policy.request_timeout,
                read_timeout: self.policy.download_read_timeout,
                max_asset_size: self.policy.max_asset_size,
                url_policy: self.url_policy.clone(),
                existing_file_policy: ExistingFilePolicy::ReuseIfVerified,
                integrity_failure_policy: IntegrityFailurePolicy::Delete,
                ..DownloadConfig::default()
            },
        };
        let integrity_failure_policy = dl_config.integrity_failure_policy;

        let mut downloader = DownloadEngine::new(dl_config)?;
        if let Some(checker) = self.space_checker {
            downloader = downloader.with_storage_checker(checker);
        }

        let mut providers = BTreeMap::new();
        let mut default_provider_id = None;
        for provider in self.providers {
            let id = provider.id().to_owned();
            if default_provider_id.is_none() {
                default_provider_id = Some(id.clone());
            }
            providers.insert(id, provider);
        }

        let session_store = self.session_store.unwrap_or_else(|| {
            Arc::new(FileSessionStore::new(self.download_dir.join(".sessions")))
        });

        Ok(UpdateOrchestrator {
            app_id: self.app_id,
            installed_version: self.installed_version,
            target: self.target,
            download_dir: self.download_dir,
            url_policy: self.url_policy,
            integrity_failure_policy,
            session_ttl: self.session_ttl,
            trusted_keys: RwLock::new(self.trusted_keys),
            policy: RwLock::new(self.policy),
            providers: RwLock::new(providers),
            default_provider_id: RwLock::new(default_provider_id),
            anti_replay: RwLock::new(self.anti_replay),
            cached_release: RwLock::new(self.cached_release),
            active_manifest: RwLock::new(None),
            verified_artifact: RwLock::new(None),
            session_ctx: RwLock::new(None),
            is_offline: RwLock::new(self.is_offline),
            state_machine: Mutex::new(UpdateStateMachine::new()),
            active_op: Mutex::new(None),
            session_counter: AtomicU64::new(0),
            downloader,
            session_store,
            events: EventBus::new(self.event_queue_capacity),
        })
    }
}

/// Central Phase 3 update orchestrator.
///
/// Coordinates update checks, manifest verification, Phase 2 secure downloads,
/// integrity verification, durable session recovery, bounded event streaming,
/// and installation-handoff state management. Never executes or installs assets.
pub struct UpdateOrchestrator {
    app_id: String,
    installed_version: Version,
    target: PlatformTarget,
    download_dir: PathBuf,
    url_policy: UrlPolicy,
    integrity_failure_policy: IntegrityFailurePolicy,
    session_ttl: Duration,
    trusted_keys: RwLock<TrustedKeyStore>,
    policy: RwLock<UpdatePolicy>,
    providers: RwLock<BTreeMap<String, Arc<dyn UpdateProvider>>>,
    default_provider_id: RwLock<Option<String>>,
    anti_replay: RwLock<AntiReplayState>,
    cached_release: RwLock<Option<ReleaseInfo>>,
    active_manifest: RwLock<Option<VerifiedManifest>>,
    verified_artifact: RwLock<Option<VerifiedUpdateArtifact>>,
    session_ctx: RwLock<Option<SessionContext>>,
    is_offline: RwLock<bool>,
    state_machine: Mutex<UpdateStateMachine>,
    active_op: Mutex<Option<ActiveOperation>>,
    session_counter: AtomicU64,
    downloader: DownloadEngine,
    session_store: Arc<dyn SessionStore>,
    events: EventBus,
}

impl UpdateOrchestrator {
    /// Creates a new [`UpdateOrchestratorBuilder`].
    #[must_use]
    pub fn builder(
        app_id: impl Into<String>,
        installed_version: Version,
        target: PlatformTarget,
        download_dir: impl Into<PathBuf>,
    ) -> UpdateOrchestratorBuilder {
        UpdateOrchestratorBuilder::new(app_id, installed_version, target, download_dir)
    }

    /// Registers an update provider dynamically (first registered becomes default).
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

    /// Selects a registered provider as the default used by [`UpdateOrchestrator::check_for_updates`].
    pub async fn select_default_provider(&self, provider_id: &str) -> Result<()> {
        if !self.providers.read().await.contains_key(provider_id) {
            return Err(UpdaterError::ProviderNotFound(provider_id.to_owned()));
        }
        *self.default_provider_id.write().await = Some(provider_id.to_owned());
        Ok(())
    }

    /// Lists available eligible releases from the chosen (or default) provider.
    ///
    /// Returned metadata is **untrusted** until verified through `check_with_provider`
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
    /// without advancing state or bypassing manifest verification.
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

    /// Replaces the trusted Ed25519 key store (e.g., for key rotation or revocation).
    pub async fn set_trusted_keys(&self, keys: TrustedKeyStore) {
        *self.trusted_keys.write().await = keys;
    }

    /// Subscribes to structured, ordered [`OrchestratorEvent`] notifications.
    #[must_use]
    pub fn subscribe(&self) -> EventSubscription {
        self.events.subscribe()
    }

    /// Returns the current [`UpdateState`].
    pub async fn state(&self) -> UpdateState {
        self.state_machine.lock().await.current()
    }

    /// Returns the active or most recent [`SessionId`], if any.
    pub async fn active_session_id(&self) -> Option<SessionId> {
        self.session_ctx
            .read()
            .await
            .as_ref()
            .map(|c| c.session_id.clone())
    }

    /// Returns the current verified manifest, if one has passed verification.
    pub async fn verified_manifest(&self) -> Option<VerifiedManifest> {
        self.active_manifest.read().await.clone()
    }

    /// Returns the verified artifact descriptor ready for platform installation handoff.
    pub async fn verified_artifact(&self) -> Option<VerifiedUpdateArtifact> {
        self.verified_artifact.read().await.clone()
    }

    /// Exports the current [`AntiReplayState`] for host-side secure persistence.
    pub async fn export_anti_replay_state(&self) -> AntiReplayState {
        self.anti_replay.read().await.clone()
    }

    /// Checks the default registered provider for updates using current policy.
    pub async fn check_for_updates(&self) -> Result<OrchestratedCheckOutcome> {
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
    ///
    /// Rejects conflicting concurrent operations with [`UpdaterError::OperationInProgress`].
    pub async fn check_with_provider(
        &self,
        provider_id: &str,
        now: DateTime<Utc>,
    ) -> Result<OrchestratedCheckOutcome> {
        let provider = self
            .providers
            .read()
            .await
            .get(provider_id)
            .cloned()
            .ok_or_else(|| UpdaterError::ProviderNotFound(provider_id.to_owned()))?;

        let policy = self.policy.read().await.clone();
        let (session_id, cancel) = self.acquire_operation("check").await?;

        let res = self
            .check_with_provider_inner(provider, provider_id, &policy, &session_id, &cancel, now)
            .await;

        self.release_operation(&session_id).await;
        res
    }

    async fn check_with_provider_inner(
        &self,
        provider: Arc<dyn UpdateProvider>,
        provider_id: &str,
        policy: &UpdatePolicy,
        session_id: &SessionId,
        cancel: &CancellationToken,
        now: DateTime<Utc>,
    ) -> Result<OrchestratedCheckOutcome> {
        self.prepare_fresh_session(session_id.clone(), policy.channel, now)
            .await;
        self.transition_to(UpdateState::Checking).await?;
        self.emit(
            Some(session_id.clone()),
            UpdateState::Checking,
            OrchestratorEvent::UpdateCheckStarted {
                provider_id: provider_id.to_owned(),
                channel: policy.channel,
            },
        );
        self.persist_current_session(now).await?;

        if cancel.is_cancelled() {
            return self.handle_cancelled(session_id, None, now).await;
        }

        if *self.is_offline.read().await {
            return self
                .handle_check_fallback(
                    provider_id,
                    policy,
                    policy.on_offline,
                    UpdaterError::Network("device is offline".to_owned()),
                    session_id,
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

        let release = match run_cancellable_timed(
            provider.fetch_latest_release(&query),
            policy.request_timeout,
            cancel,
            "provider release lookup timed out",
        )
        .await
        {
            Ok(rel) => rel,
            Err(UpdaterError::Cancelled) => {
                return self.handle_cancelled(session_id, None, now).await;
            }
            Err(err) if err.is_retryable() => {
                return self
                    .handle_check_fallback(
                        provider_id,
                        policy,
                        policy.on_network_failure,
                        err,
                        session_id,
                        now,
                    )
                    .await;
            }
            Err(err) => {
                self.fail_and_persist(session_id, &err, now).await;
                return Err(err);
            }
        };

        let (verified_manifest, raw_manifest_json) = match &release.manifest_asset {
            Some(manifest_asset) => {
                let raw = match run_cancellable_timed(
                    provider.fetch_manifest_bytes(
                        &manifest_asset.download_url,
                        policy.max_metadata_size,
                    ),
                    policy.request_timeout,
                    cancel,
                    "manifest download timed out",
                )
                .await
                {
                    Ok(bytes) => bytes,
                    Err(UpdaterError::Cancelled) => {
                        return self.handle_cancelled(session_id, None, now).await;
                    }
                    Err(err) => {
                        self.fail_and_persist(session_id, &err, now).await;
                        return Err(err);
                    }
                };
                match self.verify_manifest_candidate(&raw, policy, now).await {
                    Ok(vm) => {
                        let raw_str = String::from_utf8(raw).ok();
                        (Some(vm), raw_str)
                    }
                    Err(err) => {
                        self.fail_and_persist(session_id, &err, now).await;
                        return Err(err);
                    }
                }
            }
            None if policy.require_signed_manifest => {
                let err = UpdaterError::InvalidManifest(
                    "release does not contain a required signed update manifest".to_owned(),
                );
                self.fail_and_persist(session_id, &err, now).await;
                return Err(err);
            }
            None => {
                // Ensure a compatible asset exists for this target platform/architecture.
                if release.selected_asset.is_none() {
                    let err = UpdaterError::NoCompatibleAsset {
                        platform: self.target.platform.to_string(),
                        arch: self.target.architecture.to_string(),
                    };
                    self.fail_and_persist(session_id, &err, now).await;
                    return Err(err);
                }
                (None, None)
            }
        };

        if let Some(ref vm) = verified_manifest {
            let payload = vm.payload();
            self.emit(
                Some(session_id.clone()),
                UpdateState::Checking,
                OrchestratorEvent::ManifestVerified {
                    version: payload.version.clone(),
                    channel: payload.channel,
                    manifest_sequence: payload.sequence,
                    key_id: payload.key_id.clone(),
                    asset_filename: payload.asset_filename.clone(),
                    asset_size: payload.asset_size,
                },
            );
        }

        let (candidate_version, candidate_channel, candidate_min, candidate_notes) =
            match &verified_manifest {
                Some(vm) => {
                    let p = vm.payload();
                    (
                        p.version.clone(),
                        p.channel,
                        p.min_supported_version.as_ref(),
                        p.release_notes
                            .clone()
                            .or_else(|| release.release_notes.clone()),
                    )
                }
                None => (
                    release.version.clone(),
                    if release.is_prerelease {
                        ReleaseChannel::Prerelease
                    } else {
                        ReleaseChannel::Stable
                    },
                    None,
                    release.release_notes.clone(),
                ),
            };

        let eligibility = policy.evaluate_eligibility(
            &self.installed_version,
            &candidate_version,
            candidate_channel.allows_prerelease(),
            candidate_min,
            now,
        );

        if matches!(eligibility, UpdateEligibility::RejectedDowngrade) {
            let err = UpdaterError::DowngradeRejected {
                current: self.installed_version.to_string(),
                candidate: candidate_version.to_string(),
            };
            self.fail_and_persist(session_id, &err, now).await;
            return Err(err);
        }

        if let Some(ref vm) = verified_manifest {
            self.anti_replay.write().await.record(vm);
        }
        *self.cached_release.write().await = Some(release.clone());
        *self.active_manifest.write().await = verified_manifest.clone();

        self.update_session_ctx(|ctx| {
            ctx.target_version = Some(candidate_version.clone());
            ctx.channel = candidate_channel;
            ctx.mandatory = eligibility.is_mandatory();
            ctx.signed_manifest_json = raw_manifest_json;
            if let Some(ref vm) = verified_manifest {
                ctx.selected_asset_filename = Some(vm.payload().asset_filename.clone());
                ctx.selected_asset_size = Some(vm.payload().asset_size);
            } else if let Some(ref asset) = release.selected_asset {
                ctx.selected_asset_filename = sanitize_asset_filename(&asset.name).ok();
                ctx.selected_asset_size = Some(asset.size);
            }
            ctx.updated_at = now;
        })
        .await;

        let final_state = match &eligibility {
            UpdateEligibility::Available { mandatory } => {
                self.transition_to(UpdateState::UpdateAvailable).await?;
                self.emit(
                    Some(session_id.clone()),
                    UpdateState::UpdateAvailable,
                    OrchestratorEvent::UpdateCheckCompleted {
                        provider_id: provider_id.to_owned(),
                        update_available: true,
                        from_cache: false,
                    },
                );
                self.emit(
                    Some(session_id.clone()),
                    UpdateState::UpdateAvailable,
                    OrchestratorEvent::UpdateAvailable {
                        version: candidate_version,
                        channel: candidate_channel,
                        mandatory: *mandatory,
                        release_notes: candidate_notes,
                        manifest_verified: verified_manifest.is_some(),
                    },
                );
                UpdateState::UpdateAvailable
            }
            other => {
                self.transition_to(UpdateState::UpToDate).await?;
                self.emit(
                    Some(session_id.clone()),
                    UpdateState::UpToDate,
                    OrchestratorEvent::UpdateCheckCompleted {
                        provider_id: provider_id.to_owned(),
                        update_available: false,
                        from_cache: false,
                    },
                );
                self.emit(
                    Some(session_id.clone()),
                    UpdateState::UpToDate,
                    OrchestratorEvent::NoUpdateAvailable {
                        installed_version: self.installed_version.clone(),
                        checked_version: Some(candidate_version),
                        reason: eligibility_reason(other).to_owned(),
                    },
                );
                UpdateState::UpToDate
            }
        };

        self.persist_current_session(now).await?;
        Ok(OrchestratedCheckOutcome {
            session_id: session_id.clone(),
            release: Some(release),
            verified_manifest,
            eligibility,
            from_cache: false,
            state: final_state,
        })
    }

    /// Evaluates a raw signed manifest JSON document directly (offline/push path).
    pub async fn check_with_manifest(
        &self,
        raw_manifest_json: &[u8],
        now: DateTime<Utc>,
    ) -> Result<OrchestratedCheckOutcome> {
        let policy = self.policy.read().await.clone();
        let (session_id, cancel) = self.acquire_operation("check_manifest").await?;

        let res = async {
            self.prepare_fresh_session(session_id.clone(), policy.channel, now)
                .await;
            self.transition_to(UpdateState::Checking).await?;
            self.emit(
                Some(session_id.clone()),
                UpdateState::Checking,
                OrchestratorEvent::UpdateCheckStarted {
                    provider_id: "manifest".to_owned(),
                    channel: policy.channel,
                },
            );

            if cancel.is_cancelled() {
                return self.handle_cancelled(&session_id, None, now).await;
            }

            let verified = match self
                .verify_manifest_candidate(raw_manifest_json, &policy, now)
                .await
            {
                Ok(v) => v,
                Err(err) => {
                    self.fail_and_persist(&session_id, &err, now).await;
                    return Err(err);
                }
            };

            let payload = verified.payload();
            self.emit(
                Some(session_id.clone()),
                UpdateState::Checking,
                OrchestratorEvent::ManifestVerified {
                    version: payload.version.clone(),
                    channel: payload.channel,
                    manifest_sequence: payload.sequence,
                    key_id: payload.key_id.clone(),
                    asset_filename: payload.asset_filename.clone(),
                    asset_size: payload.asset_size,
                },
            );

            let eligibility = policy.evaluate_eligibility(
                &self.installed_version,
                &payload.version,
                payload.channel.allows_prerelease(),
                payload.min_supported_version.as_ref(),
                now,
            );

            if matches!(eligibility, UpdateEligibility::RejectedDowngrade) {
                let err = UpdaterError::DowngradeRejected {
                    current: self.installed_version.to_string(),
                    candidate: payload.version.to_string(),
                };
                self.fail_and_persist(&session_id, &err, now).await;
                return Err(err);
            }

            self.anti_replay.write().await.record(&verified);
            *self.active_manifest.write().await = Some(verified.clone());
            self.update_session_ctx(|ctx| {
                ctx.target_version = Some(payload.version.clone());
                ctx.channel = payload.channel;
                ctx.mandatory = eligibility.is_mandatory();
                ctx.selected_asset_filename = Some(payload.asset_filename.clone());
                ctx.selected_asset_size = Some(payload.asset_size);
                ctx.signed_manifest_json = std::str::from_utf8(raw_manifest_json)
                    .ok()
                    .map(str::to_owned);
                ctx.updated_at = now;
            })
            .await;

            let final_state = match &eligibility {
                UpdateEligibility::Available { mandatory } => {
                    self.transition_to(UpdateState::UpdateAvailable).await?;
                    self.emit(
                        Some(session_id.clone()),
                        UpdateState::UpdateAvailable,
                        OrchestratorEvent::UpdateCheckCompleted {
                            provider_id: "manifest".to_owned(),
                            update_available: true,
                            from_cache: false,
                        },
                    );
                    self.emit(
                        Some(session_id.clone()),
                        UpdateState::UpdateAvailable,
                        OrchestratorEvent::UpdateAvailable {
                            version: payload.version.clone(),
                            channel: payload.channel,
                            mandatory: *mandatory,
                            release_notes: payload.release_notes.clone(),
                            manifest_verified: true,
                        },
                    );
                    UpdateState::UpdateAvailable
                }
                other => {
                    self.transition_to(UpdateState::UpToDate).await?;
                    self.emit(
                        Some(session_id.clone()),
                        UpdateState::UpToDate,
                        OrchestratorEvent::UpdateCheckCompleted {
                            provider_id: "manifest".to_owned(),
                            update_available: false,
                            from_cache: false,
                        },
                    );
                    self.emit(
                        Some(session_id.clone()),
                        UpdateState::UpToDate,
                        OrchestratorEvent::NoUpdateAvailable {
                            installed_version: self.installed_version.clone(),
                            checked_version: Some(payload.version.clone()),
                            reason: eligibility_reason(other).to_owned(),
                        },
                    );
                    UpdateState::UpToDate
                }
            };

            self.persist_current_session(now).await?;
            Ok(OrchestratedCheckOutcome {
                session_id: session_id.clone(),
                release: None,
                verified_manifest: Some(verified),
                eligibility,
                from_cache: false,
                state: final_state,
            })
        }
        .await;

        self.release_operation(&session_id).await;
        res
    }

    /// Starts downloading, verifying, and staging the currently available [`VerifiedManifest`]
    /// for OS-authorized platform installation handoff.
    ///
    /// Transitions: `UpdateAvailable|DownloadPaused|Failed|Cancelled -> Downloading -> Verifying -> Verified -> ReadyForInstallation`.
    pub async fn start_update(&self) -> Result<VerifiedUpdateArtifact> {
        let manifest = self.active_manifest.read().await.clone().ok_or_else(|| {
            UpdaterError::PreconditionFailed(
                "no verified manifest available; run check_for_updates first".to_owned(),
            )
        })?;
        self.download_and_stage_manifest(&manifest, false).await
    }

    /// Runs the full end-to-end workflow: check -> verify manifest -> download -> verify digest -> ready.
    ///
    /// Returns `Ok(None)` when no eligible update is available (`UpToDate`), or
    /// `Ok(Some(artifact))` when the update reaches [`UpdateState::ReadyForInstallation`].
    pub async fn run_update(&self) -> Result<Option<VerifiedUpdateArtifact>> {
        let outcome = self.check_for_updates().await?;
        if !outcome.eligibility.is_available() {
            return Ok(None);
        }
        let manifest = outcome.verified_manifest.ok_or_else(|| {
            UpdaterError::InvalidManifest(
                "cannot download update without a verified signed manifest".to_owned(),
            )
        })?;
        let artifact = self.download_and_stage_manifest(&manifest, false).await?;
        Ok(Some(artifact))
    }

    /// Pauses an active download while preserving partial data and session metadata for resume.
    pub async fn pause_download(&self) -> Result<()> {
        let (has_active, cancel_opt, dl_id_opt) = {
            let guard = self.active_op.lock().await;
            match guard.as_ref() {
                Some(op) if op.kind == "download" => {
                    (true, Some(op.cancel.clone()), op.download_id.clone())
                }
                _ => (false, None, None),
            }
        };

        if let Some(cancel) = cancel_opt {
            cancel.pause();
        }
        if let Some(dl_id) = dl_id_opt {
            self.downloader.pause(&dl_id).await;
        }

        let session_id = self.active_session_id().await;
        if !has_active || self.state().await != UpdateState::DownloadPaused {
            let state = self.state().await;
            if state.can_transition_to(UpdateState::DownloadPaused) {
                self.transition_to(UpdateState::DownloadPaused).await?;
                self.emit(
                    session_id.clone(),
                    UpdateState::DownloadPaused,
                    OrchestratorEvent::DownloadPaused {
                        download_id: self
                            .session_ctx
                            .read()
                            .await
                            .as_ref()
                            .and_then(|c| c.download_id.clone()),
                        bytes_downloaded: None,
                    },
                );
                let now = Utc::now();
                self.update_session_ctx(|ctx| {
                    ctx.download_status = Some(crate::download::DownloadStatus::Paused);
                    ctx.updated_at = now;
                })
                .await;
                self.persist_current_session(now).await?;
            } else if !has_active {
                return Err(UpdaterError::InvalidStateTransition {
                    from: state.to_string(),
                    to: UpdateState::DownloadPaused.to_string(),
                });
            }
        }
        Ok(())
    }

    /// Resumes a paused or interrupted update session from persisted partial data.
    pub async fn resume_download(&self) -> Result<VerifiedUpdateArtifact> {
        let manifest = self.active_manifest.read().await.clone().ok_or_else(|| {
            UpdaterError::PreconditionFailed("no verified manifest available to resume".to_owned())
        })?;
        self.download_and_stage_manifest(&manifest, true).await
    }

    /// Cancels the active operation or current non-terminal session.
    ///
    /// Returns `true` if an in-flight operation was signalled to cancel.
    pub async fn cancel_session(&self, reason: Option<String>) -> Result<bool> {
        let (signalled, dl_id_opt) = {
            let guard = self.active_op.lock().await;
            if let Some(op) = guard.as_ref() {
                op.cancel.cancel();
                (true, op.download_id.clone())
            } else {
                (false, None)
            }
        };
        if let Some(dl_id) = dl_id_opt {
            self.downloader.cancel(&dl_id).await;
        }

        let now = Utc::now();
        let session_id = self.active_session_id().await;
        if !signalled {
            let current = self.state().await;
            if current.can_transition_to(UpdateState::Cancelled) {
                self.transition_to(UpdateState::Cancelled).await?;
                self.emit(
                    session_id,
                    UpdateState::Cancelled,
                    OrchestratorEvent::UpdateCancelled {
                        stage: current,
                        reason,
                    },
                );
                self.persist_current_session(now).await?;
            }
        }
        Ok(signalled)
    }

    /// Called by the host platform adapter once it begins an OS-authorized installation flow.
    pub async fn mark_installation_pending(&self, session_id: &SessionId) -> Result<()> {
        self.ensure_session_matches(session_id).await?;
        let now = Utc::now();
        self.transition_to(UpdateState::InstallationPending).await?;
        self.persist_current_session(now).await?;
        Ok(())
    }

    /// Called by the host platform adapter once OS-authorized installation succeeds.
    pub async fn mark_installation_completed(&self, session_id: &SessionId) -> Result<()> {
        self.ensure_session_matches(session_id).await?;
        let now = Utc::now();
        self.transition_to(UpdateState::Completed).await?;
        self.persist_current_session(now).await?;
        Ok(())
    }

    /// Called by the host platform adapter if OS-authorized installation fails.
    pub async fn mark_installation_failed(
        &self,
        session_id: &SessionId,
        reason: impl Into<String>,
    ) -> Result<()> {
        self.ensure_session_matches(session_id).await?;
        let now = Utc::now();
        let safe_reason = sanitize_diagnostic_text(&reason.into(), 256);
        let err = UpdaterError::PreconditionFailed(safe_reason);
        self.fail_and_persist(session_id, &err, now).await;
        Ok(())
    }

    /// Recovers persisted sessions from [`SessionStore`], re-validating manifests and
    /// artifact integrity before restoring any state.
    ///
    /// Persisted `Verified`, `ReadyForInstallation`, or `InstallationPending` states
    /// are **never** trusted without re-verifying both the signed manifest and on-disk SHA-256.
    pub async fn recover_sessions(&self, now: DateTime<Utc>) -> Result<Vec<RecoveryOutcome>> {
        let entries = self.session_store.list().await?;
        let mut outcomes = Vec::new();
        let recoverable_downloads = discover_recoverable_downloads(&self.download_dir)
            .await
            .unwrap_or_default();

        let policy = self.policy.read().await.clone();
        let mut best_restorable: Option<(
            PersistedUpdateSession,
            Option<VerifiedManifest>,
            Option<VerifiedUpdateArtifact>,
            UpdateState,
        )> = None;

        for entry in entries {
            match entry {
                LoadedSessionEntry::Corrupt { session_id, reason } => {
                    let _ = self.session_store.delete(&session_id).await;
                    outcomes.push(RecoveryOutcome {
                        session_id,
                        restored_state: UpdateState::Idle,
                        verified_artifact: None,
                        discarded: true,
                        reason: format!("corrupt session removed: {reason}"),
                    });
                }
                LoadedSessionEntry::Valid(boxed_session) => {
                    let session = *boxed_session;
                    if let Err(err) = session.validate(&self.app_id) {
                        let _ = self.session_store.delete(&session.session_id).await;
                        outcomes.push(RecoveryOutcome {
                            session_id: session.session_id,
                            restored_state: UpdateState::Idle,
                            verified_artifact: None,
                            discarded: true,
                            reason: format!("invalid session removed: {err}"),
                        });
                        continue;
                    }
                    if session.is_expired(now) {
                        let _ = self.session_store.delete(&session.session_id).await;
                        outcomes.push(RecoveryOutcome {
                            session_id: session.session_id,
                            restored_state: UpdateState::Idle,
                            verified_artifact: None,
                            discarded: true,
                            reason: "session expired".to_owned(),
                        });
                        continue;
                    }

                    // Re-verify manifest against the highest watermark between orchestrator
                    // state and session state so stale/tampered session watermarks cannot
                    // bypass anti-replay protection.
                    let current_watermark = self.anti_replay.read().await.clone();
                    let effective_anti_replay =
                        match merge_anti_replay(&current_watermark, &session.anti_replay) {
                            Ok(merged) => merged,
                            Err(err) => {
                                let _ = self.session_store.delete(&session.session_id).await;
                                outcomes.push(RecoveryOutcome {
                                    session_id: session.session_id,
                                    restored_state: UpdateState::Failed,
                                    verified_artifact: None,
                                    discarded: true,
                                    reason: format!("anti-replay watermark conflict: {err}"),
                                });
                                continue;
                            }
                        };

                    let re_verified_manifest = match session.signed_manifest_json.as_deref() {
                        Some(raw_json) => {
                            let keys = self.trusted_keys.read().await;
                            let expectation = ManifestExpectation {
                                app_id: &self.app_id,
                                installed_version: &self.installed_version,
                                target: &self.target,
                                policy: &policy,
                            };
                            match verify_manifest_json(
                                raw_json.as_bytes(),
                                &keys,
                                &expectation,
                                &effective_anti_replay,
                                &self.url_policy,
                                now,
                            ) {
                                Ok(vm) => Some(vm),
                                Err(err) => {
                                    let _ = self.session_store.delete(&session.session_id).await;
                                    outcomes.push(RecoveryOutcome {
                                        session_id: session.session_id,
                                        restored_state: UpdateState::Failed,
                                        verified_artifact: None,
                                        discarded: true,
                                        reason: format!("manifest re-verification failed: {err}"),
                                    });
                                    continue;
                                }
                            }
                        }
                        None => None,
                    };

                    match session.state {
                        UpdateState::Verified
                        | UpdateState::ReadyForInstallation
                        | UpdateState::InstallationPending => {
                            let (Some(vm), Some(record)) =
                                (&re_verified_manifest, &session.verified_artifact)
                            else {
                                let _ = self.session_store.delete(&session.session_id).await;
                                outcomes.push(RecoveryOutcome {
                                    session_id: session.session_id,
                                    restored_state: UpdateState::Failed,
                                    verified_artifact: None,
                                    discarded: true,
                                    reason:
                                        "missing manifest or artifact metadata for verified session"
                                            .to_owned(),
                                });
                                continue;
                            };

                            if record.filename != vm.payload().asset_filename
                                || record.sha256 != vm.payload().sha256
                                || record.size != vm.payload().asset_size
                            {
                                let _ = self.session_store.delete(&session.session_id).await;
                                outcomes.push(RecoveryOutcome {
                                    session_id: session.session_id,
                                    restored_state: UpdateState::Failed,
                                    verified_artifact: None,
                                    discarded: true,
                                    reason:
                                        "persisted artifact metadata does not match signed manifest"
                                            .to_owned(),
                                });
                                continue;
                            }

                            let path = self.download_dir.join(&record.filename);
                            match verify_file_integrity(
                                &path,
                                Some(vm.payload().asset_size),
                                &vm.payload().sha256,
                                Some((&self.download_dir, self.integrity_failure_policy)),
                            )
                            .await
                            {
                                Ok(_) => {
                                    let artifact = session.build_verified_artifact(
                                        vm,
                                        path,
                                        record.verified_at,
                                    );
                                    let restored_state =
                                        if session.state == UpdateState::InstallationPending {
                                            UpdateState::InstallationPending
                                        } else {
                                            UpdateState::ReadyForInstallation
                                        };
                                    outcomes.push(RecoveryOutcome {
                                        session_id: session.session_id.clone(),
                                        restored_state,
                                        verified_artifact: Some(artifact.clone()),
                                        discarded: false,
                                        reason: "manifest and on-disk artifact re-verified"
                                            .to_owned(),
                                    });
                                    consider_restorable(
                                        &mut best_restorable,
                                        session,
                                        re_verified_manifest,
                                        Some(artifact),
                                        restored_state,
                                    );
                                }
                                Err(err) => {
                                    let _ = self.session_store.delete(&session.session_id).await;
                                    outcomes.push(RecoveryOutcome {
                                        session_id: session.session_id,
                                        restored_state: UpdateState::Failed,
                                        verified_artifact: None,
                                        discarded: true,
                                        reason: format!("persisted artifact failed integrity re-verification: {err}"),
                                    });
                                }
                            }
                        }
                        UpdateState::Downloading
                        | UpdateState::DownloadPaused
                        | UpdateState::Downloaded
                        | UpdateState::Verifying => {
                            let Some(vm) = re_verified_manifest.clone() else {
                                let _ = self.session_store.delete(&session.session_id).await;
                                outcomes.push(RecoveryOutcome {
                                    session_id: session.session_id,
                                    restored_state: UpdateState::Failed,
                                    verified_artifact: None,
                                    discarded: true,
                                    reason: "interrupted session has no verifiable manifest"
                                        .to_owned(),
                                });
                                continue;
                            };
                            let has_partial = recoverable_downloads.iter().any(|r| {
                                r.metadata.filename == vm.payload().asset_filename
                                    && r.metadata.expected_sha256 == vm.payload().sha256
                            });
                            let restored_state = if has_partial {
                                UpdateState::DownloadPaused
                            } else {
                                UpdateState::UpdateAvailable
                            };
                            outcomes.push(RecoveryOutcome {
                                session_id: session.session_id.clone(),
                                restored_state,
                                verified_artifact: None,
                                discarded: false,
                                reason: if has_partial {
                                    "partial download found; restored as paused for resume"
                                        .to_owned()
                                } else {
                                    "manifest re-verified; ready to restart download".to_owned()
                                },
                            });
                            consider_restorable(
                                &mut best_restorable,
                                session,
                                Some(vm),
                                None,
                                restored_state,
                            );
                        }
                        UpdateState::UpdateAvailable => {
                            let Some(vm) = re_verified_manifest.clone() else {
                                let _ = self.session_store.delete(&session.session_id).await;
                                outcomes.push(RecoveryOutcome {
                                    session_id: session.session_id,
                                    restored_state: UpdateState::Idle,
                                    verified_artifact: None,
                                    discarded: true,
                                    reason: "update_available session lacks verifiable manifest"
                                        .to_owned(),
                                });
                                continue;
                            };
                            outcomes.push(RecoveryOutcome {
                                session_id: session.session_id.clone(),
                                restored_state: UpdateState::UpdateAvailable,
                                verified_artifact: None,
                                discarded: false,
                                reason: "available update manifest re-verified".to_owned(),
                            });
                            consider_restorable(
                                &mut best_restorable,
                                session,
                                Some(vm),
                                None,
                                UpdateState::UpdateAvailable,
                            );
                        }
                        UpdateState::Idle
                        | UpdateState::Checking
                        | UpdateState::UpToDate
                        | UpdateState::Completed
                        | UpdateState::Failed
                        | UpdateState::Cancelled => {
                            outcomes.push(RecoveryOutcome {
                                session_id: session.session_id,
                                restored_state: session.state,
                                verified_artifact: None,
                                discarded: false,
                                reason: "non-active session inspected".to_owned(),
                            });
                        }
                    }
                }
            }
        }

        if let Some((session, manifest_opt, artifact_opt, restored_state)) = best_restorable {
            if let Some(ref vm) = manifest_opt {
                self.anti_replay.write().await.record(vm);
            }
            *self.active_manifest.write().await = manifest_opt;
            *self.verified_artifact.write().await = artifact_opt;
            *self.session_ctx.write().await = Some(SessionContext {
                session_id: session.session_id,
                target_version: session.target_version,
                channel: session.channel,
                mandatory: session.mandatory,
                selected_asset_filename: session.selected_asset_filename,
                selected_asset_size: session.selected_asset_size,
                download_id: session.download_id,
                download_status: session.download_status,
                signed_manifest_json: session.signed_manifest_json,
                verified_artifact: session.verified_artifact,
                last_error: session.last_error,
                created_at: session.created_at,
                updated_at: session.updated_at,
                expires_at: session.expires_at,
            });
            self.state_machine
                .lock()
                .await
                .restore(restored_state, None);
        }

        Ok(outcomes)
    }

    /// Removes expired, abandoned, or corrupt persisted session files.
    pub async fn cleanup_expired_sessions(&self, now: DateTime<Utc>) -> Result<CleanupReport> {
        let entries = self.session_store.list().await?;
        let mut report = CleanupReport::default();

        for entry in entries {
            match entry {
                LoadedSessionEntry::Corrupt { session_id, .. } => {
                    self.session_store.delete(&session_id).await?;
                    report.corrupt_removed = report.corrupt_removed.saturating_add(1);
                }
                LoadedSessionEntry::Valid(boxed_session) => {
                    let session = *boxed_session;
                    let invalid = session.validate(&self.app_id).is_err();
                    let expired = session.is_expired(now);
                    let abandoned = matches!(
                        session.state,
                        UpdateState::Checking | UpdateState::UpToDate | UpdateState::Cancelled
                    ) && expired;
                    if invalid || expired || abandoned {
                        self.session_store.delete(&session.session_id).await?;
                        report.expired_removed = report.expired_removed.saturating_add(1);
                    }
                }
            }
        }
        Ok(report)
    }

    async fn download_and_stage_manifest(
        &self,
        manifest: &VerifiedManifest,
        is_resume: bool,
    ) -> Result<VerifiedUpdateArtifact> {
        let (op_session_id, cancel) = self.acquire_operation("download").await?;
        let session_id = self
            .active_session_id()
            .await
            .unwrap_or_else(|| op_session_id.clone());

        let res = self
            .download_and_stage_inner(&session_id, manifest, is_resume, cancel)
            .await;

        self.release_operation(&op_session_id).await;
        res
    }

    async fn download_and_stage_inner(
        &self,
        session_id: &SessionId,
        manifest: &VerifiedManifest,
        is_resume: bool,
        cancel: CancellationToken,
    ) -> Result<VerifiedUpdateArtifact> {
        let now = Utc::now();
        let payload = manifest.payload();
        if self.session_ctx.read().await.is_none() {
            self.prepare_fresh_session(session_id.clone(), payload.channel, now)
                .await;
            self.update_session_ctx(|ctx| {
                ctx.target_version = Some(payload.version.clone());
                ctx.selected_asset_filename = Some(payload.asset_filename.clone());
                ctx.selected_asset_size = Some(payload.asset_size);
            })
            .await;
        }

        let request = DownloadRequest::from_verified_manifest(manifest, self.download_dir.clone());
        let handle = match self.downloader.create_download(request).await {
            Ok(h) => h,
            Err(err) => {
                self.fail_and_persist(session_id, &err, now).await;
                return Err(err);
            }
        };

        let download_id = handle.id().clone();
        {
            let mut guard = self.active_op.lock().await;
            if let Some(ref mut op) = *guard {
                op.download_id = Some(download_id.clone());
                if op.cancel.is_paused() {
                    self.downloader.pause(&download_id).await;
                } else if op.cancel.is_cancelled() {
                    self.downloader.cancel(&download_id).await;
                }
            }
        }
        let _ = cancel;
        self.transition_to(UpdateState::Downloading).await?;
        self.update_session_ctx(|ctx| {
            ctx.download_id = Some(download_id.clone());
            ctx.download_status = Some(crate::download::DownloadStatus::Downloading);
            ctx.updated_at = now;
        })
        .await;
        self.persist_current_session(now).await?;

        if is_resume {
            let resumed_bytes = discover_recoverable_downloads(&self.download_dir)
                .await
                .unwrap_or_default()
                .into_iter()
                .find(|r| r.metadata.expected_sha256 == payload.sha256)
                .map_or(0, |r| r.bytes_on_disk);
            self.emit(
                Some(session_id.clone()),
                UpdateState::Downloading,
                OrchestratorEvent::DownloadResumed {
                    download_id: download_id.clone(),
                    resumed_from_bytes: resumed_bytes,
                },
            );
        } else {
            self.emit(
                Some(session_id.clone()),
                UpdateState::Downloading,
                OrchestratorEvent::DownloadStarted {
                    download_id: download_id.clone(),
                    asset_filename: payload.asset_filename.clone(),
                    expected_size: Some(payload.asset_size),
                    resumed: false,
                },
            );
        }

        let events = self.events.clone();
        let sid_for_cb = session_id.clone();
        let dl_result = self
            .downloader
            .start_download(&handle, move |progress| {
                events.emit(
                    Some(sid_for_cb.clone()),
                    UpdateState::Downloading,
                    OrchestratorEvent::DownloadProgress { progress },
                );
            })
            .await;

        let now = Utc::now();
        match dl_result {
            Ok(dl) => {
                self.emit(
                    Some(session_id.clone()),
                    UpdateState::Downloading,
                    OrchestratorEvent::DownloadCompleted {
                        download_id: dl.download_id.clone(),
                        size: dl.size,
                        resumed: dl.resumed,
                    },
                );

                // Explicitly transition Downloading -> Verifying and re-check full integrity.
                self.transition_to(UpdateState::Verifying).await?;
                self.emit(
                    Some(session_id.clone()),
                    UpdateState::Verifying,
                    OrchestratorEvent::VerificationStarted {
                        version: payload.version.clone(),
                        asset_filename: payload.asset_filename.clone(),
                    },
                );

                if let Err(err) = verify_file_integrity(
                    &dl.path,
                    Some(payload.asset_size),
                    &payload.sha256,
                    Some((&self.download_dir, self.integrity_failure_policy)),
                )
                .await
                {
                    self.fail_and_persist(session_id, &err, now).await;
                    return Err(err);
                }

                self.transition_to(UpdateState::Verified).await?;
                self.emit(
                    Some(session_id.clone()),
                    UpdateState::Verified,
                    OrchestratorEvent::VerificationCompleted {
                        version: payload.version.clone(),
                        asset_filename: payload.asset_filename.clone(),
                        size: dl.size,
                        sha256: dl.sha256.clone(),
                    },
                );

                let mandatory = self
                    .session_ctx
                    .read()
                    .await
                    .as_ref()
                    .is_some_and(|c| c.mandatory);

                let artifact = VerifiedUpdateArtifact {
                    session_id: session_id.clone(),
                    app_id: payload.app_id.clone(),
                    version: payload.version.clone(),
                    channel: payload.channel,
                    filename: payload.asset_filename.clone(),
                    path: dl.path.clone(),
                    size: dl.size,
                    sha256: dl.sha256.clone(),
                    manifest_sequence: payload.sequence,
                    mandatory,
                    release_notes: payload.release_notes.clone(),
                    verified_at: now,
                };

                *self.verified_artifact.write().await = Some(artifact.clone());
                self.update_session_ctx(|ctx| {
                    ctx.download_status = Some(crate::download::DownloadStatus::Verified);
                    ctx.verified_artifact = Some(PersistedArtifactRecord {
                        filename: payload.asset_filename.clone(),
                        size: dl.size,
                        sha256: dl.sha256.clone(),
                        verified_at: now,
                    });
                    ctx.last_error = None;
                    ctx.updated_at = now;
                })
                .await;

                self.transition_to(UpdateState::ReadyForInstallation)
                    .await?;
                self.emit(
                    Some(session_id.clone()),
                    UpdateState::ReadyForInstallation,
                    OrchestratorEvent::UpdateReady {
                        version: artifact.version.clone(),
                        channel: artifact.channel,
                        asset_filename: artifact.filename.clone(),
                        size: artifact.size,
                        sha256: artifact.sha256.clone(),
                        mandatory: artifact.mandatory,
                    },
                );
                self.persist_current_session(now).await?;
                Ok(artifact)
            }
            Err(UpdaterError::Paused) => {
                if self.state().await != UpdateState::DownloadPaused {
                    let _ = self.transition_to(UpdateState::DownloadPaused).await;
                }
                let bytes = self
                    .downloader
                    .progress(&download_id)
                    .await
                    .map(|p| p.bytes_downloaded);
                self.emit(
                    Some(session_id.clone()),
                    UpdateState::DownloadPaused,
                    OrchestratorEvent::DownloadPaused {
                        download_id: Some(download_id),
                        bytes_downloaded: bytes,
                    },
                );
                self.update_session_ctx(|ctx| {
                    ctx.download_status = Some(crate::download::DownloadStatus::Paused);
                    ctx.updated_at = now;
                })
                .await;
                self.persist_current_session(now).await?;
                Err(UpdaterError::Paused)
            }
            Err(UpdaterError::Cancelled) => {
                let prev = self.state().await;
                if prev.can_transition_to(UpdateState::Cancelled) {
                    let _ = self.transition_to(UpdateState::Cancelled).await;
                }
                self.emit(
                    Some(session_id.clone()),
                    UpdateState::Cancelled,
                    OrchestratorEvent::UpdateCancelled {
                        stage: prev,
                        reason: Some("download cancelled".to_owned()),
                    },
                );
                self.update_session_ctx(|ctx| {
                    ctx.download_status = Some(crate::download::DownloadStatus::Cancelled);
                    ctx.updated_at = now;
                })
                .await;
                self.persist_current_session(now).await?;
                Err(UpdaterError::Cancelled)
            }
            Err(err) => {
                self.update_session_ctx(|ctx| {
                    ctx.download_status = Some(crate::download::DownloadStatus::Failed);
                    ctx.updated_at = now;
                })
                .await;
                self.fail_and_persist(session_id, &err, now).await;
                Err(err)
            }
        }
    }

    async fn handle_check_fallback(
        &self,
        provider_id: &str,
        policy: &UpdatePolicy,
        behavior: NetworkFailurePolicy,
        err: UpdaterError,
        session_id: &SessionId,
        now: DateTime<Utc>,
    ) -> Result<OrchestratedCheckOutcome> {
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
            // Clear any prior verified manifest so fallback metadata cannot remain
            // paired with a stale manifest from an earlier check.
            *self.active_manifest.write().await = None;
            self.transition_to(target_state).await?;
            self.emit(
                Some(session_id.clone()),
                target_state,
                OrchestratorEvent::UpdateCheckCompleted {
                    provider_id: provider_id.to_owned(),
                    update_available: eligibility.is_available(),
                    from_cache: true,
                },
            );
            if let UpdateEligibility::Available { mandatory } = eligibility {
                self.emit(
                    Some(session_id.clone()),
                    target_state,
                    OrchestratorEvent::UpdateAvailable {
                        version: cached.version.clone(),
                        channel: if cached.is_prerelease {
                            ReleaseChannel::Prerelease
                        } else {
                            ReleaseChannel::Stable
                        },
                        mandatory,
                        release_notes: cached.release_notes.clone(),
                        manifest_verified: false,
                    },
                );
            } else {
                self.emit(
                    Some(session_id.clone()),
                    target_state,
                    OrchestratorEvent::NoUpdateAvailable {
                        installed_version: self.installed_version.clone(),
                        checked_version: Some(cached.version.clone()),
                        reason: eligibility_reason(&eligibility).to_owned(),
                    },
                );
            }
            self.persist_current_session(now).await?;
            return Ok(OrchestratedCheckOutcome {
                session_id: session_id.clone(),
                release: Some(cached),
                verified_manifest: None,
                eligibility,
                from_cache: true,
                state: target_state,
            });
        }
        self.fail_and_persist(session_id, &err, now).await;
        Err(err)
    }

    async fn handle_cancelled(
        &self,
        session_id: &SessionId,
        reason: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<OrchestratedCheckOutcome> {
        let prev = self.state().await;
        if prev.can_transition_to(UpdateState::Cancelled) {
            let _ = self.transition_to(UpdateState::Cancelled).await;
        }
        self.emit(
            Some(session_id.clone()),
            UpdateState::Cancelled,
            OrchestratorEvent::UpdateCancelled {
                stage: prev,
                reason,
            },
        );
        self.persist_current_session(now).await?;
        Err(UpdaterError::Cancelled)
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

    async fn acquire_operation(
        &self,
        kind: &'static str,
    ) -> Result<(SessionId, CancellationToken)> {
        let mut guard = self.active_op.lock().await;
        if let Some(ref existing) = *guard {
            return Err(UpdaterError::OperationInProgress(format!(
                "{} operation is already running (session {})",
                existing.kind, existing.session_id
            )));
        }
        let seq = self.session_counter.fetch_add(1, Ordering::SeqCst) + 1;
        let session_id = SessionId::generate(&self.app_id, seq);
        let cancel = CancellationToken::new();
        *guard = Some(ActiveOperation {
            session_id: session_id.clone(),
            kind,
            cancel: cancel.clone(),
            download_id: None,
        });
        Ok((session_id, cancel))
    }

    async fn release_operation(&self, session_id: &SessionId) {
        let mut guard = self.active_op.lock().await;
        if guard
            .as_ref()
            .is_some_and(|op| &op.session_id == session_id)
        {
            *guard = None;
        }
    }

    async fn ensure_session_matches(&self, expected: &SessionId) -> Result<()> {
        let actual = self.active_session_id().await;
        match actual {
            Some(ref id) if id == expected => Ok(()),
            Some(id) => Err(UpdaterError::PreconditionFailed(format!(
                "active session '{id}' does not match requested '{expected}'"
            ))),
            None => Err(UpdaterError::PreconditionFailed(
                "no active update session".to_owned(),
            )),
        }
    }

    async fn prepare_fresh_session(
        &self,
        session_id: SessionId,
        channel: ReleaseChannel,
        now: DateTime<Utc>,
    ) {
        let ttl = chrono::Duration::from_std(self.session_ttl)
            .unwrap_or_else(|_| chrono::Duration::days(7));
        let expires_at = now
            .checked_add_signed(ttl)
            .unwrap_or_else(|| now + chrono::Duration::days(7));
        *self.verified_artifact.write().await = None;
        *self.session_ctx.write().await = Some(SessionContext {
            session_id,
            target_version: None,
            channel,
            mandatory: false,
            selected_asset_filename: None,
            selected_asset_size: None,
            download_id: None,
            download_status: None,
            signed_manifest_json: None,
            verified_artifact: None,
            last_error: None,
            created_at: now,
            updated_at: now,
            expires_at,
        });
    }

    async fn update_session_ctx<F>(&self, f: F)
    where
        F: FnOnce(&mut SessionContext),
    {
        if let Some(ref mut ctx) = *self.session_ctx.write().await {
            f(ctx);
        }
    }

    async fn persist_current_session(&self, now: DateTime<Utc>) -> Result<()> {
        let state = self.state().await;
        let anti_replay = self.anti_replay.read().await.clone();
        let snapshot = {
            let mut guard = self.session_ctx.write().await;
            let Some(ref mut ctx) = *guard else {
                return Ok(());
            };
            ctx.updated_at = now;
            PersistedUpdateSession {
                schema_version: SESSION_SCHEMA_VERSION,
                session_id: ctx.session_id.clone(),
                app_id: self.app_id.clone(),
                target: self.target.clone(),
                target_version: ctx.target_version.clone(),
                channel: ctx.channel,
                mandatory: ctx.mandatory,
                selected_asset_filename: ctx.selected_asset_filename.clone(),
                selected_asset_size: ctx.selected_asset_size,
                download_id: ctx.download_id.clone(),
                download_status: ctx.download_status,
                state,
                signed_manifest_json: ctx.signed_manifest_json.clone(),
                verified_artifact: ctx.verified_artifact.clone(),
                anti_replay,
                last_error: ctx.last_error.clone(),
                created_at: ctx.created_at,
                updated_at: ctx.updated_at,
                expires_at: ctx.expires_at,
            }
        };
        self.session_store.save(&snapshot).await
    }

    async fn transition_to(&self, next: UpdateState) -> Result<()> {
        self.state_machine.lock().await.transition(next)?;
        Ok(())
    }

    async fn fail_and_persist(
        &self,
        session_id: &SessionId,
        err: &UpdaterError,
        now: DateTime<Utc>,
    ) {
        let stage = self.state().await;
        if stage == UpdateState::Checking {
            *self.active_manifest.write().await = None;
        }
        let resulting_state = {
            let mut sm = self.state_machine.lock().await;
            if sm.fail(err).is_ok() {
                UpdateState::Failed
            } else {
                sm.current()
            }
        };
        let err_record = PersistedErrorRecord {
            kind: error_kind_label(err.kind()).to_owned(),
            message: sanitize_diagnostic_text(&err.to_string(), 512),
            retryable: err.is_retryable(),
        };
        self.update_session_ctx(|ctx| {
            if stage == UpdateState::Checking {
                ctx.signed_manifest_json = None;
            }
            ctx.last_error = Some(err_record.clone());
            ctx.updated_at = now;
        })
        .await;
        self.emit(
            Some(session_id.clone()),
            resulting_state,
            OrchestratorEvent::UpdateFailed {
                kind: err_record.kind,
                message: err_record.message,
                retryable: err_record.retryable,
                stage,
            },
        );
        let _ = self.persist_current_session(now).await;
    }

    fn emit(&self, session_id: Option<SessionId>, state: UpdateState, event: OrchestratorEvent) {
        self.events.emit(session_id, state, event);
    }
}

fn eligibility_reason(e: &UpdateEligibility) -> &'static str {
    match e {
        UpdateEligibility::Available { .. } => "available",
        UpdateEligibility::UpToDate => "up_to_date",
        UpdateEligibility::RejectedDowngrade => "downgrade_rejected",
        UpdateEligibility::IneligibleChannel => "ineligible_channel",
        UpdateEligibility::Skipped => "skipped",
        UpdateEligibility::Snoozed { .. } => "snoozed",
        UpdateEligibility::Muted => "muted",
    }
}

fn merge_anti_replay(
    current: &AntiReplayState,
    persisted: &AntiReplayState,
) -> Result<AntiReplayState> {
    if current.last_verified_sequence > persisted.last_verified_sequence {
        return Ok(current.clone());
    }
    if persisted.last_verified_sequence > current.last_verified_sequence {
        return Ok(persisted.clone());
    }
    // Sequences are equal. If non-zero, metadata must agree (fail closed on conflict).
    if current.last_verified_sequence > 0 {
        let ver_conflict = current.last_verified_version.is_some()
            && persisted.last_verified_version.is_some()
            && current.last_verified_version != persisted.last_verified_version;
        let hash_conflict = current.last_verified_sha256.is_some()
            && persisted.last_verified_sha256.is_some()
            && current.last_verified_sha256 != persisted.last_verified_sha256;
        if ver_conflict || hash_conflict {
            return Err(UpdaterError::ReplayDetected(format!(
                "sequence {} conflicts with persisted anti-replay state",
                current.last_verified_sequence
            )));
        }
        return Ok(AntiReplayState {
            last_verified_sequence: current.last_verified_sequence,
            last_verified_version: current
                .last_verified_version
                .clone()
                .or_else(|| persisted.last_verified_version.clone()),
            last_verified_sha256: current
                .last_verified_sha256
                .clone()
                .or_else(|| persisted.last_verified_sha256.clone()),
        });
    }
    Ok(current.clone())
}

fn restorable_rank(
    session: &PersistedUpdateSession,
    manifest: Option<&VerifiedManifest>,
    state: UpdateState,
) -> (u8, u64, DateTime<Utc>, String) {
    let priority = match state {
        UpdateState::InstallationPending => 4,
        UpdateState::ReadyForInstallation => 3,
        UpdateState::DownloadPaused => 2,
        UpdateState::UpdateAvailable => 1,
        _ => 0,
    };
    let seq = manifest.map_or(0, |m| m.payload().sequence);
    (
        priority,
        seq,
        session.updated_at,
        session.session_id.as_str().to_owned(),
    )
}

type RestorableCandidate = (
    PersistedUpdateSession,
    Option<VerifiedManifest>,
    Option<VerifiedUpdateArtifact>,
    UpdateState,
);

fn consider_restorable(
    best: &mut Option<RestorableCandidate>,
    session: PersistedUpdateSession,
    manifest: Option<VerifiedManifest>,
    artifact: Option<VerifiedUpdateArtifact>,
    state: UpdateState,
) {
    let candidate_rank = restorable_rank(&session, manifest.as_ref(), state);
    let replace = match best {
        None => true,
        Some((cur_s, cur_m, _, cur_state)) => {
            candidate_rank > restorable_rank(cur_s, cur_m.as_ref(), *cur_state)
        }
    };
    if replace {
        *best = Some((session, manifest, artifact, state));
    }
}

async fn run_cancellable_timed<F, T>(
    fut: F,
    timeout: Duration,
    cancel: &CancellationToken,
    timeout_msg: &'static str,
) -> Result<T>
where
    F: std::future::Future<Output = Result<T>>,
{
    let timed = tokio::time::timeout(timeout, fut);
    tokio::pin!(timed);

    loop {
        if cancel.is_cancelled() {
            return Err(UpdaterError::Cancelled);
        }
        tokio::select! {
            res = &mut timed => {
                return match res {
                    Ok(inner) => inner,
                    Err(_) => Err(UpdaterError::Timeout(timeout_msg.to_owned())),
                };
            }
            () = tokio::time::sleep(Duration::from_millis(25)) => {}
        }
    }
}

/// Convenience helper for mapping `ErrorKind` back when logging diagnostics.
#[must_use]
pub fn is_recoverable_error_kind(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::Network | ErrorKind::Timeout | ErrorKind::RateLimit | ErrorKind::Server
    )
}
