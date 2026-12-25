# UniversalUpdater SDK: Architecture Brief

Establish the architecture clearly before implementation.

## First
Read `rulestofollow.md`, `HANDOFF.md`, `PROGRESS.md`, `README.md`, `ARCHITECTURE.md`, any `docs/`, and `LOKEACHESS_REFERENCE.md` (source files, one per heading).

Then explain the proposed architecture, list unresolved decisions and present a phased implementation plan.

**Do not code until I review and approve it.**

## Technology decisions
Record these as ADRs in `docs/adr/`.

1. **Rust:** shared updater core for version checking, manifest parsing, downloads, verification, update state and other platform-independent logic.
2. **JSON:** shared theme and palette definitions, independent of the updater engine.
3. **Native adapters:** Kotlin (Android) and Swift (iOS). Dart only if Flutter is actually required.

## Themes
- Reuse LokeaChess palettes where appropriate.
- Create a versioned theme specification.
- Define themes once, never per platform.
- Keep exact colors and contrast: export resolved values from the original Kotlin code (all modes) instead of reimplementing it.
- UI rendering stays native.
- The SDK never depends on LokeaChess.

## Bundling
I will use this in most of my apps. Ship the updater and themes from one repo, under one version, addable as one dependency, with separate modules inside.

## Requirements
- The Rust core has no UI or theme dependencies.
- Reusable, production quality.
- No unnecessary languages or dependencies.
- Treat downloads and feeds as untrusted: signed manifests, hashes, downgrade protection.
- Do not copy updater code from LokeaChess or Orion Store (GPL-3.0) without an approved licensing plan.

## Cover in your proposal
- Rust to Kotlin/Swift bindings (for example UniFFI)
- Whether Rust or the host platform does networking and storage
- What the iOS adapter does, since iOS cannot install updates the way Android can
- Manifest format, signing and key rotation
- Exact tool and dependency versions to lock
- SDK license and distribution method

## Updater behavior
Follow `ORION_FEATURES.md`. Do not open `Orion-Store-main.zip`.
