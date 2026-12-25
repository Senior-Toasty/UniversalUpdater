# UniversalUpdater Manifest Specification (v1)

## Status
Implemented in `crates/universal-updater-core` (`MANIFEST_SCHEMA_VERSION = 1`).

## Wire Format
Signed manifests are UTF-8 JSON objects with `deny_unknown_fields` enforced on both the outer envelope and inner payload.

```json
{
  "payload": {
    "schema_version": 1,
    "app_id": "com.example.app",
    "version": "1.10.0",
    "channel": "stable",
    "min_supported_version": "1.5.0",
    "sequence": 42,
    "platform": "android",
    "architecture": "arm64",
    "asset_filename": "app-1.10.0-arm64.apk",
    "asset_url": "https://github.com/org/repo/releases/download/v1.10.0/app-1.10.0-arm64.apk",
    "asset_size": 12345678,
    "sha256": "<64 lowercase hex characters>",
    "published_at": "2026-06-01T10:00:00Z",
    "expires_at": "2026-06-08T10:00:00Z",
    "key_id": "release-2026-01",
    "release_notes": "Optional changelog text"
  },
  "signature": "<128 lowercase hex characters (64-byte Ed25519 signature)>"
}
```

## Deterministic Canonical Signing Bytes
Signatures are **never** computed over raw JSON text. Instead, both signing tooling and client verification serialize `payload` into a domain-separated, length-prefixed big-endian binary buffer:

1. Domain separator bytes: `UNIVERSALUPDATER-MANIFEST-V1\0` (27 bytes)
2. `schema_version`: `u32` BE
3. `app_id`: `len (u64 BE) || UTF-8 bytes`
4. `version`: `len (u64 BE) || UTF-8 canonical version string`
5. `channel`: `len (u64 BE) || UTF-8 ("stable" | "prerelease")`
6. `min_supported_version`: `0x00` if null, else `0x01 || len (u64 BE) || UTF-8`
7. `sequence`: `u64` BE
8. `platform`: `len (u64 BE) || UTF-8`
9. `architecture`: `len (u64 BE) || UTF-8`
10. `asset_filename`: `len (u64 BE) || UTF-8`
11. `asset_url`: `len (u64 BE) || UTF-8`
12. `asset_size`: `u64` BE
13. `sha256`: `len (u64 BE) || UTF-8 (64 lowercase hex)`
14. `published_at`: `seconds (i64 BE) || subsec_nanos (u32 BE)`
15. `expires_at`: `seconds (i64 BE) || subsec_nanos (u32 BE)`
16. `key_id`: `len (u64 BE) || UTF-8`
17. `release_notes`: `0x00` if null, else `0x01 || len (u64 BE) || UTF-8`

## Verification Order
1. Reject JSON bodies exceeding `policy.max_metadata_size`.
2. Reject duplicate JSON keys (including Unicode escapes), nesting deeper than `MAX_JSON_DEPTH` (64), and trailing data via `reject_duplicate_json_keys`.
3. Parse with `deny_unknown_fields`.
4. Look up `payload.key_id` in `TrustedKeyStore::get_at(key_id, now)`. Reject unknown, revoked (ID or raw key bytes), weak/small-order, or expired keys immediately.
5. Verify Ed25519 signature strictly (`verify_strict`) over `canonical_signing_bytes()` **before trusting any field**.
6. Validate `schema_version == 1`, `key_id`/`app_id` length (`<= 128`) and lack of control/BiDi chars, `release_notes` (`<= 65536` bytes, no forbidden control/BiDi chars), `Version` (`<= 256` bytes), and `expires_at > published_at`.
7. Reject expired manifests (`now >= expires_at`) and future-dated manifests beyond `policy.max_clock_skew` (using checked timestamp arithmetic).
8. Match `app_id`, `platform`, compatible `architecture`, and accepted `channel`.
9. Sanitize `asset_filename` (no separators, `..`, leading `-`, NUL, control/BiDi chars, `< > " | ? * :`, Windows reserved names, trailing `.`).
10. Validate `asset_url` via `UrlPolicy` (HTTPS only, TLS 1.2+, no embedded credentials, cloud-metadata/link-local/unspecified endpoints blocked, optional host allowlist).
11. Validate `0 < asset_size <= max_asset_size`, valid lowercase 64-char `sha256`, and `min_supported_version <= version`.
12. Enforce anti-replay watermark (`sequence > 0`, `sequence >= last_verified_sequence`; equal sequence **fails closed** unless both stored `last_verified_version` and `last_verified_sha256` are present and match identically).
13. Reject downgrades (`version < installed_version`) unless `policy.allow_downgrade == true`.

## Key Rotation & Private Key Handling
- `TrustedKeyStore` holds multiple concurrent active `key_id -> VerifyingKey` entries, optional `not_after` expiration timestamps (`add_key_with_expiry`), and permanent revocation tombstones for both key IDs and raw 32-byte public key material.
- Weak/small-order Ed25519 public keys are rejected on insertion.
- Rotate by shipping the new public key before retiring the old key, signing new manifests with the new `key_id`, then calling `revoke_key(old_id)` once superseded.
- Client builds leave the `signing` Cargo feature **disabled**. Private signing keys must never be embedded in client applications or committed to the repository.

See [docs/SECURITY.md](SECURITY.md) for the full threat model, security-control matrix, and key lifecycle guidance.
