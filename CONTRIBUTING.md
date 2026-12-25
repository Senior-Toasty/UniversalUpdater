# Contributing

Thank you for contributing to UniversalUpdater and Universal Themes.

## Principles

1. **Preserve SDK independence**: Never add dependencies between `universal-updater*` and `universal-themes*`.
2. **Never weaken security controls**: Keep Ed25519 strict verification, SHA-256 checks, TLS 1.2+, HTTPS-only defaults, anti-replay, downgrade protection, and duplicate-key JSON rejection intact.
3. **Never alter theme palette values casually**: `themes/catalog/*.json` is canonical. Always run `node scripts/validate-packages.mjs` after touching catalog files.
4. **No secrets or keys**: Never commit signing keys, API tokens, or credentials.
5. **Respect workspace lints**: Rust code forbids `unsafe_code` (except JNI exports), denies `unwrap_used`/`expect_used`/`panic`/`todo`/`unimplemented`, and warns on `missing_docs`.

## Verification Before Opening a PR

```bash
node scripts/validate-packages.mjs
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo doc --workspace --no-deps
```
