//! Conformance tests verifying the exact 84-theme Universal Themes catalogue,
//! migration map, board-colour derivation, No Way Home variants, and WCAG contrast.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use universal_themes_core::{
    Color, EXPECTED_BUILT_IN_THEMES, EXPECTED_SHIPPED_PALETTES, EXPECTED_TOTAL_BASE_THEMES,
    HostAppearance, NO_WAY_HOME_ID, NoWayHomeMode, ThemeCatalog, ThemeSource, resolve_palette_slug,
};

#[test]
fn catalog_preserves_exact_84_base_themes_and_categories() {
    let catalog = ThemeCatalog::load_embedded().unwrap();
    let themes = catalog.list_themes();
    assert_eq!(themes.len(), EXPECTED_TOTAL_BASE_THEMES);

    let shipped = themes
        .iter()
        .filter(|t| t.source == ThemeSource::ShippedPalette)
        .count();
    let built_in = themes
        .iter()
        .filter(|t| t.source == ThemeSource::BuiltIn)
        .count();
    assert_eq!(shipped, EXPECTED_SHIPPED_PALETTES);
    assert_eq!(built_in, EXPECTED_BUILT_IN_THEMES);

    assert_eq!(catalog.filter_by_category("Named").len(), 9);
    assert_eq!(catalog.filter_by_category("Duo/Gradient").len(), 55);
    assert_eq!(catalog.filter_by_category("Special").len(), 3);
    assert_eq!(catalog.filter_by_category("Train/Transit").len(), 11);
    assert_eq!(catalog.filter_by_category("Cool").len(), 2); // 1 shipped + Sky Mist built-in
    assert_eq!(catalog.filter_by_category("Warm").len(), 2); // 1 shipped + Sunny Oak built-in
    assert_eq!(catalog.filter_by_category("Active").len(), 1); // Mint Club
    assert_eq!(catalog.filter_by_category("Playful").len(), 1); // Coral Clay
}

#[test]
fn built_in_themes_match_exact_hex_tokens() {
    let catalog = ThemeCatalog::load_embedded().unwrap();
    let mint = catalog.get("mint_club").unwrap();
    assert_eq!(mint.primary.to_hex(), "#00523E");
    assert_eq!(mint.grid_tokens.dark_square.to_hex(), "#94C9B1");

    let sky = catalog.get("sky_mist").unwrap();
    assert_eq!(sky.primary.to_hex(), "#003EA9");
    assert_eq!(sky.background.to_hex(), "#E6EEFF");

    let oak = catalog.get("sunny_oak").unwrap();
    assert_eq!(oak.background.to_hex(), "#FFF4C2");

    let coral = catalog.get("coral_clay").unwrap();
    assert_eq!(coral.grid_tokens.dark_square.to_hex(), "#FFDAD3");
}

#[test]
fn slug_and_migration_resolution_are_exact() {
    let catalog = ThemeCatalog::load_embedded().unwrap();
    assert_eq!(resolve_palette_slug("Coastal Edit"), "palette_coastal_edit");
    assert_eq!(resolve_palette_slug("!!!"), "palette_palette");
    assert_eq!(catalog.migration_map().len(), 38);
    assert_eq!(catalog.migrate_id("palette_crimson_web"), NO_WAY_HOME_ID);
    assert_eq!(
        catalog.get("palette_crimson_web").unwrap().id,
        NO_WAY_HOME_ID
    );
}

#[test]
fn no_way_home_variants_and_system_resolution_match_spec() {
    let catalog = ThemeCatalog::load_embedded().unwrap();

    let sys_light = catalog
        .resolve(NO_WAY_HOME_ID, NoWayHomeMode::System, HostAppearance::Light)
        .unwrap();
    assert!(!sys_light.is_dark);
    assert_eq!(sys_light.active_variant, Some(NoWayHomeMode::Light));
    assert_eq!(sys_light.primary.to_hex(), "#E72020");
    assert_eq!(sys_light.background.to_hex(), "#FFD9C9");

    let sys_dark = catalog
        .resolve(NO_WAY_HOME_ID, NoWayHomeMode::System, HostAppearance::Dark)
        .unwrap();
    assert!(sys_dark.is_dark);
    assert_eq!(sys_dark.active_variant, Some(NoWayHomeMode::Dark));
    assert_eq!(sys_dark.background.to_hex(), "#000000");

    let third = catalog
        .resolve(NO_WAY_HOME_ID, NoWayHomeMode::Third, HostAppearance::Light)
        .unwrap();
    assert!(third.is_dark);
    assert_eq!(third.active_variant, Some(NoWayHomeMode::Third));
    assert_eq!(third.background.to_hex(), "#E72020");
    assert_eq!(third.primary.to_hex(), "#223057");
    assert_eq!(third.text.to_hex(), "#FFFFFF");

    // Verify all 5 composited Third-mode WCAG >= 4.5:1 contrast acceptance checks.
    let extras = third.variant_extras.unwrap();
    let white = Color::parse_hex("#FFFFFF").unwrap();
    let red = third.background;
    let navy = third.surface;
    let spider = extras
        .emblem_fill
        .unwrap()
        .with_alpha(extras.emblem_fill_alpha);
    let spider_over_red = spider.composite_over(red);
    let navy_surface = navy.with_alpha(extras.surface_alpha);
    let surface_over_red = navy_surface.composite_over(red);
    let surface_over_spider = navy_surface.composite_over(Color::parse_hex("#000000").unwrap());

    assert!(white.contrast_ratio(red) >= 4.5);
    assert!(spider_over_red.contrast_ratio(red) >= 4.5);
    assert!(white.contrast_ratio(surface_over_red) >= 4.5);
    assert!(white.contrast_ratio(surface_over_spider) >= 4.5);
    assert!(
        third
            .grid_tokens
            .light_square
            .contrast_ratio(third.grid_tokens.dark_square)
            >= 4.5
    );
}

#[test]
fn snapshot_export_and_import_round_trip() {
    let catalog = ThemeCatalog::load_embedded().unwrap();
    let json = catalog.export_snapshot_json().unwrap();
    let imported = ThemeCatalog::import_snapshot_json(&json).unwrap();
    assert_eq!(imported.themes.len(), EXPECTED_TOTAL_BASE_THEMES);
    assert_eq!(imported.dedup_map.len(), 38);
}

#[test]
fn snapshot_import_rejects_oversized_and_duplicate_ids() {
    let oversized = " ".repeat(4 * 1024 * 1024 + 1);
    assert!(ThemeCatalog::import_snapshot_json(&oversized).is_err());

    let catalog = ThemeCatalog::load_embedded().unwrap();
    let mut snapshot =
        ThemeCatalog::import_snapshot_json(&catalog.export_snapshot_json().unwrap()).unwrap();
    if let Some(first) = snapshot.themes.first().cloned() {
        snapshot.themes.push(first);
    }
    let dup_json = serde_json::to_string(&snapshot).unwrap();
    assert!(ThemeCatalog::import_snapshot_json(&dup_json).is_err());
}
