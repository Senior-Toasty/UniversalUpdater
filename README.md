# UniversalUpdater

A reusable cross-platform application update system providing one shared Rust update engine core with thin platform-specific adapters.

**Status:** Phase 2 — Rust core and modular secure download engine (`universal-updater-core`) implemented and tested. Platform adapters (Android, Flutter, Apple, desktop) are planned and **not yet implemented**.

## Architecture
- **Shared Core (`crates/universal-updater-core`, Rust 2024)**: Semantic versioning (3- and 4-part + prerelease), channel/mandatory/downgrade policies, platform/architecture asset selection, versioned signed JSON manifests (deterministic binary Ed25519 signing), GitHub Releases provider, modular secure download engine (`download/{mod,http,storage,integrity,progress}.rs`), explicit 11-state lifecycle machine, and high-level `Updater` facade.
- **Universal Themes (`themes/catalog/`)**: Separate independent module; not a dependency of the Rust updater core.

## Documentation
- [Manifest Specification (v1)](docs/MANIFEST_SPEC.md)
- [Download Engine Guide (Phase 2)](docs/DOWNLOAD_ENGINE.md)
- [API, Security, and Integration Guide](docs/API_AND_INTEGRATION.md)
- [Architecture Decision Records](docs/adr/)
- [Progress](PROGRESS.md) & [Handoff](HANDOFF.md)

## Verification
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
```

## Licensing
Orion Store is GPL-3.0. This engine is a clean-room implementation written from `ORION_FEATURES.md` and project specifications with no copied Orion Store or LokeaChess source code. See `docs/licensing-assessment.md`.
