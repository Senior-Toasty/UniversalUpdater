//! Safe temporary file management, atomic metadata persistence, conflict policies,
//! quarantine handling, and interrupted-download recovery.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use crate::download::progress::{DownloadId, DownloadStatus};
use crate::error::{Result, UpdaterError};
use crate::security::{
    reject_duplicate_json_keys, sanitize_asset_filename, sanitize_diagnostic_text,
};

/// Maximum permitted byte size for persisted `.part.meta` JSON sidecars (256 KiB).
pub const MAX_METADATA_FILE_BYTES: u64 = 256 * 1024;

/// Maximum number of recoverable `.part.meta` entries returned per directory scan.
pub const MAX_RECOVERABLE_DOWNLOADS: usize = 256;

static UNIQUE_FILE_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Policy controlling behavior when the destination filename already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExistingFilePolicy {
    /// Reuse the existing file only if its size and SHA-256 match the trusted manifest;
    /// otherwise replace it safely after downloading and verifying a fresh copy.
    #[default]
    ReuseIfVerified,
    /// Always redownload and atomically replace any existing file after verification.
    Overwrite,
    /// Fail immediately with a conflict error if the destination file already exists.
    Error,
    /// Preserve the existing file and write the verified download to a unique sibling name.
    RenameUnique,
}

/// Policy controlling how files that fail integrity verification are handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrityFailurePolicy {
    /// Delete the invalid temporary or downloaded file immediately.
    #[default]
    Delete,
    /// Move the invalid file into a `.quarantine` subdirectory with owner-only non-executable
    /// permissions for forensic inspection without placing it at the final artifact path.
    Quarantine,
}

/// Optional platform hook allowing host adapters to report available free bytes
/// on the download filesystem before writing data.
pub trait StorageSpaceChecker: Send + Sync {
    /// Returns the approximate free bytes available at `dir`.
    fn available_bytes(&self, dir: &Path) -> Result<u64>;
}

/// Persistent metadata describing an in-progress or paused partial download.
///
/// Written atomically via a unique temporary sibling file and rename so crashes mid-write
/// never leave a truncated JSON file behind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadMetadata {
    /// Unique identifier for the download.
    pub download_id: DownloadId,
    /// Original validated remote URL.
    pub url: String,
    /// Sanitized final artifact filename.
    pub filename: String,
    /// Trusted lowercase hex SHA-256 digest from the signed manifest.
    pub expected_sha256: String,
    /// Optional exact expected byte size from the manifest.
    pub expected_size: Option<u64>,
    /// Server `ETag` validator captured during the last response.
    pub etag: Option<String>,
    /// Server `Last-Modified` validator captured during the last response.
    pub last_modified: Option<String>,
    /// Last recorded bytes written to the partial file.
    pub bytes_written: u64,
    /// Last persisted download status.
    pub status: DownloadStatus,
    /// Last update timestamp (UTC).
    pub updated_at: DateTime<Utc>,
    /// Relative partial filename inside `destination_dir`.
    pub part_filename: String,
}

/// Information about an interrupted/paused download discovered on disk during restart recovery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoverableDownload {
    /// Persisted metadata record.
    pub metadata: DownloadMetadata,
    /// Full path to the partial `.part` file on disk.
    pub part_path: PathBuf,
    /// Full path to the `.part.meta` file on disk.
    pub meta_path: PathBuf,
    /// Actual byte length currently present in `part_path`.
    pub bytes_on_disk: u64,
}

/// Computes the canonical metadata filename for a sanitized target filename.
#[must_use]
pub(crate) fn metadata_filename(safe_name: &str) -> String {
    format!("{safe_name}.part.meta")
}

/// Generates a unique temporary partial filename within `destination_dir`.
#[must_use]
pub(crate) fn unique_part_filename(safe_name: &str, download_id: &DownloadId) -> String {
    let safe_id = download_id
        .as_str()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect::<String>();
    format!(".{safe_name}.{safe_id}.part")
}

/// Verifies that `path`, if it exists, is not a symlink and matches the expected kind.
pub(crate) async fn ensure_not_symlink(path: &Path) -> Result<()> {
    match tokio::fs::symlink_metadata(path).await {
        Ok(meta) if meta.file_type().is_symlink() => Err(UpdaterError::UnsafeFilename(
            "refusing to operate on symbolic link".to_owned(),
        )),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(UpdaterError::from_io(e, 0)),
    }
}

/// Verifies that `path` exists, is a regular file, and is not a symbolic link.
/// Returns its metadata.
pub(crate) async fn require_regular_file(path: &Path) -> Result<std::fs::Metadata> {
    let meta = tokio::fs::symlink_metadata(path)
        .await
        .map_err(|e| UpdaterError::from_io(e, 0))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(UpdaterError::UnsafeFilename(
            "refusing to access symlink or non-regular file".to_owned(),
        ));
    }
    Ok(meta)
}

/// Ensures `dir` exists, is a real directory (not a symlink), and has restricted `0o700`
/// permissions on Unix.
pub(crate) async fn ensure_private_dir(dir: &Path) -> Result<()> {
    match tokio::fs::symlink_metadata(dir).await {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err(UpdaterError::UnsafeFilename(
                    "refusing to use symlink or non-directory storage path".to_owned(),
                ));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            tokio::fs::create_dir_all(dir)
                .await
                .map_err(|io_err| UpdaterError::from_io(io_err, 0))?;
        }
        Err(e) => return Err(UpdaterError::from_io(e, 0)),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o700);
        let _ = tokio::fs::set_permissions(dir, perms).await;
    }
    Ok(())
}

/// Creates a brand-new owner-only (`0o600` on Unix) file using `create_new(true)` to
/// prevent symlink following and temporary file collisions.
pub(crate) async fn create_private_file_new(path: &Path) -> std::io::Result<tokio::fs::File> {
    let mut opts = tokio::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        opts.mode(0o600);
    }
    opts.open(path).await
}

/// Best-effort fsync of a parent directory after atomic rename on Unix so directory
/// entries survive sudden power loss.
pub(crate) async fn sync_parent_dir(path: &Path) {
    #[cfg(unix)]
    {
        if let Some(parent) = path.parent()
            && let Ok(dir_file) = tokio::fs::File::open(parent).await
        {
            let _ = dir_file.sync_all().await;
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

/// Resolves the final artifact path according to [`ExistingFilePolicy`].
///
/// Rejects symlinks at the target path. Returns `(target_path, already_exists)`.
pub(crate) async fn resolve_destination_path(
    dir: &Path,
    safe_name: &str,
    policy: ExistingFilePolicy,
) -> Result<(PathBuf, bool)> {
    let base_path = dir.join(safe_name);
    let exists = match tokio::fs::symlink_metadata(&base_path).await {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(UpdaterError::UnsafeFilename(
                    "destination path must not be a symlink or special file".to_owned(),
                ));
            }
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(UpdaterError::from_io(e, 0)),
    };

    if !exists {
        return Ok((base_path, false));
    }

    match policy {
        ExistingFilePolicy::ReuseIfVerified | ExistingFilePolicy::Overwrite => {
            Ok((base_path, true))
        }
        ExistingFilePolicy::Error => Err(UpdaterError::Storage(format!(
            "destination file '{}' already exists",
            sanitize_diagnostic_text(safe_name, 128)
        ))),
        ExistingFilePolicy::RenameUnique => {
            let (stem, ext) = split_filename_ext(safe_name);
            for counter in 1..=9999u32 {
                let candidate_name = match ext {
                    Some(e) => format!("{stem}-{counter}.{e}"),
                    None => format!("{stem}-{counter}"),
                };
                let sanitized = sanitize_asset_filename(&candidate_name)?;
                let candidate_path = dir.join(&sanitized);
                match tokio::fs::symlink_metadata(&candidate_path).await {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        return Ok((candidate_path, false));
                    }
                    Ok(meta) if meta.file_type().is_symlink() => continue,
                    Ok(_) => continue,
                    Err(e) => return Err(UpdaterError::from_io(e, 0)),
                }
            }
            Err(UpdaterError::Storage(format!(
                "could not allocate unique filename for '{}'",
                sanitize_diagnostic_text(safe_name, 128)
            )))
        }
    }
}

fn split_filename_ext(filename: &str) -> (&str, Option<&str>) {
    match filename.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => (stem, Some(ext)),
        _ => (filename, None),
    }
}

/// Atomically persists [`DownloadMetadata`] using a unique owner-only sibling temp file + rename.
pub(crate) async fn save_metadata_atomic(
    meta_path: &Path,
    metadata: &DownloadMetadata,
) -> Result<()> {
    ensure_not_symlink(meta_path).await?;
    let serialized = serde_json::to_vec_pretty(metadata).map_err(|e| {
        UpdaterError::Storage(format!("failed to serialize download metadata: {e}"))
    })?;
    if serialized.len() as u64 > MAX_METADATA_FILE_BYTES {
        return Err(UpdaterError::Storage(
            "serialized download metadata exceeds size limit".to_owned(),
        ));
    }

    let base_name = meta_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download.meta");
    let seq = UNIQUE_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(".{base_name}.{}.{seq}.tmp", std::process::id());
    let tmp_path = meta_path
        .parent()
        .map_or_else(|| PathBuf::from(&tmp_name), |p| p.join(&tmp_name));

    let mut file = create_private_file_new(&tmp_path)
        .await
        .map_err(|e| UpdaterError::from_io(e, serialized.len() as u64))?;
    if let Err(e) = file.write_all(&serialized).await {
        drop(file);
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(UpdaterError::from_io(e, serialized.len() as u64));
    }
    if let Err(e) = file.sync_all().await {
        drop(file);
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(UpdaterError::from_io(e, serialized.len() as u64));
    }
    drop(file);

    set_private_file_mode(&tmp_path).await;
    if let Err(e) = tokio::fs::rename(&tmp_path, meta_path).await {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(UpdaterError::from_io(e, serialized.len() as u64));
    }
    sync_parent_dir(meta_path).await;
    Ok(())
}

/// Loads persisted partial metadata if valid, regular (non-symlink), bounded in size,
/// and matching the requested artifact.
pub(crate) async fn load_compatible_metadata(
    dir: &Path,
    meta_path: &Path,
    url: &str,
    expected_sha256: &str,
    expected_size: Option<u64>,
) -> Option<(DownloadMetadata, PathBuf, u64)> {
    let meta_stat = require_regular_file(meta_path).await.ok()?;
    if meta_stat.len() > MAX_METADATA_FILE_BYTES {
        let _ = tokio::fs::remove_file(meta_path).await;
        return None;
    }
    let raw = tokio::fs::read(meta_path).await.ok()?;
    if reject_duplicate_json_keys(&raw).is_err() {
        let _ = tokio::fs::remove_file(meta_path).await;
        return None;
    }
    let meta: DownloadMetadata = serde_json::from_slice(&raw).ok()?;

    if meta.url != url
        || meta.expected_sha256 != expected_sha256
        || meta.expected_size != expected_size
    {
        // Incompatible stale download: remove old regular part file and metadata.
        if sanitize_asset_filename(&meta.part_filename).is_ok() {
            let old_part = dir.join(&meta.part_filename);
            if require_regular_file(&old_part).await.is_ok() {
                let _ = tokio::fs::remove_file(old_part).await;
            }
        }
        let _ = tokio::fs::remove_file(meta_path).await;
        return None;
    }

    // Ensure persisted part_filename cannot escape destination_dir or traverse symlinks.
    let safe_part = sanitize_asset_filename(&meta.part_filename).ok()?;
    let part_path = dir.join(&safe_part);
    let file_meta = require_regular_file(&part_path).await.ok()?;
    let bytes_on_disk = file_meta.len();

    if let Some(exp) = expected_size
        && bytes_on_disk > exp
    {
        // Corrupted/oversized partial file — remove immediately.
        cleanup_files(&part_path, meta_path).await;
        return None;
    }

    Some((meta, part_path, bytes_on_disk))
}

/// Scans `dir` for valid interrupted or paused partial downloads suitable for recovery.
///
/// Symlinks, oversized metadata files, corrupt metadata files, and records whose `.part`
/// file is missing/unsafe are skipped safely.
pub async fn discover_recoverable_downloads(dir: &Path) -> Result<Vec<RecoverableDownload>> {
    match tokio::fs::symlink_metadata(dir).await {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err(UpdaterError::UnsafeFilename(
                    "download directory must not be a symlink".to_owned(),
                ));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(UpdaterError::from_io(e, 0)),
    }

    let mut entries = tokio::fs::read_dir(dir)
        .await
        .map_err(|e| UpdaterError::from_io(e, 0))?;
    let mut found = Vec::new();

    while let Some(entry) = entries
        .next_entry()
        .await
        .map_err(|e| UpdaterError::from_io(e, 0))?
    {
        if found.len() >= MAX_RECOVERABLE_DOWNLOADS {
            break;
        }
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.ends_with(".part.meta") {
            continue;
        }
        let Ok(meta_stat) = require_regular_file(&path).await else {
            continue;
        };
        if meta_stat.len() > MAX_METADATA_FILE_BYTES {
            continue;
        }
        let Ok(raw) = tokio::fs::read(&path).await else {
            continue;
        };
        if reject_duplicate_json_keys(&raw).is_err() {
            continue;
        }
        let Ok(metadata) = serde_json::from_slice::<DownloadMetadata>(&raw) else {
            continue;
        };
        if sanitize_asset_filename(&metadata.part_filename).is_err() {
            continue;
        }
        if sanitize_asset_filename(&metadata.filename).is_err() {
            continue;
        }
        let part_path = dir.join(&metadata.part_filename);
        let Ok(part_meta) = require_regular_file(&part_path).await else {
            continue;
        };
        found.push(RecoverableDownload {
            metadata,
            part_path,
            meta_path: path,
            bytes_on_disk: part_meta.len(),
        });
    }

    Ok(found)
}

/// Applies [`IntegrityFailurePolicy`] to an invalid downloaded or partial file.
///
/// Refuses to follow symlinks and uses unique collision-safe quarantine filenames
/// with owner-only non-executable permissions (`0o600` on Unix).
pub(crate) async fn handle_invalid_file(
    path: &Path,
    destination_dir: &Path,
    policy: IntegrityFailurePolicy,
) -> Option<PathBuf> {
    let meta = tokio::fs::symlink_metadata(path).await.ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return None;
    }

    match policy {
        IntegrityFailurePolicy::Delete => {
            let _ = tokio::fs::remove_file(path).await;
            None
        }
        IntegrityFailurePolicy::Quarantine => {
            let qdir = destination_dir.join(".quarantine");
            if ensure_private_dir(&qdir).await.is_err() {
                let _ = tokio::fs::remove_file(path).await;
                return None;
            }
            let base = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|s| sanitize_asset_filename(s).ok())
                .unwrap_or_else(|| "invalid.bin".to_owned());
            let seq = UNIQUE_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
            let qname = format!("{base}.{}-{seq}.invalid", Utc::now().timestamp_millis());
            let qpath = qdir.join(qname);
            set_private_file_mode(path).await;
            match tokio::fs::rename(path, &qpath).await {
                Ok(()) => {
                    sync_parent_dir(&qpath).await;
                    Some(qpath)
                }
                Err(_) => {
                    let _ = tokio::fs::remove_file(path).await;
                    None
                }
            }
        }
    }
}

/// Removes a partial file and its metadata sidecar, ignoring `NotFound` and skipping symlinks.
pub(crate) async fn cleanup_files(part_path: &Path, meta_path: &Path) {
    if require_regular_file(part_path).await.is_ok() {
        let _ = tokio::fs::remove_file(part_path).await;
    }
    if require_regular_file(meta_path).await.is_ok() {
        let _ = tokio::fs::remove_file(meta_path).await;
    }
}

/// Sets owner-only non-executable permissions (`0o600` on Unix) for internal/temp/quarantined files.
pub(crate) async fn set_private_file_mode(path: &Path) {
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

/// Clears executable bits on Unix (`0o644`) so finalized verified artifacts are never executable.
pub(crate) async fn set_non_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o644);
        let _ = tokio::fs::set_permissions(path, perms).await;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

/// Atomically moves a verified regular temporary file into its final non-symlink destination.
pub(crate) async fn finalize_verified_file(
    part_path: &Path,
    final_path: &Path,
    meta_path: &Path,
    size: u64,
) -> Result<()> {
    require_regular_file(part_path).await?;
    ensure_not_symlink(final_path).await?;
    set_non_executable(part_path).await;
    tokio::fs::rename(part_path, final_path)
        .await
        .map_err(|e| UpdaterError::from_io(e, size))?;
    sync_parent_dir(final_path).await;
    if require_regular_file(meta_path).await.is_ok() {
        let _ = tokio::fs::remove_file(meta_path).await;
    }
    Ok(())
}

/// Ensures sufficient free storage space is reported by `checker` when provided.
pub(crate) fn check_storage_space(
    checker: Option<&dyn StorageSpaceChecker>,
    dir: &Path,
    required_total: Option<u64>,
    already_on_disk: u64,
) -> Result<()> {
    if let (Some(space_checker), Some(required)) = (checker, required_total) {
        let available = space_checker.available_bytes(dir)?;
        let remaining = required.saturating_sub(already_on_disk);
        if available < remaining {
            return Err(UpdaterError::InsufficientStorage {
                required: remaining,
                available,
            });
        }
    }
    Ok(())
}
