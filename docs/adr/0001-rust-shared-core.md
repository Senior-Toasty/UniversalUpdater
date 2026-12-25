# ADR-0001: Rust 2024 Shared Update Engine Core

## Status
Accepted (Phase 1).

## Context
UniversalUpdater targets Android (Kotlin), Flutter (Dart), Apple (Swift), and desktop hosts. Duplicating version comparison, manifest verification, download resume, retry, and state-machine logic across platforms risks inconsistent security posture and divergent behavior.

## Decision
Implement the shared update engine as a pure Rust 2024 edition Cargo workspace crate (`crates/universal-updater-core`) with zero UI or theme dependencies, using `rustls-tls` for cross-platform TLS without system OpenSSL dependencies.

## Consequences
- Identical update, versioning, manifest, and security logic across all targets.
- Strict compiler safety lints (`unsafe_code = "forbid"`, no `unwrap`/`expect`/`panic` in library code).
- Native adapters stay thin and own OS-specific scheduling, secure storage, notifications, and authorized installation handoff.
- Clean-room implementation built exclusively from `ORION_FEATURES.md` and project specifications, with zero code copied from GPL-3.0 Orion Store or LokeaChess.
