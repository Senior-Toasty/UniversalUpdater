# ADR-0002: Versioned Manifest with Deterministic Binary Ed25519 Signatures

## Status
Accepted (Phase 1).

## Context
Signing raw JSON text creates verification ambiguities across languages and serializers due to key ordering, whitespace, escaping, and numeric formatting.

## Decision
Use a versioned JSON envelope (`schema_version = 1`, `deny_unknown_fields`) whose Ed25519 signature covers a domain-separated, length-prefixed big-endian binary encoding of every payload field (`UNIVERSALUPDATER-MANIFEST-V1\0`). Include `key_id`, `sequence`, `published_at`, `expires_at`, `min_supported_version`, `asset_size`, and lowercase hex `sha256` inside the signed payload.

## Consequences
- Signature verification is deterministic across Rust, Kotlin, Swift, and Dart tooling.
- Key rotation and revocation work cleanly via `TrustedKeyStore`.
- Replay, substitution, expiry, and downgrade attacks are blocked before downloads or state updates occur.
- Signing APIs are feature-gated behind `signing` so client builds omit signing helpers.
