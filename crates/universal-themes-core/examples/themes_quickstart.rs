//! Real quickstart example demonstrating the independent Universal Themes SDK.
//!
//! Run with:
//! ```text
//! cargo run -p universal-themes-core --example themes_quickstart
//! ```

use universal_themes_core::{Color, HostAppearance, NO_WAY_HOME_ID, NoWayHomeMode, ThemeCatalog};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let catalog = ThemeCatalog::load_embedded()?;
    println!("Loaded {} base themes.", catalog.list_themes().len());

    // Retrieve a built-in theme directly.
    if let Some(mint) = catalog.get("mint_club") {
        println!(
            "Built-in '{}' primary={} background={}",
            mint.name,
            mint.primary.to_hex(),
            mint.background.to_hex()
        );
    }

    // Migrate a legacy ID using the checked-in 38-key deduplication map.
    let legacy = "palette_crimson_web";
    let migrated = catalog.migrate_id(legacy);
    println!("Migrated legacy ID '{legacy}' -> '{migrated}'");

    // Resolve No Way Home across System (Light/Dark), Light, Dark, and Third variants.
    for (label, mode, host) in [
        (
            "SYSTEM (light host)",
            NoWayHomeMode::System,
            HostAppearance::Light,
        ),
        (
            "SYSTEM (dark host)",
            NoWayHomeMode::System,
            HostAppearance::Dark,
        ),
        (
            "THIRD (custom dark on red)",
            NoWayHomeMode::Third,
            HostAppearance::Light,
        ),
    ] {
        let resolved = catalog.resolve(NO_WAY_HOME_ID, mode, host)?;
        println!(
            "No Way Home [{label}]: is_dark={} primary={} background={} surface={}",
            resolved.is_dark,
            resolved.primary.to_hex(),
            resolved.background.to_hex(),
            resolved.surface.to_hex()
        );
    }

    // Check WCAG contrast for white text on Third-mode red background.
    let third = catalog.resolve(NO_WAY_HOME_ID, NoWayHomeMode::Third, HostAppearance::Light)?;
    let ratio = Color::parse_hex("#FFFFFF")?.contrast_ratio(third.background);
    println!("Third-mode white-on-red contrast: {ratio:.2}:1");

    Ok(())
}
