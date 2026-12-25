//! Durable, platform-independent update session persistence and recovery metadata.
//!
//! Persisted sessions record only what is required to recover safely across app
//! restarts. Any persisted verification or ready state is treated as **untrusted**
//! until the signed manifest and on-disk artifact digest are independently re-verified.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use crate::download::{DownloadId, DownloadStatus};
use crate::error::{Result, UpdaterError};
use crate::events::SessionId;
use crate::manifest::{AntiReplayState, VerifiedManifest};
use crate::platform::PlatformTarget;
use crate::policy::ReleaseChannel;
use crate::security::{
    reject_duplicate_json_keys, sanitize_asset_filename, sanitize_diagnostic_text,
};
use crate::state::UpdateState;
use crate::version::Version;

/// Schema version for persisted [`PersistedUpdateSession`] JSON documents.
pub const SESSION_SCHEMA_VERSION: u32 = 1;

/// Maximum allowed serialized session document size (2 MiB).
pub const MAX_SESSION_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// Maximum number of session entries scanned from disk in a single [`SessionStore::list`] call.
pub const MAX_SESSION_ENTRIES: usize = 1024;

/// Verified update artifact descriptor handed off to a platform adapter.
///
/// The shared Rust core never executes or installs this artifact; platform adapters
/// must perform OS-authorized installation and any platform-specific package checks
/// (such as Android APK signing certificate verification).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedUpdateArtifact {
    /// Session that produced and verified this artifact.
    pub session_id: SessionId,
    /// Application identifier.
    pub app_id: String,
    /// Verified target version.
    pub version: Version,
    /// Release channel.
    pub channel: ReleaseChannel,
    /// Sanitized artifact filename.
    pub filename: String,
    /// Local path to the verified, non-executable artifact file.
    pub path: PathBuf,
    /// Verified exact size in bytes.
    pub size: u64,
    /// Verified lowercase hex SHA-256 digest.
    pub sha256: String,
    /// Anti-replay sequence number from the verified manifest.
    pub manifest_sequence: u64,
    /// True when policy determined this update is mandatory.
    pub mandatory: bool,
    /// Optional release notes from the signed manifest.
    pub release_notes: Option<String>,
    /// UTC timestamp when integrity verification succeeded.
    pub verified_at: DateTime<Utc>,
}

/// Persisted artifact summary (does not itself confer trust on recovery).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedArtifactRecord {
    /// Sanitized artifact filename inside the download directory.
    pub filename: String,
    /// Expected/recorded size in bytes.
    pub size: u64,
    /// Expected/recorded lowercase hex SHA-256 digest.
    pub sha256: String,
    /// Timestamp when verification previously succeeded.
    pub verified_at: DateTime<Utc>,
}

/// Persisted error context retained for diagnostics after failures or restarts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedErrorRecord {
    /// Stable lowercase error kind string.
    pub kind: String,
    /// Sanitized human-readable message.
    pub message: String,
    /// True when retrying may succeed.
    pub retryable: bool,
}

/// Durable snapshot of a single update workflow session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersistedUpdateSession {
    /// Persistence schema version (must equal [`SESSION_SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// Unique session identifier.
    pub session_id: SessionId,
    /// Application identifier.
    pub app_id: String,
    /// Device platform and CPU architecture targeted by this session.
    pub target: PlatformTarget,
    /// Target release version, once resolved.
    pub target_version: Option<Version>,
    /// Active release channel for this session.
    pub channel: ReleaseChannel,
    /// True when the update was classified as mandatory.
    pub mandatory: bool,
    /// Sanitized asset filename selected for download.
    pub selected_asset_filename: Option<String>,
    /// Expected asset byte size.
    pub selected_asset_size: Option<u64>,
    /// Phase 2 download identifier, once initiated.
    pub download_id: Option<DownloadId>,
    /// Last observed Phase 2 download status.
    pub download_status: Option<DownloadStatus>,
    /// Last recorded update lifecycle state.
    pub state: UpdateState,
    /// Raw signed manifest JSON retained solely so recovery can **re-verify** signature,
    /// expiry, scope, and anti-replay from scratch (never trusted unverified).
    pub signed_manifest_json: Option<String>,
    /// Optional artifact record persisted after verification (must be re-hashed on recovery).
    pub verified_artifact: Option<PersistedArtifactRecord>,
    /// Snapshot of anti-replay watermark associated with this session.
    pub anti_replay: AntiReplayState,
    /// Optional sanitized last error summary.
    pub last_error: Option<PersistedErrorRecord>,
    /// UTC creation timestamp.
    pub created_at: DateTime<Utc>,
    /// UTC last-updated timestamp.
    pub updated_at: DateTime<Utc>,
    /// UTC timestamp after which this session is considered expired/abandoned for cleanup.
    pub expires_at: DateTime<Utc>,
}

impl PersistedUpdateSession {
    /// Validates basic structural invariants of a loaded session record.
    pub fn validate(&self, expected_app_id: &str) -> Result<()> {
        if self.schema_version != SESSION_SCHEMA_VERSION {
            return Err(UpdaterError::Persistence(format!(
                "unsupported session schema_version {} (expected {SESSION_SCHEMA_VERSION})",
                self.schema_version
            )));
        }
        if self.session_id.as_str().trim().is_empty() {
            return Err(UpdaterError::Persistence(
                "persisted session_id must not be empty".to_owned(),
            ));
        }
        if self.app_id != expected_app_id {
            return Err(UpdaterError::Persistence(format!(
                "persisted app_id '{}' does not match expected '{}'",
                sanitize_diagnostic_text(&self.app_id, 128),
                sanitize_diagnostic_text(expected_app_id, 128)
            )));
        }
        if self.expires_at < self.created_at {
            return Err(UpdaterError::Persistence(
                "persisted session expires_at precedes created_at".to_owned(),
            ));
        }
        if let Some(ref filename) = self.selected_asset_filename {
            sanitize_asset_filename(filename).map_err(|_| {
                UpdaterError::Persistence(format!("unsafe persisted asset filename '{filename}'"))
            })?;
        }
        if let Some(ref artifact) = self.verified_artifact {
            sanitize_asset_filename(&artifact.filename).map_err(|_| {
                UpdaterError::Persistence(format!(
                    "unsafe persisted artifact filename '{}'",
                    artifact.filename
                ))
            })?;
            crate::security::decode_hex_fixed::<32>(&artifact.sha256).map_err(|_| {
                UpdaterError::Persistence("invalid persisted artifact sha256 digest".to_owned())
            })?;
        }
        Ok(())
    }

    /// Returns `true` when this session has passed its expiration timestamp.
    #[must_use]
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        now >= self.expires_at
    }

    /// Converts a [`VerifiedManifest`] back into a [`VerifiedUpdateArtifact`] only after
    /// independent re-verification succeeds.
    #[must_use]
    pub fn build_verified_artifact(
        &self,
        manifest: &VerifiedManifest,
        path: PathBuf,
        verified_at: DateTime<Utc>,
    ) -> VerifiedUpdateArtifact {
        let payload = manifest.payload();
        VerifiedUpdateArtifact {
            session_id: self.session_id.clone(),
            app_id: payload.app_id.clone(),
            version: payload.version.clone(),
            channel: payload.channel,
            filename: payload.asset_filename.clone(),
            path,
            size: payload.asset_size,
            sha256: payload.sha256.clone(),
            manifest_sequence: payload.sequence,
            mandatory: self.mandatory,
            release_notes: payload.release_notes.clone(),
            verified_at,
        }
    }
}

/// Result of attempting to load a session from a [`SessionStore`].
#[derive(Debug, Clone)]
pub enum LoadedSessionEntry {
    /// Successfully parsed session record.
    Valid(Box<PersistedUpdateSession>),
    /// Corrupt or unreadable session entry that can be safely quarantined/deleted.
    Corrupt {
        /// Identifier derived from the store entry.
        session_id: SessionId,
        /// Sanitized reason why parsing/reading failed.
        reason: String,
    },
}

/// Platform-independent durable session storage interface.
#[async_trait]
pub trait SessionStore: Send + Sync {
    /// Persists `session` atomically.
    async fn save(&self, session: &PersistedUpdateSession) -> Result<()>;

    /// Loads a single session by identifier, returning `Ok(None)` when absent.
    async fn load(&self, session_id: &SessionId) -> Result<Option<PersistedUpdateSession>>;

    /// Lists all session entries in the store, surfacing corrupt records explicitly
    /// without failing the entire scan.
    async fn list(&self) -> Result<Vec<LoadedSessionEntry>>;

    /// Removes a session record by identifier (idempotent when missing).
    async fn delete(&self, session_id: &SessionId) -> Result<()>;
}

/// Atomic filesystem-backed [`SessionStore`] storing one JSON document per session.
#[derive(Debug, Clone)]
pub struct FileSessionStore {
    dir: PathBuf,
}

impl FileSessionStore {
    /// Creates a new [`FileSessionStore`] rooted at `dir`.
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Returns the directory where session JSON files are stored.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn session_path(&self, session_id: &SessionId) -> Result<PathBuf> {
        let safe = sanitize_session_id(session_id)?;
        Ok(self.dir.join(format!("{safe}.session.json")))
    }
}

fn sanitize_session_id(session_id: &SessionId) -> Result<String> {
    let raw = session_id.as_str();
    if raw.is_empty()
        || raw.len() > 96
        || !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(UpdaterError::Persistence(format!(
            "invalid session_id format '{}'",
            sanitize_diagnostic_text(raw, 64)
        )));
    }
    Ok(raw.to_owned())
}

static SESSION_TMP_COUNTER: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(1);

async fn set_private_session_mode(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o600);
        let _ = tokio::fs::set_permissions(path, perms).await;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

async fn ensure_private_session_dir(dir: &Path) -> Result<()> {
    match tokio::fs::symlink_metadata(dir).await {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err(UpdaterError::Persistence(
                    "session directory must not be a symlink".to_owned(),
                ));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            tokio::fs::create_dir_all(dir)
                .await
                .map_err(|io_e| {
                    UpdaterError::Persistence(format!("failed to create session dir: {io_e}"))
                })?;
        }
        Err(e) => {
            return Err(UpdaterError::Persistence(format!(
                "failed to stat session dir: {e}"
            )));
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o700);
        let _ = tokio::fs::set_permissions(dir, perms).await;
    }
    Ok(())
}

async fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    {
        if let Ok(d) = tokio::fs::File::open(dir).await {
            let _ = d.sync_all().await;
        }
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}

#[async_trait]
impl SessionStore for FileSessionStore {
    async fn save(&self, session: &PersistedUpdateSession) -> Result<()> {
        ensure_private_session_dir(&self.dir).await?;

        let path = self.session_path(&session.session_id)?;
        if let Ok(meta) = tokio::fs::symlink_metadata(&path).await
            && meta.file_type().is_symlink()
        {
            return Err(UpdaterError::Persistence(
                "refusing to overwrite symlinked session file".to_owned(),
            ));
        }

        let serialized = serde_json::to_vec_pretty(session).map_err(|e| {
            UpdaterError::Persistence(format!("failed to serialize update session: {e}"))
        })?;
        if serialized.len() as u64 > MAX_SESSION_FILE_BYTES {
            return Err(UpdaterError::Persistence(format!(
                "serialized session exceeds maximum size ({} bytes)",
                serialized.len()
            )));
        }

        let seq = SESSION_TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp_name = format!(
            ".{}.{}.{seq}.tmp",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("session.json"),
            std::process::id()
        );
        let tmp_path = self.dir.join(tmp_name);

        let mut opts = tokio::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp_path).await.map_err(|e| {
            UpdaterError::Persistence(format!("failed to create temp session: {e}"))
        })?;
        if let Err(e) = file.write_all(&serialized).await {
            drop(file);
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(UpdaterError::Persistence(format!(
                "failed to write temp session: {e}"
            )));
        }
        if let Err(e) = file.sync_all().await {
            drop(file);
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(UpdaterError::Persistence(format!(
                "failed to sync temp session: {e}"
            )));
        }
        drop(file);

        set_private_session_mode(&tmp_path).await;
        if let Err(e) = tokio::fs::rename(&tmp_path, &path).await {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(UpdaterError::Persistence(format!(
                "failed to commit session file: {e}"
            )));
        }
        sync_dir(&self.dir).await;
        Ok(())
    }

    async fn load(&self, session_id: &SessionId) -> Result<Option<PersistedUpdateSession>> {
        let path = self.session_path(session_id)?;
        let meta = match tokio::fs::symlink_metadata(&path).await {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                return Err(UpdaterError::Persistence(format!(
                    "failed to stat session file: {e}"
                )));
            }
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(UpdaterError::Persistence(
                "refusing to read symlinked or non-regular session file".to_owned(),
            ));
        }
        if meta.len() > MAX_SESSION_FILE_BYTES {
            return Err(UpdaterError::Persistence(format!(
                "session file exceeds maximum allowed size ({} bytes)",
                meta.len()
            )));
        }
        let raw = tokio::fs::read(&path)
            .await
            .map_err(|e| UpdaterError::Persistence(format!("failed to read session file: {e}")))?;
        reject_duplicate_json_keys(&raw)
            .map_err(|_| UpdaterError::Persistence("corrupt session JSON: duplicate keys".to_owned()))?;
        let session: PersistedUpdateSession = serde_json::from_slice(&raw)
            .map_err(|e| UpdaterError::Persistence(format!("corrupt session JSON: {e}")))?;
        Ok(Some(session))
    }

    async fn list(&self) -> Result<Vec<LoadedSessionEntry>> {
        match tokio::fs::symlink_metadata(&self.dir).await {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                    return Err(UpdaterError::Persistence(
                        "session directory must not be a symlink".to_owned(),
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(UpdaterError::Persistence(format!(
                    "failed to stat session dir: {e}"
                )));
            }
        }
        let mut entries = tokio::fs::read_dir(&self.dir)
            .await
            .map_err(|e| UpdaterError::Persistence(format!("failed to read session dir: {e}")))?;
        let mut out = Vec::new();

        while let Some(entry) = entries
            .next_entry()
            .await
            .map_err(|e| UpdaterError::Persistence(format!("failed to iterate session dir: {e}")))?
        {
            if out.len() >= MAX_SESSION_ENTRIES {
                tracing::warn!(
                    limit = MAX_SESSION_ENTRIES,
                    "session directory entry scan reached safety cap"
                );
                break;
            }
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let Some(id_str) = name.strip_suffix(".session.json") else {
                continue;
            };
            let session_id = SessionId::new(id_str);
            let meta = match tokio::fs::symlink_metadata(&path).await {
                Ok(m) => m,
                Err(e) => {
                    out.push(LoadedSessionEntry::Corrupt {
                        session_id,
                        reason: format!("failed to stat session file: {e}"),
                    });
                    continue;
                }
            };
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                out.push(LoadedSessionEntry::Corrupt {
                    session_id,
                    reason: "session entry is a symlink or non-regular file".to_owned(),
                });
                continue;
            }
            if meta.len() > MAX_SESSION_FILE_BYTES {
                out.push(LoadedSessionEntry::Corrupt {
                    session_id,
                    reason: format!("session file exceeds max size ({} bytes)", meta.len()),
                });
                continue;
            }
            let raw = match tokio::fs::read(&path).await {
                Ok(bytes) => bytes,
                Err(e) => {
                    out.push(LoadedSessionEntry::Corrupt {
                        session_id,
                        reason: format!("failed to read session file: {e}"),
                    });
                    continue;
                }
            };
            if reject_duplicate_json_keys(&raw).is_err() {
                out.push(LoadedSessionEntry::Corrupt {
                    session_id,
                    reason: "corrupt session JSON: duplicate keys rejected".to_owned(),
                });
                continue;
            }
            match serde_json::from_slice::<PersistedUpdateSession>(&raw) {
                Ok(session) => out.push(LoadedSessionEntry::Valid(Box::new(session))),
                Err(e) => out.push(LoadedSessionEntry::Corrupt {
                    session_id,
                    reason: format!("corrupt session JSON: {e}"),
                }),
            }
        }

        Ok(out)
    }

    async fn delete(&self, session_id: &SessionId) -> Result<()> {
        let path = self.session_path(session_id)?;
        match tokio::fs::symlink_metadata(&path).await {
            Ok(meta) if meta.file_type().is_symlink() => {
                // Remove the symlink entry itself without following it.
                let _ = tokio::fs::remove_file(&path).await;
                Ok(())
            }
            Ok(_) => match tokio::fs::remove_file(&path).await {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(UpdaterError::Persistence(format!(
                    "failed to delete session file: {e}"
                ))),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(UpdaterError::Persistence(format!(
                "failed to stat session file: {e}"
            ))),
        }
    }
}

/// Summary of a single recovered session produced by orchestrator recovery.
#[derive(Debug, Clone)]
pub struct RecoveryOutcome {
    /// Session identifier examined.
    pub session_id: SessionId,
    /// State restored after independent re-verification.
    pub restored_state: UpdateState,
    /// Re-verified artifact when integrity & manifest checks both succeeded.
    pub verified_artifact: Option<VerifiedUpdateArtifact>,
    /// True when the session was discarded (expired, corrupt, or failed re-verification).
    pub discarded: bool,
    /// Explanation of the recovery decision.
    pub reason: String,
}

/// Report returned by cleaning up expired, abandoned, or corrupt persisted sessions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CleanupReport {
    /// Number of expired/abandoned valid sessions deleted.
    pub expired_removed: usize,
    /// Number of corrupt session files deleted.
    pub corrupt_removed: usize,
}
