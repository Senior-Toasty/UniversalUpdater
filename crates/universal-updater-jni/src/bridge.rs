//! Thread-safe handle registry, Tokio runtime ownership, bounded event buffer,
//! and host-supplied storage-space bridge for Android JNI consumers.

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use chrono::Utc;
use tokio::runtime::{Builder as RuntimeBuilder, Runtime};
use tokio::sync::RwLock;
use universal_updater_core::{
    AntiReplayState, DownloadConfig, EventEnvelope, GitHubReleasesConfig, GitHubReleasesProvider,
    Platform, PlatformTarget, ReleaseChannel, SessionId, StorageSpaceChecker, TrustedKeyStore,
    UpdateOrchestrator, UpdatePolicy, UpdaterError, UrlPolicy, Version,
};

use crate::protocol::{
    AndroidInitConfig, AvailableUpdateDto, CheckResultDto, CleanupReportDto, PolledEventsDto,
    RecoveryOutcomeDto, VerifiedArtifactDto,
};

/// Default bounded capacity for the polled native event ring buffer.
pub const DEFAULT_EVENT_BUFFER_CAPACITY: usize = 256;

/// Upper bound enforced on caller-configured event buffer/queue capacity.
pub const MAX_EVENT_BUFFER_CAPACITY: usize = 4096;

/// Upper bound enforced on caller-configured concurrent download count.
pub const MAX_CONCURRENT_DOWNLOADS_LIMIT: usize = 8;

/// Opaque handle ID handed to Kotlin as a `jlong`.
pub type InstanceHandle = i64;

/// Dynamic storage-space checker updated by Android's `StatFs` before downloads.
#[derive(Debug)]
pub struct DynamicStorageSpaceChecker {
    available_bytes: AtomicU64,
    configured: std::sync::atomic::AtomicBool,
}

impl DynamicStorageSpaceChecker {
    /// Creates a checker with an optional initial available byte count.
    #[must_use]
    pub fn new(initial: Option<u64>) -> Self {
        match initial {
            Some(bytes) => Self {
                available_bytes: AtomicU64::new(bytes),
                configured: std::sync::atomic::AtomicBool::new(true),
            },
            None => Self {
                available_bytes: AtomicU64::new(0),
                configured: std::sync::atomic::AtomicBool::new(false),
            },
        }
    }

    /// Updates the free byte count reported by Android `StatFs`.
    pub fn set_available_bytes(&self, bytes: u64) {
        self.available_bytes.store(bytes, Ordering::SeqCst);
        self.configured.store(true, Ordering::SeqCst);
    }
}

impl StorageSpaceChecker for DynamicStorageSpaceChecker {
    fn available_bytes(&self, _dir: &Path) -> universal_updater_core::Result<u64> {
        if self.configured.load(Ordering::SeqCst) {
            Ok(self.available_bytes.load(Ordering::SeqCst))
        } else {
            Ok(u64::MAX)
        }
    }
}

struct EventBuffer {
    items: VecDeque<EventEnvelope>,
    capacity: usize,
    dropped_total: u64,
}

impl EventBuffer {
    fn new(capacity: usize) -> Self {
        let clamped = capacity.clamp(1, MAX_EVENT_BUFFER_CAPACITY);
        Self {
            items: VecDeque::with_capacity(clamped.min(DEFAULT_EVENT_BUFFER_CAPACITY)),
            capacity: clamped,
            dropped_total: 0,
        }
    }

    fn push(&mut self, env: EventEnvelope) {
        if self.items.len() >= self.capacity {
            let _ = self.items.pop_front();
            self.dropped_total = self.dropped_total.saturating_add(1);
        }
        self.items.push_back(env);
    }

    fn poll(&self, after_sequence: u64, max_events: usize) -> PolledEventsDto {
        if self
            .items
            .back()
            .is_none_or(|env| env.sequence <= after_sequence)
        {
            return PolledEventsDto {
                next_sequence: after_sequence,
                dropped_count: self.dropped_total,
                events: Vec::new(),
            };
        }
        let limit = max_events.clamp(1, 256);
        let mut events = Vec::with_capacity(limit.min(self.items.len()));
        let mut next_sequence = after_sequence;
        for env in &self.items {
            if env.sequence > after_sequence {
                next_sequence = env.sequence;
                events.push(env.clone());
                if events.len() >= limit {
                    break;
                }
            }
        }
        PolledEventsDto {
            next_sequence,
            dropped_count: self.dropped_total,
            events,
        }
    }
}

/// Live native updater instance backed by `UpdateOrchestrator` and a dedicated Tokio runtime.
pub struct NativeUpdaterInstance {
    runtime: Runtime,
    orchestrator: Arc<UpdateOrchestrator>,
    space_checker: Arc<DynamicStorageSpaceChecker>,
    event_buffer: Arc<Mutex<EventBuffer>>,
    last_available: RwLock<Option<AvailableUpdateDto>>,
    collector_abort: tokio::task::AbortHandle,
}

impl Drop for NativeUpdaterInstance {
    fn drop(&mut self) {
        self.collector_abort.abort();
    }
}

impl NativeUpdaterInstance {
    /// Validates `config`, constructs the underlying `UpdateOrchestrator`, and
    /// spawns the bounded event collector task inside a dedicated Tokio runtime.
    pub fn new(config: AndroidInitConfig) -> universal_updater_core::Result<Self> {
        let installed = Version::parse(&config.installed_version)?;
        let arch = config.parsed_architecture();
        let target = PlatformTarget::new(config.platform.unwrap_or(Platform::Android), arch);

        let mut trusted_keys = TrustedKeyStore::new();
        for entry in &config.trusted_keys {
            trusted_keys.add_key_hex(&entry.key_id, &entry.public_key_hex)?;
        }

        let mut policy = UpdatePolicy {
            channel: config.channel,
            allow_downgrade: config.allow_downgrade,
            require_signed_manifest: config.require_signed_manifest,
            ..UpdatePolicy::default()
        };
        if let Some(ref min_ver) = config.min_supported_version {
            policy.min_supported_version = Some(Version::parse(min_ver)?);
        }
        if let Some(max_asset) = config.max_asset_size {
            policy.max_asset_size = max_asset;
        }
        policy.validate()?;

        let url_policy = build_url_policy(config.allow_loopback_http_for_tests);
        let dl_config = DownloadConfig {
            url_policy: url_policy.clone(),
            max_asset_size: policy.max_asset_size,
            max_concurrent_downloads: config
                .max_concurrent_downloads
                .unwrap_or(2)
                .clamp(1, MAX_CONCURRENT_DOWNLOADS_LIMIT),
            request_timeout: policy.request_timeout,
            read_timeout: policy.download_read_timeout,
            retry_policy: policy.retry_policy.clone(),
            ..DownloadConfig::default()
        };

        let space_checker = Arc::new(DynamicStorageSpaceChecker::new(
            config.available_storage_bytes,
        ));
        let capacity = config
            .event_queue_capacity
            .unwrap_or(DEFAULT_EVENT_BUFFER_CAPACITY)
            .clamp(1, MAX_EVENT_BUFFER_CAPACITY);

        let mut builder =
            UpdateOrchestrator::builder(&config.app_id, installed, target, &config.download_dir)
                .with_trusted_keys(trusted_keys)
                .with_policy(policy)
                .with_url_policy(url_policy.clone())
                .with_download_config(dl_config)
                .with_storage_checker(space_checker.clone())
                .with_event_queue_capacity(capacity)
                .with_offline(config.is_offline);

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
            let provider = GitHubReleasesProvider::new(gh_cfg)?.with_id(gh.id);
            builder = builder.with_provider(Arc::new(provider));
        }

        let orchestrator = Arc::new(builder.build()?);
        let runtime = RuntimeBuilder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("uu-jni-rt")
            .build()
            .map_err(|e| UpdaterError::InvalidConfig(format!("failed to start runtime: {e}")))?;

        let event_buffer = Arc::new(Mutex::new(EventBuffer::new(capacity)));
        let mut sub = orchestrator.subscribe();
        let buffer_clone = event_buffer.clone();
        let collector_handle = runtime.spawn(async move {
            while let Some(env) = sub.recv().await {
                if let Ok(mut guard) = buffer_clone.lock() {
                    guard.push(env);
                }
            }
        });

        Ok(Self {
            runtime,
            orchestrator,
            space_checker,
            event_buffer,
            last_available: RwLock::new(None),
            collector_abort: collector_handle.abort_handle(),
        })
    }

    /// Updates free storage bytes reported by Android `StatFs`.
    pub fn update_available_storage(&self, bytes: u64) {
        self.space_checker.set_available_bytes(bytes);
    }

    /// Sets the offline hint from Android connectivity monitoring.
    pub fn set_offline(&self, offline: bool) {
        self.runtime
            .block_on(self.orchestrator.set_offline(offline));
    }

    /// Updates the release channel (`stable` or `prerelease`).
    pub fn set_channel(&self, channel: ReleaseChannel) {
        self.runtime
            .block_on(self.orchestrator.set_channel(channel));
    }

    /// Checks the configured default provider for updates.
    pub fn check_for_updates(&self) -> universal_updater_core::Result<CheckResultDto> {
        self.runtime.block_on(async {
            let outcome = self.orchestrator.check_for_updates().await?;
            let available = AvailableUpdateDto::from_outcome(&outcome);
            *self.last_available.write().await = available.clone();
            Ok(CheckResultDto {
                session_id: outcome.session_id.to_string(),
                state: outcome.state,
                update_available: outcome.eligibility.is_available(),
                from_cache: outcome.from_cache,
                available_update: available,
            })
        })
    }

    /// Evaluates a raw signed manifest JSON document directly.
    pub fn check_with_manifest(
        &self,
        raw_manifest_json: &[u8],
    ) -> universal_updater_core::Result<CheckResultDto> {
        self.runtime.block_on(async {
            let outcome = self
                .orchestrator
                .check_with_manifest(raw_manifest_json, Utc::now())
                .await?;
            let available = AvailableUpdateDto::from_outcome(&outcome);
            *self.last_available.write().await = available.clone();
            Ok(CheckResultDto {
                session_id: outcome.session_id.to_string(),
                state: outcome.state,
                update_available: outcome.eligibility.is_available(),
                from_cache: outcome.from_cache,
                available_update: available,
            })
        })
    }

    /// Downloads, verifies, and stages the available verified update artifact.
    pub fn start_update(&self) -> universal_updater_core::Result<VerifiedArtifactDto> {
        self.runtime.block_on(async {
            let artifact = self.orchestrator.start_update().await?;
            Ok(VerifiedArtifactDto::from(artifact))
        })
    }

    /// Pauses an active download while preserving partial data for resume.
    pub fn pause_download(&self) -> universal_updater_core::Result<()> {
        self.runtime.block_on(self.orchestrator.pause_download())
    }

    /// Resumes a paused or interrupted verified update download.
    pub fn resume_download(&self) -> universal_updater_core::Result<VerifiedArtifactDto> {
        self.runtime.block_on(async {
            let artifact = self.orchestrator.resume_download().await?;
            Ok(VerifiedArtifactDto::from(artifact))
        })
    }

    /// Cancels the active operation or current non-terminal session.
    pub fn cancel_session(&self, reason: Option<String>) -> universal_updater_core::Result<bool> {
        self.runtime
            .block_on(self.orchestrator.cancel_session(reason))
    }

    /// Marks the verified artifact as handed off to Android `PackageInstaller`.
    pub fn mark_installation_pending(
        &self,
        session_id: &str,
    ) -> universal_updater_core::Result<()> {
        self.runtime.block_on(
            self.orchestrator
                .mark_installation_pending(&SessionId::new(session_id)),
        )
    }

    /// Marks OS-authorized installation as completed.
    pub fn mark_installation_completed(
        &self,
        session_id: &str,
    ) -> universal_updater_core::Result<()> {
        self.runtime.block_on(
            self.orchestrator
                .mark_installation_completed(&SessionId::new(session_id)),
        )
    }

    /// Marks OS-authorized installation as failed or user-cancelled.
    pub fn mark_installation_failed(
        &self,
        session_id: &str,
        reason: &str,
    ) -> universal_updater_core::Result<()> {
        self.runtime.block_on(
            self.orchestrator
                .mark_installation_failed(&SessionId::new(session_id), reason),
        )
    }

    /// Recovers persisted sessions after process death or restart.
    pub fn recover_sessions(&self) -> universal_updater_core::Result<Vec<RecoveryOutcomeDto>> {
        self.runtime.block_on(async {
            let outcomes = self.orchestrator.recover_sessions(Utc::now()).await?;
            Ok(outcomes.into_iter().map(RecoveryOutcomeDto::from).collect())
        })
    }

    /// Removes expired, abandoned, or corrupt persisted session entries.
    pub fn cleanup_expired_sessions(&self) -> universal_updater_core::Result<CleanupReportDto> {
        self.runtime.block_on(async {
            let report = self
                .orchestrator
                .cleanup_expired_sessions(Utc::now())
                .await?;
            Ok(CleanupReportDto::from(report))
        })
    }

    /// Returns the current state machine state label.
    #[must_use]
    pub fn current_state(&self) -> String {
        self.runtime
            .block_on(self.orchestrator.state())
            .as_str()
            .to_owned()
    }

    /// Returns the most recently detected available update DTO, if any.
    #[must_use]
    pub fn available_update(&self) -> Option<AvailableUpdateDto> {
        self.runtime
            .block_on(async { self.last_available.read().await.clone() })
    }

    /// Returns the verified artifact DTO ready for Android install handoff, if any.
    #[must_use]
    pub fn verified_artifact(&self) -> Option<VerifiedArtifactDto> {
        self.runtime.block_on(async {
            self.orchestrator
                .verified_artifact()
                .await
                .map(VerifiedArtifactDto::from)
        })
    }

    /// Exports the current [`AntiReplayState`] for host-side secure persistence.
    #[must_use]
    pub fn export_anti_replay_state(&self) -> AntiReplayState {
        self.runtime
            .block_on(self.orchestrator.export_anti_replay_state())
    }

    /// Polls ordered event envelopes strictly newer than `after_sequence`.
    #[must_use]
    pub fn poll_events(&self, after_sequence: u64, max_events: usize) -> PolledEventsDto {
        match self.event_buffer.lock() {
            Ok(guard) => guard.poll(after_sequence, max_events),
            Err(_) => PolledEventsDto {
                next_sequence: after_sequence,
                dropped_count: 0,
                events: Vec::new(),
            },
        }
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

/// Thread-safe registry mapping opaque `jlong` handles to live [`NativeUpdaterInstance`]s.
pub struct BridgeRegistry {
    next_handle: AtomicI64,
    instances: Mutex<BTreeMap<InstanceHandle, Arc<NativeUpdaterInstance>>>,
}

impl Default for BridgeRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl BridgeRegistry {
    /// Creates an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self {
            next_handle: AtomicI64::new(1),
            instances: Mutex::new(BTreeMap::new()),
        }
    }

    /// Inserts a new instance and returns its unique positive handle.
    pub fn insert(&self, instance: NativeUpdaterInstance) -> InstanceHandle {
        let handle = self.next_handle.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut guard) = self.instances.lock() {
            guard.insert(handle, Arc::new(instance));
        }
        handle
    }

    /// Looks up a live instance handle safely.
    #[must_use]
    pub fn get(&self, handle: InstanceHandle) -> Option<Arc<NativeUpdaterInstance>> {
        self.instances.lock().ok()?.get(&handle).cloned()
    }

    /// Removes and drops an instance handle, aborting its background event collector.
    pub fn remove(&self, handle: InstanceHandle) -> bool {
        self.instances
            .lock()
            .ok()
            .and_then(|mut guard| guard.remove(&handle))
            .is_some()
    }

    /// Returns the number of currently active handles (useful for leak tests).
    #[must_use]
    pub fn active_count(&self) -> usize {
        self.instances.lock().map_or(0, |g| g.len())
    }
}

static GLOBAL_REGISTRY: OnceLock<BridgeRegistry> = OnceLock::new();

/// Returns the process-wide [`BridgeRegistry`] singleton.
#[must_use]
pub fn global_registry() -> &'static BridgeRegistry {
    GLOBAL_REGISTRY.get_or_init(BridgeRegistry::new)
}
