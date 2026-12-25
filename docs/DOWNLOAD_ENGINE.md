# Download Engine Guide (Phase 2)

## Architecture
The Phase 2 download subsystem lives inside `crates/universal-updater-core/src/download/` and integrates directly with the Phase 1 `Updater`, `VerifiedManifest`, and `UpdateStateMachine` without adding any dependencies or introducing a second update engine.

- **`download/mod.rs`**: `DownloadEngine`, `DownloadConfig`, `DownloadRequest`, `DownloadHandle`, `DownloadResult`, `CancellationToken` (distinct pause & cancel signals), and bounded concurrency via `tokio::sync::Semaphore`.
- **`download/http.rs`**: `Content-Range` strict validation (`start`, `end`, `total` bounds), `Range`/`If-Range` construction, validator comparison (`ETag`/`Last-Modified`), final redirect URL validation, and HTML error-page detection.
- **`download/storage.rs`**: Unique temporary filenames (`.<safe_name>.<download_id>.part`), atomic `.part.meta` persistence (temp + `sync_all` + rename), `ExistingFilePolicy`, `IntegrityFailurePolicy` (`Delete` / `Quarantine`), `StorageSpaceChecker`, non-executable Unix permissions (`0o644`), atomic finalization, and `discover_recoverable_downloads`.
- **`download/integrity.rs`**: Constant-time SHA-256 and exact byte-length verification bound to `VerifiedManifest`.
- **`download/progress.rs`**: `DownloadId`, `DownloadStatus`, `DownloadProgress` with smoothed speed/ETA estimation, configurable throttling (`progress_emit_interval` + `progress_min_byte_delta`), and a strict invariant guaranteeing percentage is **never `100.0` before `DownloadStatus::Verified`**.

## Configuration Defaults
| Field | Default | Purpose |
| --- | --- | --- |
| `connect_timeout` | `15s` | TCP/TLS connect timeout |
| `request_timeout` | `30s` | HTTP header wait timeout |
| `read_timeout` | `60s` | Idle wait timeout per body chunk |
| `max_asset_size` | `512 MiB` | Hard upper byte bound during streaming |
| `max_concurrent_downloads` | `2` | Upper bound enforced by semaphore |
| `progress_emit_interval` | `100ms` | Minimum interval between throttled callbacks |
| `progress_min_byte_delta` | `64 KiB` | Byte delta trigger for progress callbacks |
| `existing_file_policy` | `ReuseIfVerified` | `ReuseIfVerified`, `Overwrite`, `Error`, `RenameUnique` |
| `integrity_failure_policy` | `Delete` | `Delete` or `Quarantine` (`.quarantine/*.invalid`) |
| `url_policy` | `UrlPolicy::strict_https()` | HTTPS only, max 5 redirects, no downgrade/userinfo |

## Resume & Restart Recovery
- Only resumes when **all** hold: matching persisted metadata (`url`, `expected_sha256`, `expected_size`), existing partial file on disk with size `<= expected_size`, stored `ETag` or `Last-Modified` validator, server responds `206 Partial Content` with valid matching `Content-Range`, and remote validators have not changed.
- When a server **ignores** `Range` (returns `200 OK`) or validators change, the partial file is safely truncated and downloaded fresh from byte `0`. Never appends blindly.
- On resume, existing partial bytes are hashed sequentially before appending so the final SHA-256 digest covers byte `0..EOF`.
- **Pause vs Cancel**: `CancellationToken::pause()` / `DownloadEngine::pause(id)` / `Updater::pause_download()` ALWAYS flushes, syncs, and preserves `.part` and `.part.meta` with `status = Paused`, even if `cleanup_on_cancel == true`. Cancellation honors `cleanup_on_cancel`.
- Call `engine.recover_interrupted(dir)` or `updater.recover_interrupted_downloads()` after restart to enumerate valid recoverable partial downloads.

## Security Considerations & Error Handling
- Expected SHA-256 **must** come from a trusted `VerifiedManifest` (never unsigned release asset metadata).
- TLS certificate validation is never disabled. Redirects are validated per hop against `UrlPolicy` (max 5 hops, no HTTPS-to-HTTP downgrade, no embedded credentials, no unsupported schemes).
- HTML responses (`text/html`, `application/xhtml+xml`, or leading `<!doctype html`/`<html`) abort immediately without retry.
- Retries apply only to transient `Network`, `Timeout`, `RateLimit`, and `Server` (5xx) errors with bounded exponential backoff honoring `Retry-After`. Client errors (4xx except 408/429), integrity mismatches, security violations, pauses, and cancellations are never retried.
- Invalid downloads are deleted or moved to `.quarantine/` with non-executable permissions; the final destination path is never populated until size and SHA-256 checks succeed.

## Performance Notes
- Uses `64 KiB` `tokio::io::BufWriter` and `64 KiB` read/hash buffers, keeping memory bounded regardless of asset size.
- Progress emission is throttled so high-throughput streams do not flood UI or IPC bridges.
- Metadata flushes occur atomically on start, pause, cancel, error, and at most once per second while streaming.
- No blocking file I/O runs on Tokio executor threads.

## Known Limitations & Unsupported Server Behavior
- Servers that omit both `ETag` and `Last-Modified` cannot be safely resumed across requests; they download fresh from byte `0` on interruption.
- Parallel multi-range segmented downloading (4 concurrent byte ranges for large files) is not yet implemented.
- Host platforms must supply a `StorageSpaceChecker` (e.g., Android `StatFs`) for proactive free-space checks prior to write; otherwise exhaustion is detected via `ErrorKind::StorageFull`.
- Crash-consistent directory `fsync` after atomic rename is OS/filesystem-dependent.

## Running Tests
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
```
