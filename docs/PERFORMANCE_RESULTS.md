# UniversalUpdater — Phase 11 Performance Results

> **Measurement Honesty Notice**: This container lacks `rustc`, `cargo`, `clippy`, `rustfmt`, `clang`, `swift`, `xcodebuild`, `gradle`, and `java`. Accordingly, every **before/after runtime timing, RSS memory measurement, CPU percentage, throughput rate, and compiled binary size** is explicitly recorded as `Pending toolchain runner`. Static code-level verification and complexity/allocation reductions are verified directly against the source tree.

## 1. Summary of Verified Code-Level Changes

| Area | Optimization Applied | Expected Effect (Static Analysis) | Runtime Measurement |
| --- | --- | --- | --- |
| Release build profile (`Cargo.toml`) | Added `[profile.release]` (`opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, keeping default `panic = "unwind"` for JNI `catch_unwind`) | Smaller `.so` / `.xcframework` / desktop binaries and cross-crate optimization without breaking JNI panic safety | Pending toolchain runner |
| Dependency footprint (`crates/universal-updater-core/Cargo.toml`) | Removed unused `reqwest` `"json"` feature (`0` `.json()` call sites across workspace) | Smaller dependency graph / reduced compile footprint and binary size | Pending toolchain runner (`cargo tree` unavailable) |
| Credential redaction (`crates/universal-updater-core/src/security.rs`) | Moved `to_ascii_lowercase()` outside loop and mirrored `replace_range` in place | Eliminates `O(n)` whole-string heap reallocation per match/iteration (`N+1` → `1` allocation) | Pending toolchain runner (`bench_diagnostic_redaction`) |
| Canonical manifest signing (`crates/universal-updater-core/src/manifest.rs`) | Sized `Vec::with_capacity(512 + release_notes.len())` | Eliminates buffer growth reallocations for signed manifests with long release notes | Pending toolchain runner (`bench_manifest_parse_canonical_and_verify`) |
| Download HTML error sniffing (`crates/universal-updater-core/src/download/http.rs`) | Replaced `Vec<u8>` with fixed `[u8; 16]` stack buffer in `looks_like_html_body` | Eliminates 1 heap allocation per binary stream first-chunk inspection | Pending toolchain runner |
| HTTP client pooling (`download/mod.rs`, `provider/http.rs`) | Added `pool_idle_timeout(90s)`, `pool_max_idle_per_host(4)`, `tcp_keepalive(30s)` | Explicit connection reuse and keep-alive across update checks and downloads | Pending toolchain runner |
| HTTP metadata response path (`provider/http.rs`) | Deferred `HeaderMap::clone()` past status and `Content-Length` checks; capped `Vec::with_capacity` at `min(content_length, max_bytes, 256 KiB)` | Zero `HeaderMap` clones on redirects/errors/oversized responses; fewer body reallocations without OOM risk | Pending toolchain runner |
| Conditional HTTP revalidation (`provider/http.rs`) | Added `ConditionalGetResponse` & `get_conditional_with_headers` (`If-None-Match` / `If-Modified-Since`, `304 Not Modified`) with control-char validation | Enables zero-body revalidation when providers pass validators (does not bypass manifest expiry or signature checks) | Pending toolchain runner |
| Bridge event polling (`jni/src/bridge.rs`, `flutter/src/runtime.rs`, `apple/src/runtime.rs`) | O(1) idle fast path (`items.back().sequence <= after_sequence`) and `Vec::with_capacity(limit.min(items.len()))` | Eliminates full ring-buffer scan (up to 256 items) on every idle poll; fewer `Vec` reallocations on active polls | Pending toolchain runner |
| Bridge event fan-out (`flutter/src/runtime.rs`, `apple/src/runtime.rs`) | Skip `EventEnvelope` clone when `broadcast::Sender::receiver_count() == 0` | Eliminates 1 deep struct clone per emitted event in polling mode | Pending toolchain runner |
| Mobile/Apple idle polling (`AndroidUpdateAdapter.kt`, `UniversalUpdater.swift`) | Adaptive exponential idle backoff (`100ms` active → up to `1000ms` idle, overflow-safe, resets immediately on events or bridge calls) | Reduces idle JNI/FFI poll wakeups up to ~10× while keeping active-operation responsiveness at configured base interval | Pending toolchain runner |

## 2. Static Verification Executed

| Check | Result |
| --- | --- |
| Balanced delimiter check (11 modified/created `.rs`, `.kt`, `.swift` files, char-literal aware) | Passed (`0` errors) |
| `[profile.release]` unwinding invariant (`Cargo.toml`) | Passed (`panic = "abort"` absent; `panic = "unwind"` default preserved) |
| Unused `reqwest` `"json"` feature removal | Passed (`0` `.json()` call sites across `crates/`, `android/`, `apple/`) |
| TLS/HTTPS/pool invariants (`download/mod.rs`, `provider/http.rs`) | Passed (`TLS_1_2`, `https_only`, `pool_idle_timeout` present) |
| Forbidden panic/unsafe scan (`crates/*/src/`) | Passed (`0` matches outside `unsafe(no_mangle)`/`unsafe fn`/comments) |
| Preview server check (`node scripts/preview-docs.mjs --check`) | Passed (exit `0`; note: `target/doc` not built yet, fallback enabled) |

## 3. Repeatable Benchmark Suite Added

Added `/crates/universal-updater-core/tests/perf_benchmarks_phase11.rs` using zero external dependencies (`std::time::Instant` and `std::hint::black_box`):

- **Fast non-ignored regression checks**:
  - `diagnostic_redaction_preserves_multi_secret_scrubbing`
  - `canonical_signing_bytes_handles_long_release_notes_deterministically`
- **Ignored release-mode benchmarks** (run on CI/native Rust host):
  ```bash
  cargo test --release -p universal-updater-core --test perf_benchmarks_phase11 -- --ignored --nocapture
  ```
  - `bench_version_parse_and_compare`
  - `bench_manifest_parse_canonical_and_verify` (duplicate-key check + parse + canonicalization + Ed25519 verify)
  - `bench_diagnostic_redaction`
  - `bench_streaming_file_sha256_16mib`

## 4. Pending Runtime Verification Commands

Run on hosts with Rust, Android SDK/NDK, and macOS/Xcode toolchains before beginning Phase 12:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo test --release -p universal-updater-core --test perf_benchmarks_phase11 -- --ignored --nocapture
cargo tree -p universal-updater-core | wc -l
cargo build --release --workspace
```
