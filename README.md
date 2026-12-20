# UniversalUpdater

A reusable cross-platform application update system designed to provide one consistent update pipeline across the applications we build.

**Status:** Phase 0 — architecture and source audit.

## Vision

Extract the updater capabilities of [Orion Store](https://github.com/RookieEnough/Orion-Store) into an independent SDK that can be integrated into applications built with Kotlin, Flutter/Dart, Swift and desktop technologies.

The initial product scope is **one application updating itself**, while the architecture must leave a clear path to multi-application/store mode later.

## Architecture direction

A shared, platform-independent update decision core with platform-specific adapters for networking, storage, scheduling, notifications and installation. Rust is a candidate for the shared core, not a final decision until the architecture review is complete.

Platform capabilities differ. The SDK must expose capability-aware behaviour rather than promise identical installation privileges everywhere.

## Development rules

Read `rulestofollow.md`, `HANDOFF.md`, `PROGRESS.md` and `ARCHITECTURE.md` before making changes. Do not begin implementation until Phase 0 decisions are documented and approved.

## Licensing

Orion Store is GPL-3.0. No source code may be copied, ported or adapted until the licensing strategy and obligations have been assessed and documented. See `docs/licensing-assessment.md` when available.

## Project status

See [PROGRESS.md](PROGRESS.md) for the current phase and [HANDOFF.md](HANDOFF.md) for the next task.
