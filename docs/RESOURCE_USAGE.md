# UniversalUpdater — Resource Usage Profile

> Exact runtime RSS, disk peak, CPU%, and binary sizes require Rust, Android, Apple, and Desktop toolchains not present in this container (see `docs/PERFORMANCE_BASELINE.md`). All values below describe the **bounded, enforced limits and structural resource characteristics** verified directly in source code.

## 1. Memory (RAM) Characteristics

| Subsystem | Bound / Allocation Behavior | Source |
| --- | --- | --- |
| Streaming downloads | Constant-memory chunked streaming via `64 KiB` `BufWriter` (`IO_BUFFER_BYTES`); full artifact is never buffered in RAM | `crates/universal-updater-core/src/download/mod.rs` |
| File SHA-256 hashing | Streaming `64 KiB` buffer | `crates/universal-updater-core/src/security.rs` |
| HTTP metadata response preallocation | Capped at `min(content_length, max_bytes, 256 KiB)` (`MAX_BODY_PREALLOC_BYTES`) so untrusted `Content-Length` cannot trigger OOM | `crates/universal-updater-core/src/provider/http.rs` |
| JSON nesting guard | Streaming `DuplicateKeyGuard` rejects nesting deeper than `MAX_JSON_DEPTH = 64` | `crates/universal-updater-core/src/security.rs` |
| Manifest release notes | Bounded by `MAX_RELEASE_NOTES_LEN = 64 KiB` | `crates/universal-updater-core/src/manifest.rs` |
| Tracked downloads | Bounded to `MAX_TRACKED_DOWNLOADS = 256` with terminal-task eviction | `crates/universal-updater-core/src/download/mod.rs` |
| Event buffers (JNI/Flutter/Apple) | Default capacity `256`, clamped to `1..=4096`; O(1) idle fast path returns empty `Vec` with zero heap allocation | `crates/universal-updater-{jni/src/bridge,flutter/src/runtime,apple/src/runtime}.rs` |
| Broadcast event fan-out (Flutter/Apple) | Skips `EventEnvelope` clone when `receiver_count() == 0` | `crates/universal-updater-{flutter,apple}/src/runtime.rs` |
| Tokio bridge runtimes | Dedicated `multi_thread` runtime with `worker_threads(2)` per live handle (`uu-jni-rt`, `uu-flutter-rt`, `uu-apple-rt`) | `crates/universal-updater-{jni,flutter,apple}` |

## 2. Network & Connection Pool Resources

| Client | Pool Idle Timeout | Max Idle / Host | TCP Keep-Alive | TLS / Redirects |
| --- | --- | --- | --- | --- |
| `DownloadEngine` | `90s` | `4` | `30s` | TLS 1.2+, `https_only` policy, bounded redirects |
| `ProviderHttpClient` | `90s` | `4` | `30s` | TLS 1.2+, `https_only` policy, manual bounded redirects with cross-origin auth stripping |

- **Conditional HTTP (`304 Not Modified`)**: `ProviderHttpClient::get_conditional_with_headers` supports `If-None-Match` and `If-Modified-Since` with control-character filtering so providers can avoid transferring unchanged metadata bodies.

## 3. Storage & Cleanup Policies

- **SDK-managed temporary files**: Unique `.part` files plus atomic `.part.meta` sidecars inside the configured destination directory.
- **Checkpoint durability**: `.part.meta` is flushed and atomically updated at most once per `1s` during active downloads to preserve crash-resume progress without per-chunk fsync overhead.
- **Invalid/corrupt artifacts**: Handled according to `IntegrityFailurePolicy` (`Delete` or unique-filename `Quarantine`) strictly within the SDK-managed directory.
- **Session persistence**: Bounded to `MAX_SESSION_ENTRIES = 1024` and `MAX_SESSION_FILE_BYTES`; expired/corrupt sessions are cleaned explicitly via `cleanup_expired_sessions()`.
- **Safety guarantee**: Cleanup never deletes active in-use files, the only verified recovery copy, or user files outside SDK-managed directories.

## 4. Background Polling & CPU Overhead

| Platform Adapter | Active Poll Interval | Idle Backoff Cap | Reset Trigger |
| --- | --- | --- | --- |
| Android (`AndroidUpdateAdapter.kt`) | `eventPollIntervalMs` (default `100ms`) | `max(eventPollIntervalMs, 1000ms)` | Any drained event or `runBridgeCall` |
| Apple (`UniversalUpdater.swift`) | `eventPollIntervalNanoseconds` (default `100ms`) | `max(eventPollIntervalNanoseconds, 1s)` | Any drained event |
| Desktop (`universal-updater-desktop`) | Event-driven via `EventSubscription` (no busy-wait poll loop) | N/A | N/A |

## 5. Binary Size & Build Footprint

- Workspace `[profile.release]` sets `opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, preserving default `panic = "unwind"` for JNI `catch_unwind` safety.
- Unused `reqwest` `"json"` feature removed from `universal-updater-core`.
- Actual `.so`, `.xcframework`, and desktop release binary sizes remain pending CI compilation on hosts with Rust, Android NDK, and Xcode toolchains.
