# Changelog — UniversalUpdater SDK

All notable changes to the independent `UniversalUpdater` SDK packages are documented here.
Versioning follows Semantic Versioning independently from `Universal Themes`.

## [0.1.0] — Unreleased

- Core update engine (`universal-updater-core`): SemVer/4-part versions, policies, Ed25519 signed v1 manifests, GitHub/GitLab/Generic HTTPS/Self-Hosted providers, streaming download engine with resume/recovery, 14-state lifecycle machine, and durable session store.
- Platform integrations: Android JNI + Kotlin/Compose (`io.universalupdater:*`), Flutter FRB bridge (`universal-updater-flutter` + `universal_updater` contract package), Apple UniFFI/SPM (`UniversalUpdater` / `UniversalUpdaterUI`), and Desktop (`universal-updater-desktop`).
- Phases 9–10 security hardening and independent audit remediation.
- Phase 11 performance optimizations (`[profile.release]` keeping unwinding, unused `reqwest` `"json"` feature removed, connection pooling, conditional `304`, reduced allocations, adaptive idle polling backoff).
- Phase 12 independent packaging metadata, Maven publishing blocks, quickstart example, and release-artifact staging workflow.
