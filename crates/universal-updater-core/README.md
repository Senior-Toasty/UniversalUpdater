# UniversalUpdater Core (`universal-updater-core`)

Independent Rust 2024 shared update engine for verified cross-platform application updates. Has zero dependency on Universal Themes or UI frameworks.

- **Version**: `0.1.0` (independent of Universal Themes)
- **License**: Apache-2.0
- **MSRV**: Rust `1.85`

## Quick Start

```rust
use std::sync::Arc;
use universal_updater_core::{
    Architecture, GitHubReleasesConfig, GitHubReleasesProvider, Platform, PlatformTarget,
    ReleaseChannel, TrustedKeyStore, UpdatePolicy, UpdaterBuilder, UrlPolicy, Version,
};

let target = PlatformTarget::new(Platform::Linux, Architecture::X86_64);
let provider = Arc::new(GitHubReleasesProvider::new(
    GitHubReleasesConfig::new("owner", "repo").with_url_policy(UrlPolicy::strict_https()),
)?);
let policy = UpdatePolicy {
    channel: ReleaseChannel::Stable,
    allow_downgrade: false,
    require_signed_manifest: true,
    ..UpdatePolicy::default()
};
let updater = UpdaterBuilder::new(
    "com.example.app",
    Version::parse("1.0.0")?,
    target,
    std::env::temp_dir().join("app-updates"),
)
.with_policy(policy)
.with_trusted_keys(TrustedKeyStore::new())
.with_provider(provider)
.build()?;
```

Run the included example:

```bash
cargo run -p universal-updater-core --example updater_quickstart
```

## Documentation

- [Manifest Specification](../../docs/MANIFEST_SPEC.md)
- [Download Engine Guide](../../docs/DOWNLOAD_ENGINE.md)
- [Orchestration & State Management](../../docs/ORCHESTRATION.md)
- [Release Providers](../../docs/PROVIDERS.md)
- [Security Architecture](../../docs/SECURITY.md)
- [Packaging & Distribution](../../docs/PACKAGING_AND_DISTRIBUTION.md)
