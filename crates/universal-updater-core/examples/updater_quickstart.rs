//! Real quickstart example demonstrating UniversalUpdater initialization,
//! provider registration, policy configuration, event subscription, and cancellation.
//!
//! Run with:
//! ```text
//! cargo run -p universal-updater-core --example updater_quickstart
//! ```
//! Note: No network request is issued by default so the example runs cleanly offline.

use std::sync::Arc;

use universal_updater_core::{
    Architecture, CancellationToken, GitHubReleasesConfig, GitHubReleasesProvider, Platform,
    PlatformTarget, ReleaseChannel, TrustedKeyStore, UpdatePolicy, UpdaterBuilder, UrlPolicy,
    Version,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let target = PlatformTarget::new(Platform::Linux, Architecture::X86_64);
    let installed = Version::parse("1.0.0")?;
    let download_dir = std::env::temp_dir().join("universal-updater-example");

    let policy = UpdatePolicy {
        channel: ReleaseChannel::Stable,
        allow_downgrade: false,
        require_signed_manifest: true,
        ..UpdatePolicy::default()
    };

    let gh_config = GitHubReleasesConfig::new("Senior-Toasty", "UniversalUpdater")
        .with_url_policy(UrlPolicy::strict_https());
    let provider = Arc::new(GitHubReleasesProvider::new(gh_config)?);

    // Replace with your production Ed25519 public key before verifying signed manifests.
    let trusted_keys = TrustedKeyStore::new();

    let updater = UpdaterBuilder::new("com.example.app", installed, target, download_dir)
        .with_policy(policy)
        .with_url_policy(UrlPolicy::strict_https())
        .with_trusted_keys(trusted_keys)
        .with_provider(provider)
        .build()?;

    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    let providers = runtime.block_on(updater.list_providers());

    let _events = updater.subscribe();
    let cancel_token = CancellationToken::new();
    cancel_token.cancel();

    println!(
        "Updater initialized cleanly (providers: {providers:?}, token cancelled: {}).",
        cancel_token.is_cancelled()
    );
    Ok(())
}
