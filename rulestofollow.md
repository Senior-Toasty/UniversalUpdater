# Rules to Follow

These rules apply to every contributor and coding agent working in UniversalUpdater.

## Before coding
1. Read this file, `HANDOFF.md`, `PROGRESS.md`, `README.md` and relevant architecture/specification documents.
2. Inspect the existing implementation and repository structure before changing anything.
3. Understand the full affected flow and its dependencies.
4. Check the current branch, working tree and recent commits.
5. Do not assume requirements, APIs, platform permissions or licensing terms.

## Implementation
- Preserve existing working functionality unless an approved requirement says otherwise.
- Prefer root-cause fixes over workarounds.
- Keep shared policy separate from platform-specific execution.
- Do not couple the SDK to any one application, package name, repository or UI.
- No placeholders, fake implementations, simulated success paths or nonfunctional controls.
- Do not silently reduce Orion feature parity.
- Do not bypass operating-system security or installation consent requirements.
- Treat release feeds, mirrors and downloaded artifacts as untrusted until verified.
- Handle cancellation, process death, retries, partial downloads and corrupted state.
- Keep APIs documented and maintainable.
- Add tests for behaviour and regression cases.

## Licensing and security
- Do not copy or adapt Orion source until the licensing path is approved.
- Preserve required attribution and licence notices.
- Never commit secrets, signing keys, tokens or private credentials.
- Design publisher verification, key rotation, downgrade policy and rollback protections explicitly.

## Validation
- Build affected targets.
- Run relevant unit, integration and platform tests.
- Run formatting and static analysis where configured.
- Fix failures caused by the changes before declaring completion.
- Report environmental blockers honestly; never claim an unrun check passed.

## Git and delivery
- Do not create new branches unless explicitly requested.
- Do not force-push or rewrite history.
- Keep commits focused and descriptive.
- Update `PROGRESS.md` and `HANDOFF.md` when work changes project state.
- Do not mark a phase complete until its acceptance criteria and tests pass.
- Never remove a feature or documentation file without explicit approval.
