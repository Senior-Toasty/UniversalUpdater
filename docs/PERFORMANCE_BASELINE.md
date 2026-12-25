# UniversalUpdater — Phase 11 Performance Baseline

> **Baseline Integrity Notice**: This document was recorded **before** modifying any implementation code in Phase 11. Runtime benchmarks, CPU/RAM profiles, and compiled binary sizes could not be measured in this container because Rust, Android, Apple, and Desktop compiler toolchains are absent. No numbers are estimated or fabricated; unmeasured runtime cells are explicitly marked `Not measured (toolchain unavailable)`.

## 1. Test Environment

| Property | Measured Value |
| --- | --- |
| Operating System / Kernel | `Linux localhost 4.19.0-gvisor #1 SMP Sun Jan 10 15:06:54 PST 2016 x86_64 GNU/Linux` |
| CPU | `4` vCPUs (`model name: unknown`) |
| Total RAM | `4096 MiB` (`56 MiB` used, `3804 MiB` free/available, `0` swap) |
| Disk | `189G` total, `1.9M` used, `189G` available (`1%`) |
| Available Toolchains | `gcc` (`/usr/bin/gcc`), `node` (`/usr/local/bin/node`), `git` (`/usr/bin/git`) |
| Missing Toolchains | `rustc`, `cargo`, `clippy`, `rustfmt`, `clang`, `swift`, `xcodebuild`, `gradle`, `java` |
| Git State | Not a git repository (`git rev-parse HEAD` returned `fatal: not a git repository`) |

## 2. Build Configuration (Pre-Optimization)

- **Workspace manifest**: `/Cargo.toml` — Rust edition `2024`, resolver `3`, MSRV `1.85`, 5 crates (`universal-updater-core`, `universal-updater-jni`, `universal-updater-flutter`, `universal-updater-apple`, `universal-updater-desktop`).
- **Release profile**: **Not configured** — Cargo defaults apply (`opt-level = 3`, `lto = false`, `codegen-units = 16`, `strip = "none"`, `panic = "unwind"`).
- **Lints**: `unsafe_code = "forbid"` (overridden to `"allow"` in `universal-updater-jni` only for `unsafe(no_mangle)`), `missing_docs = "warn"`, `unwrap_used`/`expect_used`/`panic`/`todo`/`unimplemented = "deny"`.
- **Core dependencies** (`crates/universal-updater-core/Cargo.toml`):
  - `reqwest = "0.12"` (`default-features = false`, features: `["json", "stream", "rustls-tls"]`) — **finding**: `json` feature has **0** `.json()` call sites across `crates/`, `android/`, and `apple/`.
  - `tokio = "1"` (features: `["fs", "io-util", "macros", "rt", "sync", "time"]`)
  - `chrono = "0.4"` (`default-features = false`, `["clock", "serde", "std"]`)
  - `ed25519-dalek = "2.1"` (`default-features = false`, `["std"]`)
  - `serde`, `serde_json`, `sha2`, `thiserror`, `tracing`, `url`, `async-trait`
- **Bridge crates** (`jni`, `flutter`, `apple`, `desktop`): each enables `tokio` `rt-multi-thread` and spawns a 2-thread Tokio runtime per live handle (`worker_threads(2)` in `jni/src/bridge.rs:218`, `flutter/src/runtime.rs:219`, `apple/src/runtime.rs:220`).

## 3. Repository Footprint (Static Baseline)

| Metric | Measured Value |
| --- | --- |
| Source lines (`crates/`, `android/`, `apple/`, `.rs`/`.kt`/`.swift`/`.toml`, excluding `target/`) | `32,548` lines |
| Source lines excluding `.toml` | `32,321` lines |
| Largest source files | `orchestrator.rs` (2,141), `download/mod.rs` (1,222), `security_phase9.rs` (1,086), `download_engine_phase2.rs` (1,047), `orchestration_phase3.rs` (1,011), `desktop/src/linux.rs` (906), `updater.rs` (880), `security.rs` (878) |
| Workspace crates | 5 (`core`, `jni`, `flutter`, `apple`, `desktop`) |
| `reqwest::Response::json()` call sites | `0` (verified via grep across `crates/`, `android/`, `apple/`) |

## 4. Measurement Methodology & Required Baseline Metrics

Because Rust, Android, Apple, and Desktop compilers are unavailable in this container, runtime baselines are recorded below alongside the exact measurement command/method to execute on CI or native developer runners once toolchains are installed.

| Metric | Baseline Value | Status / How to Measure |
| --- | --- | --- |
| SDK initialization time | Not measured (toolchain unavailable) | `cargo test --release -p universal-updater-core --test perf_benchmarks_phase11 -- --ignored --nocapture` |
| Update-check latency | Not measured (toolchain unavailable) | Local loopback HTTP provider + conditional `304` benchmark on CI runner |
| Manifest parsing time | Not measured (toolchain unavailable) | Phase 11 benchmark harness (`parse_manifest` + `reject_duplicate_json_keys`) |
| Signature verification time | Not measured (toolchain unavailable) | Phase 11 benchmark harness (`canonical_signing_bytes` + Ed25519 verify) |
| Download throughput | Not measured (toolchain unavailable) | Release-mode local HTTP streaming download test (1 MiB / 16 MiB / 64 MiB fixtures) |
| Download memory usage (RSS) | Not measured (toolchain unavailable) | `/usr/bin/time -v` or platform profiler during large streaming download |
| Peak RAM consumption | Not measured (toolchain unavailable) | Platform profiler (Android Studio Profiler / Xcode Instruments / `/usr/bin/time -v`) |
| CPU utilization (idle & active) | Not measured (toolchain unavailable) | Idle 60s sampling across Android/Apple/Desktop adapters and active download sampling |
| Temporary storage consumption | Not measured (toolchain unavailable) | Measure `.part`, `.part.meta`, quarantine, and session files during interrupted/completed downloads |
| Final binary sizes (`.so`, `.xcframework`, desktop rlib/bin) | Not measured (toolchain unavailable) | `cargo build --release` + `ls -lh target/release/` before/after `[profile.release]` |
| Dependency count & compilation footprint | Not measured (`cargo tree` unavailable) | `cargo tree -p universal-updater-core \| wc -l` and `cargo build --release --timings` |
| Background task overhead | Static audit complete; runtime not measured | Android `eventPollIntervalMs = 100L` (10 Hz idle JNI polling), Apple `eventPollIntervalNanoseconds = 100_000_000` (10 Hz idle FFI polling) |

## 5. Identified Bottlenecks (Verified by Code Audit)

1. **Missing `[profile.release]` in `/Cargo.toml`**: Release artifacts currently build without LTO, single-codegen-unit optimization, or symbol stripping, inflating binary size for Android `.so`, Apple `.xcframework`, and desktop builds. (`panic = "unwind"` **must** be preserved because `universal-updater-jni` uses `std::panic::catch_unwind`.)
2. **Unused `reqwest` `"json"` feature (`crates/universal-updater-core/Cargo.toml:22`)**: Zero `.json()` call sites exist anywhere in the workspace; all JSON deserialization routes through `reject_duplicate_json_keys` + `serde_json::from_slice`.
3. **Repeated `to_ascii_lowercase()` allocation inside loop (`crates/universal-updater-core/src/security.rs:333`)**: `redact_credential_substrings` re-allocates a lowercased copy of the entire string on every loop iteration even when only advancing `cursor` or finishing.
4. **Per-call heap allocation in `looks_like_html_body` (`crates/universal-updater-core/src/download/http.rs:138`)**: Allocates a `Vec<u8>` solely to inspect at most 16 leading non-whitespace bytes; replaceable with a fixed `[u8; 16]` stack buffer.
5. **Unconditional `response.headers().clone()` and un-hinted `Vec::new()` in `ProviderHttpClient::get_once` (`crates/universal-updater-core/src/provider/http.rs:349, 364`)**: Clones the entire `HeaderMap` before checking HTTP status or `Content-Length`, and grows the response body vector from capacity 0 even when a valid bounded `Content-Length` is known.
6. **No explicit HTTP connection-pool / TCP keep-alive tuning (`download/mod.rs:292`, `provider/http.rs:232`)**: Neither `DownloadEngine` nor `ProviderHttpClient` configures `pool_idle_timeout`, `pool_max_idle_per_host`, or `tcp_keepalive`.
7. **No conditional HTTP revalidation (`ETag`/`Last-Modified` → `If-None-Match`/`If-Modified-Since`) in `ProviderHttpClient` (`provider/http.rs`)**: `download/http.rs` already extracts validators, but `provider/http.rs` has no `304 Not Modified` conditional GET helper for metadata checks.
8. **Under-sized `canonical_signing_bytes` buffer (`crates/universal-updater-core/src/manifest.rs:80`)**: Pre-allocates a flat 512 bytes regardless of `release_notes` length, causing avoidable reallocations on long signed changelogs.
9. **Linear idle scan and un-hinted `Vec::new()` in `EventBuffer::poll` (`jni/src/bridge.rs:100`, `flutter/src/runtime.rs:100`, `apple/src/runtime.rs:100`)**: Every idle poll scans the entire `VecDeque` (up to 256 events) even when `items.back().sequence <= after_sequence`, and allocates `Vec::new()` without capacity hints when events are present.
10. **Unconditional `dto.clone()` in event collector (`flutter/src/runtime.rs:234`, `apple/src/runtime.rs:235`)**: Clones every `EventEnvelope` for `broadcast::Sender::send` even when `receiver_count() == 0` (common polling mode).
11. **Constant 10 Hz idle polling on mobile/Apple adapters (`AndroidUpdateAdapter.kt:54, 90`, `UniversalUpdater.swift:69`)**: Polls across JNI/FFI every `100ms` unconditionally even when no update operation is active or events are arriving, increasing idle CPU wakeups and battery drain.
12. **Double full-file SHA-256 verification on verified download path (`updater.rs` + `download/mod.rs`)**: Intentional defense-in-depth trade-off documented rather than removed — `DownloadEngine` hashes while streaming and `updater.rs` re-verifies the committed path before surfacing a verified artifact.
13. **Periodic `.part.meta` flush/atomic write every 1s (`download/mod.rs:1122-1128`)**: Intentional crash-recovery durability trade-off; kept intact to prevent losing resume progress on unexpected termination.
