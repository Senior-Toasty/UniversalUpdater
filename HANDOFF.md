# Handoff

## Current state
Repository created. The project is in Phase 0: architecture, licensing boundaries and source-audit planning. No updater implementation has started.

## Project objective
Create a standalone cross-platform updater SDK based on a careful analysis of Orion Store's updater behaviour, with one-app self-update as the first supported product model and a future path to multi-app/store mode.

## Key architectural questions still open
- Whether Rust is the best shared-core implementation.
- Exact sans-I/O core boundary and host adapter contracts.
- Feed specification and signed-manifest format.
- Distribution and bindings for Android/Kotlin, Flutter/Dart, iOS/Swift and desktop.
- Platform-specific capability tiers and installation constraints.
- Licensing strategy for any Orion-derived work.

## Next task
Complete Phase 0 source audit and architecture proposal. Do not begin production implementation until the licensing and architecture decisions are documented and approved.

## Required reading
- `rulestofollow.md`
- `PROGRESS.md`
- `README.md`
- `ARCHITECTURE.md`
