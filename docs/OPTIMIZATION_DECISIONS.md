# UniversalUpdater — Phase 11 Optimization Decisions

Each decision below records the verified bottleneck, root cause, implemented change, trade-offs, security impact, and verification status.

## Implemented Optimizations

### OPT-001: Tuned Workspace Release Profile (`/Cargo.toml`)
- **Bottleneck**: No `[profile.release]` configured (Cargo defaults: `lto = false`, `codegen-units = 16`, `strip = "none"`).
- **Change**: Added `opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`. Explicitly **kept** default `panic = "unwind"`.
- **Trade-off**: Slightly longer release compile times in exchange for smaller shipped binaries and cross-crate optimization. `panic = "abort"` was **rejected** because `universal-updater-jni` uses `std::panic::catch_unwind` across the JNI boundary.
- **Security impact**: None.
- **Status**: Statically verified; binary size delta pending Rust/NDK/Xcode build.

### OPT-002: Removed Unused `reqwest` `"json"` Feature (`crates/universal-updater-core/Cargo.toml`)
- **Bottleneck**: `reqwest` enabled `"json"` despite `0` `.json()` call sites anywhere in the workspace (all JSON parsing runs through `reject_duplicate_json_keys` + `serde_json::from_slice`).
- **Change**: Changed `features = ["json", "stream", "rustls-tls"]` to `features = ["stream", "rustls-tls"]`.
- **Trade-off**: None; removes unused feature surface.
- **Security impact**: Positive (slightly reduces compiled HTTP client code surface).
- **Status**: Statically verified (`0` `.json()` calls); dependency-count delta pending `cargo tree`.

### OPT-003: Single-Pass Lowercasing in `redact_credential_substrings` (`security.rs`)
- **Bottleneck**: `out.to_ascii_lowercase()` ran on every loop iteration, reallocating the entire string repeatedly.
- **Change**: Computed `lower` once before the loop and mirrored `replace_range` using `"[redacted]"` (identical UTF-8 byte length as `"[REDACTED]"`).
- **Trade-off**: One small temporary buffer instead of `N+1` allocations.
- **Security impact**: None (identical redaction semantics; ASCII lowercasing preserves UTF-8 byte boundaries).
- **Status**: Statically verified + covered by `diagnostic_redaction_preserves_multi_secret_scrubbing` and `bench_diagnostic_redaction`.

### OPT-004: Pre-Sized `canonical_signing_bytes` Buffer (`manifest.rs`)
- **Bottleneck**: Fixed `Vec::with_capacity(512)` forced multiple reallocations on signed manifests containing long `release_notes`.
- **Change**: Initialized capacity to `512usize.saturating_add(self.release_notes.as_ref().map_or(0, String::len))`.
- **Trade-off**: None (`release_notes` is already capped at `MAX_RELEASE_NOTES_LEN = 64 KiB`).
- **Security impact**: None (byte-for-byte identical canonical output).
- **Status**: Statically verified + covered by `canonical_signing_bytes_handles_long_release_notes_deterministically`.

### OPT-005: Stack-Allocated HTML Sniffing (`download/http.rs`)
- **Bottleneck**: `looks_like_html_body` allocated a `Vec<u8>` solely to inspect at most 16 leading non-whitespace bytes.
- **Change**: Replaced with a fixed `[u8; 16]` stack buffer.
- **Trade-off**: None.
- **Security impact**: None (identical matching behavior).
- **Status**: Statically verified.

### OPT-006: Explicit HTTP Connection Pooling & TCP Keep-Alive (`download/mod.rs`, `provider/http.rs`)
- **Bottleneck**: Neither `reqwest::Client` configured pool idle timeout, max idle connections per host, or TCP keep-alive explicitly.
- **Change**: Set `pool_idle_timeout(90s)`, `pool_max_idle_per_host(4)`, `tcp_keepalive(30s)` on both clients.
- **Trade-off**: Up to 4 idle sockets retained per host for up to 90s.
- **Security impact**: None (TLS 1.2+, `https_only`, and redirect policies unchanged).
- **Status**: Statically verified.

### OPT-007: Conditional HTTP Revalidation & Zero-Waste Error/Header Handling (`provider/http.rs`)
- **Bottleneck**: Unconditional `response.headers().clone()` ran before status and `Content-Length` checks; body grew from capacity `0`; no `304 Not Modified` helper existed for metadata checks.
- **Change**:
  - Deferred `HeaderMap::clone()` until returning a completed `2xx` or `304` response (error paths borrow `response.headers()`).
  - Preallocated response body up to `min(content_length, max_bytes, 256 KiB)`.
  - Added `ConditionalGetResponse` and `get_conditional_with_headers` (`If-None-Match` / `If-Modified-Since`) with control-character filtering; routed `get_bounded_with_headers` through it.
- **Trade-off**: Callers opting into conditional revalidation must still verify expiration and signatures on cached manifests.
- **Security impact**: None (bounded preallocation prevents untrusted `Content-Length` OOM; control-char checks prevent header injection; `304` without validators fails closed).
- **Status**: Statically verified.

### OPT-008: O(1) Idle Poll Fast Path & Zero-Subscriber Clone Avoidance (JNI/Flutter/Apple)
- **Bottleneck**: `EventBuffer::poll` scanned the entire ring buffer (up to 256 items) on every idle poll and allocated `Vec::new()` without capacity hints on active polls. Flutter/Apple collectors cloned every `EventEnvelope` even when `receiver_count() == 0`.
- **Change**: Added `if self.items.back().is_none_or(|env| env.sequence <= after_sequence)` early return, `Vec::with_capacity(limit.min(self.items.len()))`, and skipped cloning `dto` when `tx_clone.receiver_count() == 0`.
- **Trade-off**: None.
- **Security impact**: None.
- **Status**: Statically verified.

### OPT-009: Adaptive Idle Polling Backoff (Android & Apple)
- **Bottleneck**: `AndroidUpdateAdapter.kt` and `UniversalUpdater.swift` polled JNI/FFI unconditionally at 10 Hz (`100ms`) even when idle.
- **Change**: Added overflow-safe exponential backoff from the configured base interval up to `max(base, 1s)` while idle, resetting immediately on drained events (or bridge calls on Android).
- **Trade-off**: Up to `1s` wake latency if an event arrives externally during long idle periods; zero delay during active calls/downloads.
- **Security impact**: None.
- **Status**: Statically verified.

## Intentionally Rejected / Deferred Optimizations

| Idea | Reason Rejected / Deferred |
| --- | --- |
| Setting `panic = "abort"` in `[profile.release]` | Unsafe for `universal-updater-jni`, which relies on `std::panic::catch_unwind` across JNI exports. |
| Removing second SHA-256 pass on committed artifacts (`updater.rs`) | Intentional defense-in-depth verification on final committed path before exposing verified artifacts. |
| Removing periodic `1s` `.part.meta` atomic flush during downloads | Required for crash-recovery resume accuracy. |
| Changing `IO_BUFFER_BYTES` (`64 KiB`) blindly | Must be benchmarked on real mobile/desktop storage before tuning. |
| Adding `criterion` or other benchmark crates | Unnecessary dependency bloat; `std::time::Instant` harness in `perf_benchmarks_phase11.rs` provides repeatable release benchmarks with zero new crates. |
| Rewriting `rt-multi-thread` (`worker_threads(2)`) bridge runtimes to `current_thread` | Deferred until profiled on devices; current 2-thread pool prevents concurrent blocking calls from stalling event collection. |
| Parallel multi-range segmented downloads | Deferred architectural feature; keep outside Phase 11 optimization scope. |
