//! Streaming SHA-256 and size integrity verification bound to trusted manifests.

use std::path::Path;

use crate::download::storage::{IntegrityFailurePolicy, handle_invalid_file};
use crate::error::{Result, UpdaterError};
use crate::manifest::VerifiedManifest;
use crate::security::{compute_file_sha256, verify_sha256_hex};

/// Independently verifies an already-downloaded file against a [`VerifiedManifest`].
///
/// Deletes the file if `delete_on_failure` is `true` and verification fails.
pub async fn verify_downloaded_asset(
    path: &Path,
    manifest: &VerifiedManifest,
    delete_on_failure: bool,
) -> Result<String> {
    verify_file_integrity(
        path,
        Some(manifest.payload().asset_size),
        &manifest.payload().sha256,
        if delete_on_failure {
            Some((
                path.parent().unwrap_or(path),
                IntegrityFailurePolicy::Delete,
            ))
        } else {
            None
        },
    )
    .await
}

/// Verifies a file's exact byte size (when specified) and lowercase hex SHA-256 digest
/// using constant-time comparison.
///
/// On failure, if `on_failure` is `Some((dest_dir, policy))`, deletes or quarantines the file.
pub async fn verify_file_integrity(
    path: &Path,
    expected_size: Option<u64>,
    expected_sha256: &str,
    on_failure: Option<(&Path, IntegrityFailurePolicy)>,
) -> Result<String> {
    // Validate expected digest format before touching the file.
    verify_sha256_hex(expected_sha256, expected_sha256)?;

    let meta = tokio::fs::symlink_metadata(path)
        .await
        .map_err(|e| UpdaterError::from_io(e, expected_size.unwrap_or(0)))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(UpdaterError::UnsafeFilename(
            "refusing to verify symlink or non-regular file".to_owned(),
        ));
    }

    if let Some(exp_size) = expected_size
        && meta.len() != exp_size
    {
        if let Some((dir, policy)) = on_failure {
            handle_invalid_file(path, dir, policy).await;
        }
        return Err(UpdaterError::ContentLengthMismatch {
            expected: exp_size,
            actual: meta.len(),
        });
    }

    let digest = compute_file_sha256(path).await?;
    if let Err(err) = verify_sha256_hex(expected_sha256, &digest) {
        if let Some((dir, policy)) = on_failure {
            handle_invalid_file(path, dir, policy).await;
        }
        return Err(err);
    }

    Ok(digest)
}
