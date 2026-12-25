//! Production streaming download engine with resume, retries, pause/cancel,
//! progress throttling, conflict handling, quarantine, and SHA-256 verification.
//!
//! Responsibilities are separated into four cohesive submodules:
//! - [`http`]: HTTPS URL, redirect, `Range`/`If-Range`, `Content-Range`, and HTML response validation.
//! - [`storage`]: Safe temporary files, atomic metadata persistence, conflict policies, quarantine,
//!   space checks, and restart recovery discovery.
//! - [`integrity`]: Streaming constant-time SHA-256 and size verification bound to verified manifests.
//! - [`progress`]: Structured progress snapshots, rolling speed/ETA estimation, and event throttling.

pub mod http;
pub mod integrity;
pub mod progress;
pub mod storage;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use chrono::Utc;
use reqwest::header::USER_AGENT;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufWriter};
use tokio::sync::{Notify, RwLock, Semaphore};

use crate::error::{Result, UpdaterError};
use crate::manifest::VerifiedManifest;
use crate::policy::{DEFAULT_MAX_ASSET_SIZE, RetryPolicy};
use crate::provider::{DEFAULT_USER_AGENT, classify_http_status, map_reqwest_error};
use crate::security::{UrlPolicy, encode_hex, sanitize_asset_filename, verify_sha256_hex};

pub use integrity::{verify_downloaded_asset, verify_file_integrity};
pub use progress::{DownloadId, DownloadProgress, DownloadStatus};
pub use storage::{
    DownloadMetadata, ExistingFilePolicy, IntegrityFailurePolicy, RecoverableDownload,
    StorageSpaceChecker, discover_recoverable_downloads,
};

const SIGNAL_NONE: u8 = 0;
const SIGNAL_PAUSE: u8 = 1;
const SIGNAL_CANCEL: u8 = 2;

const DEFAULT_MAX_CONCURRENT_DOWNLOADS: usize = 2;
/// Maximum number of tracked download entries retained in memory before evicting oldest terminal items.
pub const MAX_TRACKED_DOWNLOADS: usize = 256;
const DEFAULT_PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const DEFAULT_PROGRESS_MIN_BYTE_DELTA: u64 = 64 * 1024;
const IO_BUFFER_BYTES: usize = 64 * 1024;

/// Cooperative pause/cancellation handle shared between callers and an active download.
#[derive(Debug, Clone, Default)]
pub struct CancellationToken {
    inner: Arc<CancellationInner>,
}

#[derive(Debug, Default)]
struct CancellationInner {
    signal: AtomicU8,
    notify: Notify,
}

impl CancellationToken {
    /// Creates a new active (neither paused nor cancelled) token.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests pausing the download while preserving partial data for resume.
    pub fn pause(&self) {
        // Cancel takes precedence over pause if already requested.
        let _ = self.inner.signal.compare_exchange(
            SIGNAL_NONE,
            SIGNAL_PAUSE,
            Ordering::SeqCst,
            Ordering::SeqCst,
        );
        self.inner.notify.notify_waiters();
    }

    /// Requests cancellation of the download.
    pub fn cancel(&self) {
        self.inner.signal.store(SIGNAL_CANCEL, Ordering::SeqCst);
        self.inner.notify.notify_waiters();
    }

    /// Returns `true` if pause was requested (and cancellation has not overridden it).
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.inner.signal.load(Ordering::SeqCst) == SIGNAL_PAUSE
    }

    /// Returns `true` if cancellation has been requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.inner.signal.load(Ordering::SeqCst) == SIGNAL_CANCEL
    }

    /// Returns `true` if either pause or cancellation has been requested.
    #[must_use]
    pub fn is_interrupted(&self) -> bool {
        self.inner.signal.load(Ordering::SeqCst) != SIGNAL_NONE
    }

    /// Completes once either pause or cancellation is requested.
    pub async fn interrupted(&self) {
        loop {
            let notified = self.inner.notify.notified();
            if self.is_interrupted() {
                return;
            }
            notified.await;
        }
    }

    /// Completes once cancellation (or pause) is requested.
    pub async fn cancelled(&self) {
        self.interrupted().await;
    }

    fn interrupt_error(&self) -> UpdaterError {
        if self.is_paused() {
            UpdaterError::Paused
        } else {
            UpdaterError::Cancelled
        }
    }
}

/// Configuration for [`DownloadEngine`].
#[derive(Debug, Clone)]
pub struct DownloadConfig {
    /// User-Agent header sent with download requests.
    pub user_agent: String,
    /// Retry configuration with bounded attempts and exponential backoff.
    pub retry_policy: RetryPolicy,
    /// TCP/TLS connection establishment timeout.
    pub connect_timeout: Duration,
    /// Per-request header timeout.
    pub request_timeout: Duration,
    /// Maximum idle wait between received body chunks.
    pub read_timeout: Duration,
    /// Hard upper bound on downloaded bytes.
    pub max_asset_size: u64,
    /// Maximum number of concurrent active downloads (must be `>= 1`).
    pub max_concurrent_downloads: usize,
    /// Minimum time between throttled progress callbacks.
    pub progress_emit_interval: Duration,
    /// Minimum byte delta that triggers a progress callback even within `progress_emit_interval`.
    pub progress_min_byte_delta: u64,
    /// Conflict policy when the destination filename already exists.
    pub existing_file_policy: ExistingFilePolicy,
    /// Action taken when downloaded bytes fail integrity verification.
    pub integrity_failure_policy: IntegrityFailurePolicy,
    /// URL validation policy (strict HTTPS by default).
    pub url_policy: UrlPolicy,
}

impl Default for DownloadConfig {
    fn default() -> Self {
        Self {
            user_agent: DEFAULT_USER_AGENT.to_owned(),
            retry_policy: RetryPolicy::default(),
            connect_timeout: Duration::from_secs(15),
            request_timeout: Duration::from_secs(30),
            read_timeout: Duration::from_secs(60),
            max_asset_size: DEFAULT_MAX_ASSET_SIZE,
            max_concurrent_downloads: DEFAULT_MAX_CONCURRENT_DOWNLOADS,
            progress_emit_interval: DEFAULT_PROGRESS_INTERVAL,
            progress_min_byte_delta: DEFAULT_PROGRESS_MIN_BYTE_DELTA,
            existing_file_policy: ExistingFilePolicy::ReuseIfVerified,
            integrity_failure_policy: IntegrityFailurePolicy::Delete,
            url_policy: UrlPolicy::strict_https(),
        }
    }
}

/// Request describing an asset download bound to a trusted expected digest.
#[derive(Debug, Clone)]
pub struct DownloadRequest {
    /// Validated download URL.
    pub url: String,
    /// Safe single filename for the final artifact.
    pub filename: String,
    /// Directory where temporary `.part` and final files are stored.
    pub destination_dir: PathBuf,
    /// Optional exact expected size from a trusted manifest.
    pub expected_size: Option<u64>,
    /// Required lowercase hex SHA-256 digest from a **trusted signed manifest**.
    pub expected_sha256: String,
    /// When `true`, deletes partial `.part` files on cancellation (never on pause).
    pub cleanup_on_cancel: bool,
}

impl DownloadRequest {
    /// Constructs a [`DownloadRequest`] strictly from a [`VerifiedManifest`].
    #[must_use]
    pub fn from_verified_manifest(manifest: &VerifiedManifest, destination_dir: PathBuf) -> Self {
        let p = manifest.payload();
        Self {
            url: p.asset_url.clone(),
            filename: p.asset_filename.clone(),
            destination_dir,
            expected_size: Some(p.asset_size),
            expected_sha256: p.sha256.clone(),
            cleanup_on_cancel: true,
        }
    }
}

/// Validated handle returned by [`DownloadEngine::create_download`].
#[derive(Debug, Clone)]
pub struct DownloadHandle {
    id: DownloadId,
    request: DownloadRequest,
}

impl DownloadHandle {
    /// Returns the unique identifier assigned to this download.
    #[must_use]
    pub fn id(&self) -> &DownloadId {
        &self.id
    }

    /// Returns the validated [`DownloadRequest`].
    #[must_use]
    pub fn request(&self) -> &DownloadRequest {
        &self.request
    }
}

/// Successful, verified download outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadResult {
    /// Identifier of the completed download.
    pub download_id: DownloadId,
    /// Final path to the verified, non-executable artifact.
    pub path: PathBuf,
    /// Total verified byte length.
    pub size: u64,
    /// Verified lowercase hex SHA-256 digest.
    pub sha256: String,
    /// `true` if an already-present verified file was reused without redownloading.
    pub reused_existing: bool,
    /// `true` if the download resumed from a partial file.
    pub resumed: bool,
}

#[derive(Debug, Clone)]
struct TrackedDownload {
    status: DownloadStatus,
    progress: DownloadProgress,
    completed_path: Option<PathBuf>,
    token: CancellationToken,
}

/// Production streaming download subsystem with bounded concurrency, resume,
/// retries, pause/cancel, conflict/quarantine policies, and SHA-256 verification.
pub struct DownloadEngine {
    config: DownloadConfig,
    client: reqwest::Client,
    space_checker: Option<Arc<dyn StorageSpaceChecker>>,
    semaphore: Arc<Semaphore>,
    next_id: AtomicU64,
    tasks: RwLock<BTreeMap<DownloadId, TrackedDownload>>,
}

impl DownloadEngine {
    /// Creates a new [`DownloadEngine`] after validating configuration invariants.
    pub fn new(config: DownloadConfig) -> Result<Self> {
        if config.max_asset_size == 0 {
            return Err(UpdaterError::InvalidConfig(
                "max_asset_size must be greater than zero".to_owned(),
            ));
        }
        if config.max_concurrent_downloads == 0 {
            return Err(UpdaterError::InvalidConfig(
                "max_concurrent_downloads must be at least 1".to_owned(),
            ));
        }
        if config.connect_timeout.is_zero()
            || config.request_timeout.is_zero()
            || config.read_timeout.is_zero()
        {
            return Err(UpdaterError::InvalidConfig(
                "timeouts must be greater than zero".to_owned(),
            ));
        }

        let client = reqwest::Client::builder()
            .connect_timeout(config.connect_timeout)
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(4)
            .tcp_keepalive(Duration::from_secs(30))
            .min_tls_version(reqwest::tls::Version::TLS_1_2)
            .https_only(config.url_policy.is_https_only())
            .redirect(config.url_policy.build_redirect_policy())
            .build()
            .map_err(|e| {
                UpdaterError::InvalidConfig(format!("failed to build download HTTP client: {e}"))
            })?;

        let concurrency = config.max_concurrent_downloads;
        Ok(Self {
            config,
            client,
            space_checker: None,
            semaphore: Arc::new(Semaphore::new(concurrency)),
            next_id: AtomicU64::new(1),
            tasks: RwLock::new(BTreeMap::new()),
        })
    }

    /// Installs an optional platform-specific storage space checker.
    #[must_use]
    pub fn with_storage_checker(mut self, checker: Arc<dyn StorageSpaceChecker>) -> Self {
        self.space_checker = Some(checker);
        self
    }

    /// Validates a request and allocates a tracked [`DownloadHandle`] without starting network I/O.
    pub async fn create_download(&self, request: DownloadRequest) -> Result<DownloadHandle> {
        self.validate_request(&request)?;
        let seq = self.next_id.fetch_add(1, Ordering::Relaxed);
        let id = DownloadId::generate(&format!("{}:{}", request.url, request.filename), seq);
        let progress = DownloadProgress {
            download_id: id.clone(),
            bytes_downloaded: 0,
            total_bytes: request.expected_size,
            speed_bytes_per_sec: None,
            eta_seconds: None,
            status: DownloadStatus::Queued,
            resumed: false,
            attempt: 0,
        };
        let mut tasks = self.tasks.write().await;
        evict_terminal_tasks(&mut tasks);
        tasks.insert(
            id.clone(),
            TrackedDownload {
                status: DownloadStatus::Queued,
                progress,
                completed_path: None,
                token: CancellationToken::new(),
            },
        );
        Ok(DownloadHandle { id, request })
    }

    /// Starts executing a previously created [`DownloadHandle`].
    pub async fn start_download<F>(
        &self,
        handle: &DownloadHandle,
        on_progress: F,
    ) -> Result<DownloadResult>
    where
        F: FnMut(DownloadProgress) + Send,
    {
        let token = self
            .tasks
            .read()
            .await
            .get(&handle.id)
            .map(|t| t.token.clone())
            .unwrap_or_default();

        self.execute_download(handle.id.clone(), &handle.request, token, on_progress)
            .await
    }

    /// Requests pausing an active download while preserving partial data and metadata for resume.
    pub async fn pause(&self, id: &DownloadId) -> bool {
        let guard = self.tasks.read().await;
        if let Some(task) = guard.get(id)
            && !task.status.is_terminal()
        {
            task.token.pause();
            return true;
        }
        false
    }

    /// Resumes an interrupted or paused download matching `request`.
    ///
    /// Automatically discovers and validates compatible partial metadata inside
    /// `request.destination_dir` and always performs full SHA-256 verification before commit.
    pub async fn resume<F>(
        &self,
        request: &DownloadRequest,
        on_progress: F,
    ) -> Result<DownloadResult>
    where
        F: FnMut(DownloadProgress) + Send,
    {
        let handle = self.create_download(request.clone()).await?;
        self.start_download(&handle, on_progress).await
    }

    /// Requests cancelling an active download.
    pub async fn cancel(&self, id: &DownloadId) -> bool {
        let guard = self.tasks.read().await;
        if let Some(task) = guard.get(id)
            && !task.status.is_terminal()
        {
            task.token.cancel();
            return true;
        }
        false
    }

    /// Returns the most recently recorded [`DownloadProgress`] for `id`.
    pub async fn progress(&self, id: &DownloadId) -> Option<DownloadProgress> {
        self.tasks.read().await.get(id).map(|t| t.progress.clone())
    }

    /// Returns the current [`DownloadStatus`] for `id`.
    pub async fn status(&self, id: &DownloadId) -> Option<DownloadStatus> {
        self.tasks.read().await.get(id).map(|t| t.status)
    }

    /// Returns the finalized, verified file path for `id` once complete.
    pub async fn completed_path(&self, id: &DownloadId) -> Option<PathBuf> {
        self.tasks
            .read()
            .await
            .get(id)
            .and_then(|t| t.completed_path.clone())
    }

    /// Scans `dir` for valid interrupted/paused partial downloads left behind across restarts.
    pub async fn recover_interrupted(&self, dir: &Path) -> Result<Vec<RecoverableDownload>> {
        storage::discover_recoverable_downloads(dir).await
    }

    /// Verifies an existing file on disk against a [`VerifiedManifest`] using configured
    /// [`IntegrityFailurePolicy`] (delete or quarantine on failure).
    pub async fn verify_integrity(
        &self,
        path: &Path,
        manifest: &VerifiedManifest,
    ) -> Result<String> {
        let dir = path.parent().unwrap_or(path);
        integrity::verify_file_integrity(
            path,
            Some(manifest.payload().asset_size),
            &manifest.payload().sha256,
            Some((dir, self.config.integrity_failure_policy)),
        )
        .await
    }

    /// Direct streaming download entry point (preserves Phase 1 compatibility).
    ///
    /// Acquires a concurrency slot, streams directly to a unique `.part` file using buffered
    /// writes, validates HTTP ranges/headers, verifies exact size and SHA-256 against the
    /// trusted manifest hash, and atomically commits the verified artifact.
    pub async fn download<F>(
        &self,
        request: &DownloadRequest,
        cancel: CancellationToken,
        on_progress: F,
    ) -> Result<DownloadResult>
    where
        F: FnMut(DownloadProgress) + Send,
    {
        self.validate_request(request)?;
        let seq = self.next_id.fetch_add(1, Ordering::Relaxed);
        let id = DownloadId::generate(&format!("{}:{}", request.url, request.filename), seq);
        let progress = DownloadProgress {
            download_id: id.clone(),
            bytes_downloaded: 0,
            total_bytes: request.expected_size,
            speed_bytes_per_sec: None,
            eta_seconds: None,
            status: DownloadStatus::Queued,
            resumed: false,
            attempt: 0,
        };
        {
            let mut tasks = self.tasks.write().await;
            evict_terminal_tasks(&mut tasks);
            tasks.insert(
                id.clone(),
                TrackedDownload {
                    status: DownloadStatus::Queued,
                    progress,
                    completed_path: None,
                    token: cancel.clone(),
                },
            );
        }
        self.execute_download(id, request, cancel, on_progress)
            .await
    }

    fn validate_request(&self, request: &DownloadRequest) -> Result<(String, url::Url)> {
        let safe_name = sanitize_asset_filename(&request.filename)?;
        let target_url = self.config.url_policy.validate_url(&request.url)?;
        // Validate expected SHA-256 format before any network I/O.
        verify_sha256_hex(&request.expected_sha256, &request.expected_sha256)?;
        if let Some(expected_size) = request.expected_size
            && expected_size > self.config.max_asset_size
        {
            return Err(UpdaterError::SizeLimitExceeded {
                actual: expected_size,
                limit: self.config.max_asset_size,
            });
        }
        Ok((safe_name, target_url))
    }

    async fn record_progress(&self, id: &DownloadId, progress: &DownloadProgress) {
        if let Some(task) = self.tasks.write().await.get_mut(id) {
            task.status = progress.status;
            task.progress = progress.clone();
        }
    }

    async fn record_completed(&self, id: &DownloadId, path: &Path) {
        if let Some(task) = self.tasks.write().await.get_mut(id) {
            task.status = DownloadStatus::Verified;
            task.completed_path = Some(path.to_path_buf());
        }
    }

    async fn record_terminal_status(&self, id: &DownloadId, status: DownloadStatus) {
        if let Some(task) = self.tasks.write().await.get_mut(id) {
            task.status = status;
            task.progress.status = status;
        }
    }

    async fn execute_download<F>(
        &self,
        id: DownloadId,
        request: &DownloadRequest,
        cancel: CancellationToken,
        mut on_progress: F,
    ) -> Result<DownloadResult>
    where
        F: FnMut(DownloadProgress) + Send,
    {
        let (safe_name, target_url) = self.validate_request(request)?;

        // Enforce bounded concurrent downloads.
        let _permit = tokio::select! {
            res = self.semaphore.clone().acquire_owned() => {
                res.map_err(|_| UpdaterError::Cancelled)?
            }
            () = cancel.interrupted() => {
                let err = cancel.interrupt_error();
                self.record_terminal_status(
                    &id,
                    if matches!(err, UpdaterError::Paused) {
                        DownloadStatus::Paused
                    } else {
                        DownloadStatus::Cancelled
                    },
                ).await;
                return Err(err);
            }
        };

        storage::ensure_not_symlink(&request.destination_dir).await?;
        tokio::fs::create_dir_all(&request.destination_dir)
            .await
            .map_err(|e| UpdaterError::from_io(e, request.expected_size.unwrap_or(0)))?;

        let (final_path, already_exists) = storage::resolve_destination_path(
            &request.destination_dir,
            &safe_name,
            self.config.existing_file_policy,
        )
        .await?;

        let meta_path = request
            .destination_dir
            .join(storage::metadata_filename(&safe_name));

        // Reuse existing destination file only when policy permits and integrity matches.
        if already_exists && self.config.existing_file_policy == ExistingFilePolicy::ReuseIfVerified
        {
            if let Ok(digest) = integrity::verify_file_integrity(
                &final_path,
                request.expected_size,
                &request.expected_sha256,
                None,
            )
            .await
                && let Ok(existing_meta) = storage::require_regular_file(&final_path).await
            {
                let done = DownloadProgress {
                    download_id: id.clone(),
                    bytes_downloaded: existing_meta.len(),
                    total_bytes: Some(existing_meta.len()),
                    speed_bytes_per_sec: None,
                    eta_seconds: Some(0),
                    status: DownloadStatus::Verified,
                    resumed: false,
                    attempt: 1,
                };
                self.record_progress(&id, &done).await;
                self.record_completed(&id, &final_path).await;
                on_progress(done);
                return Ok(DownloadResult {
                    download_id: id,
                    path: final_path,
                    size: existing_meta.len(),
                    sha256: digest,
                    reused_existing: true,
                    resumed: false,
                });
            }
            // Existing file is stale or corrupt; remove it safely before downloading fresh.
            let _ = storage::handle_invalid_file(
                &final_path,
                &request.destination_dir,
                self.config.integrity_failure_policy,
            )
            .await;
        }

        // Check existing partial file size before storage space verification.
        let existing_part_bytes = storage::load_compatible_metadata(
            &request.destination_dir,
            &meta_path,
            &request.url,
            &request.expected_sha256,
            request.expected_size,
        )
        .await
        .map_or(0, |(_, _, bytes)| bytes);

        storage::check_storage_space(
            self.space_checker.as_deref(),
            &request.destination_dir,
            request.expected_size,
            existing_part_bytes,
        )?;

        let max_attempts = self.config.retry_policy.max_retries.saturating_add(1);
        let mut last_err: Option<UpdaterError> = None;

        for attempt in 0..max_attempts {
            if cancel.is_interrupted() {
                let err = cancel.interrupt_error();
                self.handle_interruption(&id, &err, request, &safe_name, &meta_path)
                    .await;
                return Err(err);
            }

            let attempt_res = self
                .single_attempt(
                    &id,
                    &target_url,
                    request,
                    &safe_name,
                    &meta_path,
                    &final_path,
                    attempt + 1,
                    &cancel,
                    &mut on_progress,
                )
                .await;

            match attempt_res {
                Ok(result) => {
                    self.record_completed(&id, &result.path).await;
                    return Ok(result);
                }
                Err(err @ (UpdaterError::Cancelled | UpdaterError::Paused)) => {
                    self.handle_interruption(&id, &err, request, &safe_name, &meta_path)
                        .await;
                    return Err(err);
                }
                Err(err) => {
                    let retryable = err.is_retryable();
                    let retry_after = err.retry_after();
                    let has_more = attempt + 1 < max_attempts;

                    if !retryable || !has_more {
                        self.record_terminal_status(&id, DownloadStatus::Failed)
                            .await;
                        return Err(err);
                    }

                    tracing::warn!(
                        download_id = %id,
                        attempt = attempt + 1,
                        max_attempts,
                        error = %err,
                        "transient download failure; scheduling retry"
                    );
                    self.record_terminal_status(&id, DownloadStatus::Retrying)
                        .await;
                    last_err = Some(err);

                    let delay = self
                        .config
                        .retry_policy
                        .delay_for_attempt(attempt, retry_after);
                    tokio::select! {
                        () = tokio::time::sleep(delay) => {}
                        () = cancel.interrupted() => {
                            let int_err = cancel.interrupt_error();
                            self.handle_interruption(&id, &int_err, request, &safe_name, &meta_path).await;
                            return Err(int_err);
                        }
                    }
                }
            }
        }

        self.record_terminal_status(&id, DownloadStatus::Failed)
            .await;
        Err(last_err.unwrap_or_else(|| UpdaterError::Network("download failed".to_owned())))
    }

    async fn handle_interruption(
        &self,
        id: &DownloadId,
        err: &UpdaterError,
        request: &DownloadRequest,
        safe_name: &str,
        meta_path: &Path,
    ) {
        if matches!(err, UpdaterError::Paused) {
            // Pause MUST preserve partial file & metadata regardless of cleanup_on_cancel.
            if let Some((mut meta, part_path, bytes)) = storage::load_compatible_metadata(
                &request.destination_dir,
                meta_path,
                &request.url,
                &request.expected_sha256,
                request.expected_size,
            )
            .await
            {
                meta.status = DownloadStatus::Paused;
                meta.bytes_written = bytes;
                meta.updated_at = Utc::now();
                let _ = storage::save_metadata_atomic(meta_path, &meta).await;
                let _ = part_path;
            }
            self.record_terminal_status(id, DownloadStatus::Paused)
                .await;
            return;
        }

        // Cancelled.
        if request.cleanup_on_cancel {
            if let Some((meta, part_path, _)) = storage::load_compatible_metadata(
                &request.destination_dir,
                meta_path,
                &request.url,
                &request.expected_sha256,
                request.expected_size,
            )
            .await
            {
                let _ = meta;
                storage::cleanup_files(&part_path, meta_path).await;
            } else {
                let fallback_part = request
                    .destination_dir
                    .join(storage::unique_part_filename(safe_name, id));
                storage::cleanup_files(&fallback_part, meta_path).await;
            }
        }
        self.record_terminal_status(id, DownloadStatus::Cancelled)
            .await;
    }

    #[allow(clippy::too_many_arguments)]
    async fn single_attempt<F>(
        &self,
        id: &DownloadId,
        url: &url::Url,
        request: &DownloadRequest,
        safe_name: &str,
        meta_path: &Path,
        final_path: &Path,
        attempt: u32,
        cancel: &CancellationToken,
        on_progress: &mut F,
    ) -> Result<DownloadResult>
    where
        F: FnMut(DownloadProgress) + Send,
    {
        // Load compatible partial metadata for resume when available.
        let existing_partial = storage::load_compatible_metadata(
            &request.destination_dir,
            meta_path,
            &request.url,
            &request.expected_sha256,
            request.expected_size,
        )
        .await;

        let (part_path, resume_offset, saved_etag, saved_lm, persisted_id) = match existing_partial
        {
            Some((meta, ppath, bytes)) if bytes > 0 => (
                ppath,
                bytes,
                meta.etag,
                meta.last_modified,
                meta.download_id,
            ),
            _ => (
                request
                    .destination_dir
                    .join(storage::unique_part_filename(safe_name, id)),
                0,
                None,
                None,
                id.clone(),
            ),
        };
        let part_filename = part_path.file_name().and_then(|n| n.to_str()).map_or_else(
            || storage::unique_part_filename(safe_name, id),
            ToOwned::to_owned,
        );

        let mut req_builder = self
            .client
            .get(url.clone())
            .header(USER_AGENT, &self.config.user_agent);

        let can_try_resume = resume_offset > 0 && (saved_etag.is_some() || saved_lm.is_some());
        if can_try_resume {
            req_builder = http::apply_range_headers(
                req_builder,
                resume_offset,
                saved_etag.as_deref(),
                saved_lm.as_deref(),
            );
        }

        let response = tokio::select! {
            res = tokio::time::timeout(self.config.request_timeout, req_builder.send()) => {
                match res {
                    Ok(Ok(resp)) => resp,
                    Ok(Err(e)) => return Err(map_reqwest_error(e)),
                    Err(_) => return Err(UpdaterError::Timeout("download request timed out".to_owned())),
                }
            }
            () = cancel.interrupted() => return Err(cancel.interrupt_error()),
        };

        http::validate_final_url(&self.config.url_policy, response.url())?;

        let status = response.status();
        if status.as_u16() == 416 && can_try_resume {
            storage::cleanup_files(&part_path, meta_path).await;
            return Err(UpdaterError::Network(
                "server rejected resume range (HTTP 416); restarting download".to_owned(),
            ));
        }
        if !status.is_success() {
            return Err(classify_http_status(status.as_u16(), response.headers()));
        }

        if http::is_unexpected_html_response(response.headers()) {
            storage::handle_invalid_file(
                &part_path,
                &request.destination_dir,
                self.config.integrity_failure_policy,
            )
            .await;
            let _ = tokio::fs::remove_file(meta_path).await;
            return Err(UpdaterError::UnexpectedHtmlResponse);
        }

        // Only resume when the server explicitly returns 206 AND validators haven't changed.
        let validator_changed = http::validators_changed(
            saved_etag.as_deref(),
            saved_lm.as_deref(),
            response.headers(),
        );
        let resuming = status.as_u16() == 206 && can_try_resume && !validator_changed;
        if status.as_u16() == 206 && !resuming {
            storage::cleanup_files(&part_path, meta_path).await;
            return Err(UpdaterError::Network(
                "unexpected HTTP 206 response without matching resume validators; restarting"
                    .to_owned(),
            ));
        }

        let expected_total = if resuming {
            match http::validate_content_range(
                response.headers(),
                resume_offset,
                request.expected_size,
            ) {
                Ok(range) => range.total.or(request.expected_size),
                Err(err) => {
                    storage::cleanup_files(&part_path, meta_path).await;
                    return Err(err);
                }
            }
        } else {
            // Server returned 200 OK (ignored Range or asset changed) -> start cleanly from 0.
            let content_len = response.content_length();
            if let Some(len) = content_len {
                if len > self.config.max_asset_size {
                    return Err(UpdaterError::SizeLimitExceeded {
                        actual: len,
                        limit: self.config.max_asset_size,
                    });
                }
                if let Some(exp) = request.expected_size
                    && len != exp
                {
                    return Err(UpdaterError::ContentLengthMismatch {
                        expected: exp,
                        actual: len,
                    });
                }
            }
            content_len.or(request.expected_size)
        };

        if let Some(total) = expected_total
            && total > self.config.max_asset_size
        {
            return Err(UpdaterError::SizeLimitExceeded {
                actual: total,
                limit: self.config.max_asset_size,
            });
        }

        let (resp_etag, resp_lm) = http::extract_validators(response.headers());
        let mut metadata = DownloadMetadata {
            download_id: persisted_id,
            url: request.url.clone(),
            filename: safe_name.to_owned(),
            expected_sha256: request.expected_sha256.clone(),
            expected_size: request.expected_size,
            etag: resp_etag.or(if resuming { saved_etag } else { None }),
            last_modified: resp_lm.or(if resuming { saved_lm } else { None }),
            bytes_written: if resuming { resume_offset } else { 0 },
            status: DownloadStatus::Downloading,
            updated_at: Utc::now(),
            part_filename,
        };
        storage::save_metadata_atomic(meta_path, &metadata).await?;

        let mut hasher = Sha256::new();
        let mut bytes_written = 0u64;

        let file = if resuming {
            // Verify partial file is regular (non-symlink) and matches the sent Range offset.
            storage::require_regular_file(&part_path).await?;
            let mut existing = tokio::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&part_path)
                .await
                .map_err(|e| UpdaterError::from_io(e, request.expected_size.unwrap_or(0)))?;

            let mut buf = vec![0u8; IO_BUFFER_BYTES];
            loop {
                let n = existing
                    .read(&mut buf)
                    .await
                    .map_err(|e| UpdaterError::from_io(e, 0))?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                bytes_written = bytes_written.saturating_add(n as u64);
            }
            if bytes_written != resume_offset {
                drop(existing);
                storage::cleanup_files(&part_path, meta_path).await;
                return Err(UpdaterError::Network(
                    "partial file size changed before resume; restarting download".to_owned(),
                ));
            }
            existing
        } else {
            storage::ensure_not_symlink(&part_path).await?;
            if storage::require_regular_file(&part_path).await.is_ok() {
                let _ = tokio::fs::remove_file(&part_path).await;
            }
            storage::create_private_file_new(&part_path)
                .await
                .map_err(|e| UpdaterError::from_io(e, request.expected_size.unwrap_or(0)))?
        };

        let mut writer = BufWriter::with_capacity(IO_BUFFER_BYTES, file);
        let mut tracker = progress::ProgressTracker::new(
            id.clone(),
            bytes_written,
            self.config.progress_emit_interval,
            self.config.progress_min_byte_delta,
        );

        // Emit initial progress snapshot.
        let init_snap = tracker.snapshot(
            bytes_written,
            expected_total,
            DownloadStatus::Downloading,
            resuming,
            attempt,
        );
        tracker.should_emit(0, true, Instant::now());
        self.record_progress(id, &init_snap).await;
        on_progress(init_snap);

        let mut checked_magic = resuming;
        let mut resp = response;
        let mut last_meta_flush = Instant::now();

        loop {
            let next_chunk = tokio::select! {
                res = tokio::time::timeout(self.config.read_timeout, resp.chunk()) => {
                    match res {
                        Ok(Ok(chunk)) => chunk,
                        Ok(Err(e)) => {
                            let _ = writer.flush().await;
                            let _ = writer.get_ref().sync_all().await;
                            metadata.bytes_written = bytes_written;
                            metadata.updated_at = Utc::now();
                            let _ = storage::save_metadata_atomic(meta_path, &metadata).await;
                            return Err(map_reqwest_error(e));
                        }
                        Err(_) => {
                            let _ = writer.flush().await;
                            let _ = writer.get_ref().sync_all().await;
                            metadata.bytes_written = bytes_written;
                            metadata.updated_at = Utc::now();
                            let _ = storage::save_metadata_atomic(meta_path, &metadata).await;
                            return Err(UpdaterError::Timeout("download stalled waiting for data".to_owned()));
                        }
                    }
                }
                () = cancel.interrupted() => {
                    let _ = writer.flush().await;
                    let _ = writer.get_ref().sync_all().await;
                    metadata.bytes_written = bytes_written;
                    metadata.updated_at = Utc::now();
                    metadata.status = if cancel.is_paused() {
                        DownloadStatus::Paused
                    } else {
                        DownloadStatus::Cancelled
                    };
                    let _ = storage::save_metadata_atomic(meta_path, &metadata).await;
                    return Err(cancel.interrupt_error());
                }
            };

            let Some(chunk) = next_chunk else {
                break;
            };

            if !checked_magic && !chunk.is_empty() {
                if http::looks_like_html_body(&chunk) {
                    drop(writer);
                    storage::handle_invalid_file(
                        &part_path,
                        &request.destination_dir,
                        self.config.integrity_failure_policy,
                    )
                    .await;
                    let _ = tokio::fs::remove_file(meta_path).await;
                    return Err(UpdaterError::UnexpectedHtmlResponse);
                }
                checked_magic = true;
            }

            let next_total = bytes_written.saturating_add(chunk.len() as u64);
            if next_total > self.config.max_asset_size {
                drop(writer);
                storage::handle_invalid_file(
                    &part_path,
                    &request.destination_dir,
                    self.config.integrity_failure_policy,
                )
                .await;
                let _ = tokio::fs::remove_file(meta_path).await;
                return Err(UpdaterError::SizeLimitExceeded {
                    actual: next_total,
                    limit: self.config.max_asset_size,
                });
            }
            if let Some(exp) = request.expected_size
                && next_total > exp
            {
                drop(writer);
                storage::handle_invalid_file(
                    &part_path,
                    &request.destination_dir,
                    self.config.integrity_failure_policy,
                )
                .await;
                let _ = tokio::fs::remove_file(meta_path).await;
                return Err(UpdaterError::ContentLengthMismatch {
                    expected: exp,
                    actual: next_total,
                });
            }

            writer.write_all(&chunk).await.map_err(|e| {
                UpdaterError::from_io(e, request.expected_size.unwrap_or(next_total))
            })?;
            hasher.update(&chunk);
            bytes_written = next_total;

            let now = Instant::now();
            tracker.update_speed(bytes_written, now);
            if tracker.should_emit(chunk.len() as u64, false, now) {
                let snap = tracker.snapshot(
                    bytes_written,
                    expected_total,
                    DownloadStatus::Downloading,
                    resuming,
                    attempt,
                );
                self.record_progress(id, &snap).await;
                on_progress(snap);
            }

            if now.duration_since(last_meta_flush) >= Duration::from_secs(1) {
                let _ = writer.flush().await;
                metadata.bytes_written = bytes_written;
                metadata.updated_at = Utc::now();
                let _ = storage::save_metadata_atomic(meta_path, &metadata).await;
                last_meta_flush = now;
            }
        }

        writer
            .flush()
            .await
            .map_err(|e| UpdaterError::from_io(e, bytes_written))?;
        writer
            .get_ref()
            .sync_all()
            .await
            .map_err(|e| UpdaterError::from_io(e, bytes_written))?;
        drop(writer);

        // Emit Verifying snapshot (still strictly < 100%).
        let verifying_snap = tracker.snapshot(
            bytes_written,
            expected_total.or(Some(bytes_written)),
            DownloadStatus::Verifying,
            resuming,
            attempt,
        );
        self.record_progress(id, &verifying_snap).await;
        on_progress(verifying_snap);

        // Enforce exact size match when known.
        if let Some(exp) = request.expected_size
            && bytes_written != exp
        {
            storage::handle_invalid_file(
                &part_path,
                &request.destination_dir,
                self.config.integrity_failure_policy,
            )
            .await;
            let _ = tokio::fs::remove_file(meta_path).await;
            return Err(UpdaterError::ContentLengthMismatch {
                expected: exp,
                actual: bytes_written,
            });
        }

        // Enforce full SHA-256 verification BEFORE atomic rename.
        let actual_sha256 = encode_hex(&hasher.finalize());
        if let Err(err) = verify_sha256_hex(&request.expected_sha256, &actual_sha256) {
            storage::handle_invalid_file(
                &part_path,
                &request.destination_dir,
                self.config.integrity_failure_policy,
            )
            .await;
            let _ = tokio::fs::remove_file(meta_path).await;
            return Err(err);
        }

        // Atomically finalize non-executable verified file.
        storage::finalize_verified_file(&part_path, final_path, meta_path, bytes_written).await?;

        let verified_snap = tracker.snapshot(
            bytes_written,
            Some(bytes_written),
            DownloadStatus::Verified,
            resuming,
            attempt,
        );
        self.record_progress(id, &verified_snap).await;
        on_progress(verified_snap);

        Ok(DownloadResult {
            download_id: id.clone(),
            path: final_path.to_path_buf(),
            size: bytes_written,
            sha256: actual_sha256,
            reused_existing: false,
            resumed: resuming,
        })
    }
}

fn evict_terminal_tasks(tasks: &mut BTreeMap<DownloadId, TrackedDownload>) {
    if tasks.len() < MAX_TRACKED_DOWNLOADS {
        return;
    }
    let to_remove = tasks.len().saturating_sub(MAX_TRACKED_DOWNLOADS - 1);
    let keys: Vec<DownloadId> = tasks
        .iter()
        .filter(|(_, task)| task.status.is_terminal())
        .take(to_remove)
        .map(|(id, _)| id.clone())
        .collect();
    for key in keys {
        tasks.remove(&key);
    }
}
