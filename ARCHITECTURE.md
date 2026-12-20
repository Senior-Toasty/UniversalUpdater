# Architecture

## Status
Draft — design only. This document records the current direction, not a final technical commitment.

## Product model
The first release targets one application updating itself. Data structures and interfaces should permit a later multi-application mode without forcing a rewrite.

## Architectural principle
Use one shared update-policy pipeline with platform adapters. The core should describe decisions and required actions; host platforms should perform operations that depend on their runtime, lifecycle, permissions or operating-system APIs.

## Candidate shared-core responsibilities
- Version parsing and ordering.
- Update eligibility and channel policy.
- Feed and release metadata models.
- Asset selection policy.
- Manifest and signature verification.
- State-machine transitions.
- Capability-independent update decisions.

## Candidate host-adapter responsibilities
- HTTP transport and authentication.
- Persistent storage.
- Download execution and resume.
- Scheduling and background execution.
- Notifications and UI.
- Staging and installation.
- Platform permissions and capability reporting.

## Platform reality
A common pipeline does not mean identical installation capability. Android installation, iOS distribution and desktop replacement/relaunch have different operating-system constraints. The SDK must report capabilities and expose honest outcomes rather than promise universal silent installation.

## Candidate technology
Rust is under consideration for a shared core. It is not approved yet. Compare it against Kotlin Multiplatform and a specification-first approach before committing.

## Security baseline
Treat network sources and mirrors as untrusted transport. Design signed update metadata, artifact hashes, expiry, key rotation, downgrade protection and recovery before production implementation.

## Licensing gate
Orion Store is GPL-3.0. No copying or derivative implementation is permitted until the project has a documented, approved compliance strategy. A clean-room behavioural specification or separate licensing permission may be required.

## Decisions
No final architecture decisions have been approved yet. Record material decisions in `docs/adr/` with context, options, consequences and status.
