//! Shared desktop security primitives: path sanitization, containment checks,
//! owner-only non-executable temporary files, pre-handoff SHA-256 re-verification,
//! XML/systemd escaping, and safe executable lookup.

use std::fs::{self, File, OpenOptions};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::Utc;
use universal_updater_core::{
    VerifiedUpdateArtifact, compute_file_sha256, sanitize_asset_filename, verify_sha256_hex,
};

use crate::error::{DesktopError, DesktopResult};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Validates that `app_id` is safe for use as a single app-private directory component.
pub fn sanitize_app_id(app_id: &str) -> DesktopResult<String> {
    let trimmed = app_id.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err(DesktopError::UnsafePath(
            "app_id must be 1..=128 characters".to_owned(),
        ));
    }
    if trimmed != app_id {
        return Err(DesktopError::UnsafePath(
            "app_id must not have leading or trailing whitespace".to_owned(),
        ));
    }
    if trimmed.contains("..") || trimmed.ends_with('.') {
        return Err(DesktopError::UnsafePath(
            "app_id contains path traversal sequence or trailing dot".to_owned(),
        ));
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err(DesktopError::UnsafePath(
            "app_id may contain only ASCII alphanumeric, '.', '-', or '_'".to_owned(),
        ));
    }
    let stem = trimmed
        .split('.')
        .next()
        .unwrap_or(trimmed)
        .to_ascii_lowercase();
    if WINDOWS_RESERVED_NAMES.contains(&stem.as_str()) {
        return Err(DesktopError::UnsafePath(format!(
            "app_id '{trimmed}' uses a reserved device name"
        )));
    }
    Ok(trimmed.to_owned())
}

/// Validates and returns a safe task/unit identifier usable in Windows Task Scheduler
/// and systemd user unit names.
pub fn sanitize_unit_name(name: &str) -> DesktopResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 96 {
        return Err(DesktopError::Validation(
            "task/unit name must be 1..=96 characters".to_owned(),
        ));
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err(DesktopError::UnsafePath(
            "task/unit name may contain only ASCII alphanumeric, '.', '-', or '_'".to_owned(),
        ));
    }
    if trimmed.contains("..") {
        return Err(DesktopError::UnsafePath(
            "task/unit name must not contain '..'".to_owned(),
        ));
    }
    Ok(trimmed.to_owned())
}

/// Creates `dir` (and parents) with restrictive owner-only permissions (`0o700` on Unix).
pub fn ensure_private_directory(dir: &Path) -> DesktopResult<()> {
    if let Ok(meta) = fs::symlink_metadata(dir)
        && meta.file_type().is_symlink()
    {
        return Err(DesktopError::UnsafePath(format!(
            "refusing to use symlinked directory '{}'",
            dir.display()
        )));
    }
    fs::create_dir_all(dir).map_err(|e| {
        DesktopError::Io(format!(
            "failed to create private directory '{}': {e}",
            dir.display()
        ))
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = fs::Permissions::from_mode(0o700);
        fs::set_permissions(dir, perms).map_err(|e| {
            DesktopError::Io(format!(
                "failed to restrict permissions on '{}': {e}",
                dir.display()
            ))
        })?;
    }
    Ok(())
}

/// Owner-only, non-executable temporary file removed on drop unless persisted.
pub struct SecureTempFile {
    path: PathBuf,
    file: Option<File>,
    persist: bool,
}

impl SecureTempFile {
    /// Returns the filesystem path of this temporary file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns a mutable reference to the open underlying [`File`].
    pub fn file_mut(&mut self) -> DesktopResult<&mut File> {
        self.file
            .as_mut()
            .ok_or_else(|| DesktopError::Io("temporary file handle already closed".to_owned()))
    }

    /// Marks the file as persisted so it is not deleted when dropped.
    pub fn persist(mut self) -> PathBuf {
        self.persist = true;
        self.path.clone()
    }
}

impl Drop for SecureTempFile {
    fn drop(&mut self) {
        self.file.take();
        if !self.persist {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Creates a unique, owner-only (`0o600` on Unix), non-executable temporary file
/// strictly inside `dir` using `create_new(true)` (never following pre-existing symlinks).
pub fn create_private_temp_file(
    dir: &Path,
    prefix: &str,
    suffix: &str,
) -> DesktopResult<SecureTempFile> {
    ensure_private_directory(dir)?;
    let safe_prefix = sanitize_unit_name(prefix)?;
    let safe_suffix = if suffix.is_empty() {
        String::new()
    } else {
        sanitize_asset_filename(suffix)
            .map_err(|e| DesktopError::UnsafePath(format!("unsafe temp suffix: {e}")))?
    };

    let canonical_dir = fs::canonicalize(dir).map_err(|e| {
        DesktopError::Io(format!(
            "failed to canonicalize temp dir '{}': {e}",
            dir.display()
        ))
    })?;

    for _ in 0..16 {
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
        let ts = Utc::now().timestamp_nanos_opt().unwrap_or(0);
        let filename = format!(
            "{safe_prefix}-{}-{ts:x}-{counter}{safe_suffix}",
            std::process::id()
        );
        sanitize_asset_filename(&filename)
            .map_err(|e| DesktopError::UnsafePath(format!("unsafe generated temp name: {e}")))?;

        let candidate = canonical_dir.join(&filename);
        if candidate.parent() != Some(canonical_dir.as_path()) {
            return Err(DesktopError::UnsafePath(
                "generated temp path escaped target directory".to_owned(),
            ));
        }

        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }

        match opts.open(&candidate) {
            Ok(file) => {
                return Ok(SecureTempFile {
                    path: candidate,
                    file: Some(file),
                    persist: false,
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(DesktopError::Io(format!(
                    "failed to create secure temp file: {e}"
                )));
            }
        }
    }

    Err(DesktopError::Io(
        "exhausted retries creating unique secure temp file".to_owned(),
    ))
}

/// Validates that `candidate` is an existing regular non-symlink file strictly
/// contained inside `allowed_root`.
pub fn validate_contained_regular_file(
    candidate: &Path,
    allowed_root: &Path,
) -> DesktopResult<PathBuf> {
    if candidate.as_os_str().is_empty() {
        return Err(DesktopError::UnsafePath(
            "artifact path is empty".to_owned(),
        ));
    }
    if candidate
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(DesktopError::UnsafePath(
            "artifact path must not contain '..' components".to_owned(),
        ));
    }

    let sym_meta = fs::symlink_metadata(candidate).map_err(|e| {
        DesktopError::UnsafePath(format!(
            "failed to inspect artifact '{}': {e}",
            candidate.display()
        ))
    })?;
    if sym_meta.file_type().is_symlink() {
        return Err(DesktopError::UnsafePath(
            "refusing to hand off symlinked artifact".to_owned(),
        ));
    }
    if !sym_meta.is_file() {
        return Err(DesktopError::UnsafePath(
            "artifact path is not a regular file".to_owned(),
        ));
    }

    let canon_root = fs::canonicalize(allowed_root).map_err(|e| {
        DesktopError::UnsafePath(format!(
            "failed to canonicalize allowed root '{}': {e}",
            allowed_root.display()
        ))
    })?;
    let canon_file = fs::canonicalize(candidate).map_err(|e| {
        DesktopError::UnsafePath(format!(
            "failed to canonicalize artifact '{}': {e}",
            candidate.display()
        ))
    })?;

    if !canon_file.starts_with(&canon_root) {
        return Err(DesktopError::SecurityPolicy(
            "refusing to hand off artifact outside updater-owned storage".to_owned(),
        ));
    }

    Ok(canon_file)
}

/// Re-verifies containment, symlink safety, exact file size, and SHA-256 digest
/// immediately before handing off a [`VerifiedUpdateArtifact`] to the OS.
pub async fn verify_artifact_integrity_before_handoff(
    artifact: &VerifiedUpdateArtifact,
    allowed_root: &Path,
) -> DesktopResult<PathBuf> {
    sanitize_asset_filename(&artifact.filename).map_err(|e| {
        DesktopError::UnsafePath(format!("unsafe artifact filename in descriptor: {e}"))
    })?;

    let canon_path = validate_contained_regular_file(&artifact.path, allowed_root)?;
    if canon_path.file_name() != Some(std::ffi::OsStr::new(&artifact.filename)) {
        return Err(DesktopError::HandoffRejected(
            "verified artifact filename does not match descriptor".to_owned(),
        ));
    }
    let meta = tokio::fs::metadata(&canon_path)
        .await
        .map_err(|e| DesktopError::Io(format!("failed to stat verified artifact: {e}")))?;
    if meta.len() != artifact.size {
        return Err(DesktopError::HandoffRejected(format!(
            "artifact size mismatch before handoff: expected {} bytes, found {} bytes",
            artifact.size,
            meta.len()
        )));
    }

    let actual_sha = compute_file_sha256(&canon_path)
        .await
        .map_err(DesktopError::Core)?;
    verify_sha256_hex(&artifact.sha256, &actual_sha).map_err(|err| {
        DesktopError::HandoffRejected(format!("artifact SHA-256 verification failed: {err}"))
    })?;

    Ok(canon_path)
}

/// Escapes untrusted text for safe insertion into XML element bodies and quoted attributes.
#[must_use]
pub fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

/// Quotes a single `ExecStart` argument safely for systemd unit files.
pub fn systemd_quote_exec(arg: &str) -> DesktopResult<String> {
    if arg.contains('\0') || arg.contains('\r') || arg.contains('\n') {
        return Err(DesktopError::UnsafePath(
            "systemd ExecStart argument contains forbidden control character".to_owned(),
        ));
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    for ch in arg.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '%' => out.push_str("%%"),
            '$' => out.push_str("$$"),
            c => out.push(c),
        }
    }
    out.push('"');
    Ok(out)
}

/// Searches `PATH` safely without invoking a shell and returns the first regular executable file.
#[must_use]
pub fn find_executable_in_path(program: &str) -> Option<PathBuf> {
    if program.is_empty() || program.contains('/') || program.contains('\\') {
        return None;
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        if !dir.is_absolute() {
            continue;
        }
        let candidate = dir.join(program);
        if let Ok(meta) = fs::metadata(&candidate)
            && meta.is_file()
        {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if meta.permissions().mode() & 0o111 == 0 {
                    continue;
                }
            }
            return Some(candidate);
        }
    }
    None
}
