//! Universal Themes SDK shared Rust core.
//!
//! Completely independent from `universal-updater-*` crates. Loads, validates,
//! migrates, resolves, and exports the canonical **84-base-theme catalogue**
//! (80 shipped palettes + 4 built-in themes) and exact **No Way Home**
//! Light, Dark, Third, and System variants with WCAG contrast computation.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Exact raw JSON for the 80 shipped palettes.
const PALETTES_JSON: &str = include_str!("../catalog/palettes.json");
/// Exact raw JSON for the 4 built-in themes.
const BUILT_IN_JSON: &str = include_str!("../catalog/built_in_palettes.json");
/// Exact raw JSON for the 38-entry legacy ID migration map.
const DEDUP_MAP_JSON: &str = include_str!("../catalog/palette_dedup_map.json");
/// Exact raw JSON for the No Way Home Light/Dark/Third/System variants.
const NO_WAY_HOME_JSON: &str = include_str!("../catalog/no_way_home_variants.json");

/// Expected number of shipped palettes in `palettes.json`.
pub const EXPECTED_SHIPPED_PALETTES: usize = 80;
/// Expected number of built-in themes in `built_in_palettes.json`.
pub const EXPECTED_BUILT_IN_THEMES: usize = 4;
/// Expected total number of base themes (`80 + 4 = 84`).
pub const EXPECTED_TOTAL_BASE_THEMES: usize = EXPECTED_SHIPPED_PALETTES + EXPECTED_BUILT_IN_THEMES;
/// Stable ID of the No Way Home base theme.
pub const NO_WAY_HOME_ID: &str = "palette_no_way_home";

/// Errors returned by Universal Themes catalogue loading, parsing, or lookup.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ThemeError {
    /// A hex color string failed `#RRGGBB` / `#AARRGGBB` parsing.
    #[error("invalid color hex '{value}': {reason}")]
    InvalidColor {
        /// Original color literal.
        value: String,
        /// Validation failure explanation.
        reason: &'static str,
    },
    /// A JSON catalogue payload could not be parsed or serialized.
    #[error("theme JSON error: {0}")]
    Json(String),
    /// A catalogue violated count, uniqueness, or schema invariants.
    #[error("invalid theme catalogue: {0}")]
    InvalidCatalog(String),
    /// Requested theme ID (even after migration resolution) was not found.
    #[error("unknown theme id '{0}'")]
    ThemeNotFound(String),
}

/// Convenience result alias for Universal Themes operations.
pub type Result<T> = std::result::Result<T, ThemeError>;

/// Parsed 8-bit ARGB color token (`#RRGGBB` or `#AARRGGBB`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Color {
    /// Alpha channel (`0..=255`, `255` for opaque `#RRGGBB`).
    pub a: u8,
    /// Red channel (`0..=255`).
    pub r: u8,
    /// Green channel (`0..=255`).
    pub g: u8,
    /// Blue channel (`0..=255`).
    pub b: u8,
}

impl Color {
    /// Creates a color from explicit ARGB bytes.
    #[must_use]
    pub const fn from_argb(a: u8, r: u8, g: u8, b: u8) -> Self {
        Self { a, r, g, b }
    }

    /// Parses `#RRGGBB` (opaque alpha `0xFF`) or `#AARRGGBB`.
    pub fn parse_hex(input: &str) -> Result<Self> {
        let trimmed = input.trim();
        let hex = trimmed
            .strip_prefix('#')
            .ok_or_else(|| ThemeError::InvalidColor {
                value: trimmed.to_owned(),
                reason: "must start with '#'",
            })?;
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ThemeError::InvalidColor {
                value: trimmed.to_owned(),
                reason: "contains non-hex characters",
            });
        }
        match hex.len() {
            6 => {
                let r = parse_hex_byte(&hex[0..2])?;
                let g = parse_hex_byte(&hex[2..4])?;
                let b = parse_hex_byte(&hex[4..6])?;
                Ok(Self { a: 0xFF, r, g, b })
            }
            8 => {
                let a = parse_hex_byte(&hex[0..2])?;
                let r = parse_hex_byte(&hex[2..4])?;
                let g = parse_hex_byte(&hex[4..6])?;
                let b = parse_hex_byte(&hex[6..8])?;
                Ok(Self { a, r, g, b })
            }
            _ => Err(ThemeError::InvalidColor {
                value: trimmed.to_owned(),
                reason: "expected #RRGGBB or #AARRGGBB",
            }),
        }
    }

    /// Formats the color as uppercase `#RRGGBB` when opaque, otherwise `#AARRGGBB`.
    #[must_use]
    pub fn to_hex(self) -> String {
        if self.a == 0xFF {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("#{:02X}{:02X}{:02X}{:02X}", self.a, self.r, self.g, self.b)
        }
    }

    /// Formats the color as uppercase `#AARRGGBB` unconditionally.
    #[must_use]
    pub fn to_argb_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}{:02X}", self.a, self.r, self.g, self.b)
    }

    /// Returns a copy with `alpha` (`0.0..=1.0`, clamped) applied.
    #[must_use]
    pub fn with_alpha(self, alpha: f64) -> Self {
        let clamped = alpha.clamp(0.0, 1.0);
        Self {
            a: (clamped * 255.0).round() as u8,
            ..self
        }
    }

    /// Calculates WCAG 2.x sRGB relative luminance (`0.0..=1.0`).
    ///
    /// Uses the exact threshold `0.03928` documented in `docs/THEMES_SDK_SPEC.md`.
    #[must_use]
    pub fn relative_luminance(self) -> f64 {
        fn linear(channel: u8) -> f64 {
            let c = f64::from(channel) / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    /// Composites `self` over an opaque `background` using standard source-over alpha blending.
    #[must_use]
    pub fn composite_over(self, background: Self) -> Self {
        let alpha = f64::from(self.a) / 255.0;
        let inv = 1.0 - alpha;
        let blend = |fg: u8, bg: u8| -> u8 {
            ((f64::from(fg) * alpha) + (f64::from(bg) * inv))
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Self {
            a: 0xFF,
            r: blend(self.r, background.r),
            g: blend(self.g, background.g),
            b: blend(self.b, background.b),
        }
    }

    /// Computes the WCAG contrast ratio (`1.0..=21.0`) between two opaque colors.
    #[must_use]
    pub fn contrast_ratio(self, other: Self) -> f64 {
        let l1 = self.relative_luminance();
        let l2 = other.relative_luminance();
        let (lighter, darker) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (lighter + 0.05) / (darker + 0.05)
    }
}

fn parse_hex_byte(slice: &str) -> Result<u8> {
    u8::from_str_radix(slice, 16).map_err(|_| ThemeError::InvalidColor {
        value: slice.to_owned(),
        reason: "invalid hex byte",
    })
}

impl TryFrom<String> for Color {
    type Error = ThemeError;

    fn try_from(value: String) -> Result<Self> {
        Self::parse_hex(&value)
    }
}

impl From<Color> for String {
    fn from(value: Color) -> Self {
        value.to_hex()
    }
}

/// Origin of a base theme record inside the canonical catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeSource {
    /// One of the 80 shipped palettes from `palettes.json`.
    ShippedPalette,
    /// One of the 4 built-in themes from `built_in_palettes.json`.
    BuiltIn,
}

/// Host application appearance used when resolving [`NoWayHomeMode::System`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostAppearance {
    /// Light host appearance.
    #[default]
    Light,
    /// Dark host appearance.
    Dark,
}

/// Appearance mode selector for No Way Home (never counted as extra base themes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NoWayHomeMode {
    /// Follow host application appearance (`Light` or `Dark`).
    #[default]
    System,
    /// Explicit No Way Home Light variant.
    Light,
    /// Explicit No Way Home Dark variant (pure `#000000` background).
    Dark,
    /// Explicit No Way Home Third custom dark variant over `#E72020` red background.
    Third,
}

/// Optional generic high-contrast/grid surface roles (derived deterministically for the 80 JSON palettes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceGridTokens {
    /// Lighter square / alternating surface token.
    pub light_square: Color,
    /// Darker square / alternating surface token.
    pub dark_square: Color,
    /// Highlight / accent indicator token.
    pub highlight: Color,
}

/// Canonical base theme record in the 84-theme catalogue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeDefinition {
    /// Stable unique identifier (e.g., `palette_no_way_home`, `mint_club`).
    pub id: String,
    /// Human-readable display name.
    pub name: String,
    /// Source category label (`Named`, `Duo/Gradient`, `Special`, `Train/Transit`, `Cool`, `Warm`, `Active`, `Playful`).
    pub category: String,
    /// Source provenance (`shipped_palette` or `built_in`).
    pub source: ThemeSource,
    /// Primary brand/interactive token.
    pub primary: Color,
    /// Accent/highlight token.
    pub accent: Color,
    /// Primary background token.
    pub background: Color,
    /// Elevated/card surface token.
    pub surface: Color,
    /// Foreground/body text token.
    pub text: Color,
    /// Alternating grid surface tokens (explicit for built-ins, derived for shipped palettes).
    pub grid_tokens: SurfaceGridTokens,
    /// Optional source metadata note (`_meta`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<String>,
}

/// Resolved alpha and auxiliary tokens emitted for No Way Home variants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VariantExtras {
    /// Card/surface opacity (`0.78`).
    pub surface_alpha: f64,
    /// Button opacity (`0.86`).
    pub button_alpha: f64,
    /// Optional foreground/spider emblem color override.
    pub emblem_fill: Option<Color>,
    /// Emblem fill alpha.
    pub emblem_fill_alpha: f64,
    /// Emblem outline alpha.
    pub emblem_outline_alpha: f64,
    /// Optional web/pattern color override.
    pub pattern_color: Option<Color>,
    /// Pattern backdrop alpha.
    pub pattern_backdrop_alpha: f64,
    /// Last-move/primary highlight alpha.
    pub last_move_alpha: f64,
    /// Selection highlight alpha.
    pub selection_alpha: f64,
    /// Legal-destination / secondary highlight alpha.
    pub legal_destination_alpha: f64,
    /// Coordinate/caption color over light surface.
    pub label_on_light: Color,
    /// Coordinate/caption color over dark surface.
    pub label_on_dark: Color,
    /// Primary piece/icon outline color.
    pub piece_outline: Color,
    /// Alternate dark piece/icon outline color.
    pub dark_piece_outline: Color,
    /// Optional light piece/icon fill color (Third mode).
    pub white_piece_fill: Option<Color>,
    /// Optional dark piece/icon fill color (Third mode).
    pub black_piece_fill: Option<Color>,
    /// Optional outline alpha (Third mode).
    pub outline_alpha: Option<f64>,
    /// Optional outline-variant alpha (Third mode).
    pub outline_variant_alpha: Option<f64>,
    /// Optional `onPrimary` token override (Third mode).
    pub on_primary: Option<Color>,
    /// Optional `onSurface` token override (Third mode).
    pub on_surface: Option<Color>,
    /// Optional `onSurfaceVariant` token override (Third mode).
    pub on_surface_variant: Option<Color>,
    /// Optional `onBackground` token override (Third mode).
    pub on_background: Option<Color>,
    /// Optional `inverseSurface` token override (Third mode).
    pub inverse_surface: Option<Color>,
    /// Optional `inverseOnSurface` token override (Third mode).
    pub inverse_on_surface: Option<Color>,
    /// Optional `inversePrimary` token override (Third mode).
    pub inverse_primary: Option<Color>,
}

/// Fully resolved theme tokens ready to be rendered by any platform adapter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedTheme {
    /// Stable canonical base theme ID (post-migration).
    pub id: String,
    /// Display name.
    pub name: String,
    /// Category label.
    pub category: String,
    /// Indicates whether the resolved appearance uses a dark color scheme.
    pub is_dark: bool,
    /// Active No Way Home variant mode when `id == palette_no_way_home`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_variant: Option<NoWayHomeMode>,
    /// Primary color token.
    pub primary: Color,
    /// Accent color token.
    pub accent: Color,
    /// Background color token.
    pub background: Color,
    /// Surface color token.
    pub surface: Color,
    /// Primary text color token.
    pub text: Color,
    /// Grid/alternating surface tokens.
    pub grid_tokens: SurfaceGridTokens,
    /// Optional variant alpha and contrast metadata (populated for No Way Home variants).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant_extras: Option<VariantExtras>,
}

/// Exact No Way Home variant bundle deserialized from `no_way_home_variants.json`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawNoWayHomeBundle {
    palette_id: String,
    light: RawNwhLightDark,
    dark: RawNwhLightDark,
    third: RawNwhThird,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawNwhBoardBase {
    light_square: String,
    dark_square: String,
    highlight: String,
    last_move_alpha: f64,
    selection_alpha: f64,
    legal_destination_alpha: f64,
    coordinate_on_light: String,
    coordinate_on_dark: String,
    piece_outline: String,
    black_piece_outline: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawNwhLightDark {
    primary: String,
    accent: String,
    background: String,
    surface: String,
    text: String,
    #[serde(default)]
    web: Option<String>,
    board: RawNwhBoardBase,
    surface_alpha: f64,
    button_alpha: f64,
    spider_fill_alpha: f64,
    spider_outline_alpha: f64,
    web_backdrop_alpha: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawNwhThirdBoard {
    light_square: String,
    dark_square: String,
    highlight: String,
    last_move_alpha: f64,
    selection_alpha: f64,
    legal_destination_alpha: f64,
    coordinate_on_light: String,
    coordinate_on_dark: String,
    white_piece_fill: String,
    black_piece_fill: String,
    piece_outline: String,
    black_piece_outline: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawNwhThird {
    is_dark: bool,
    primary: String,
    accent: String,
    background: String,
    surface: String,
    text: String,
    board: RawNwhThirdBoard,
    surface_alpha: f64,
    button_alpha: f64,
    spider_fill: String,
    spider_fill_alpha: f64,
    spider_outline_alpha: f64,
    web_color: String,
    web_backdrop_alpha: f64,
    outline_alpha: f64,
    outline_variant_alpha: f64,
    on_primary: String,
    on_surface: String,
    on_surface_variant: String,
    on_background: String,
    inverse_surface: String,
    inverse_on_surface: String,
    inverse_primary: String,
}

#[derive(Debug, Clone, Deserialize)]
struct RawShippedPalette {
    #[serde(default)]
    id: Option<String>,
    name: String,
    category: String,
    primary: String,
    accent: String,
    background: String,
    surface: String,
    text: String,
    #[serde(default, rename = "_meta")]
    meta: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawBuiltInBoard {
    light_square: String,
    dark_square: String,
    highlight: String,
}

#[derive(Debug, Clone, Deserialize)]
struct RawBuiltInPalette {
    id: String,
    name: String,
    category: String,
    primary: String,
    accent: String,
    background: String,
    surface: String,
    text: String,
    board: RawBuiltInBoard,
}

/// Serializable export snapshot for app-independent catalogue import/export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeCatalogSnapshot {
    /// Catalogue schema version.
    pub schema_version: u32,
    /// All base theme definitions (84 in the canonical catalogue).
    pub themes: Vec<ThemeDefinition>,
    /// Legacy-to-canonical ID migration aliases (38 in the canonical catalogue).
    pub dedup_map: BTreeMap<String, String>,
}

/// Canonical Universal Themes catalogue holding all 84 base themes, the 38-key
/// migration map, and the exact No Way Home Light/Dark/Third variant rules.
#[derive(Debug, Clone)]
pub struct ThemeCatalog {
    themes: Vec<ThemeDefinition>,
    by_id: BTreeMap<String, usize>,
    dedup_map: BTreeMap<String, String>,
    nwh_bundle: RawNoWayHomeBundle,
}

impl ThemeCatalog {
    /// Loads and validates the embedded canonical 84-theme catalogue.
    pub fn load_embedded() -> Result<Self> {
        let shipped: Vec<RawShippedPalette> =
            serde_json::from_str(PALETTES_JSON).map_err(|e| ThemeError::Json(e.to_string()))?;
        let built_in: Vec<RawBuiltInPalette> =
            serde_json::from_str(BUILT_IN_JSON).map_err(|e| ThemeError::Json(e.to_string()))?;
        let dedup_map: BTreeMap<String, String> =
            serde_json::from_str(DEDUP_MAP_JSON).map_err(|e| ThemeError::Json(e.to_string()))?;
        let nwh_bundle: RawNoWayHomeBundle =
            serde_json::from_str(NO_WAY_HOME_JSON).map_err(|e| ThemeError::Json(e.to_string()))?;

        if shipped.len() != EXPECTED_SHIPPED_PALETTES {
            return Err(ThemeError::InvalidCatalog(format!(
                "expected {EXPECTED_SHIPPED_PALETTES} shipped palettes, found {}",
                shipped.len()
            )));
        }
        if built_in.len() != EXPECTED_BUILT_IN_THEMES {
            return Err(ThemeError::InvalidCatalog(format!(
                "expected {EXPECTED_BUILT_IN_THEMES} built-in themes, found {}",
                built_in.len()
            )));
        }
        if nwh_bundle.palette_id != NO_WAY_HOME_ID {
            return Err(ThemeError::InvalidCatalog(format!(
                "expected No Way Home id '{NO_WAY_HOME_ID}', found '{}'",
                nwh_bundle.palette_id
            )));
        }

        let mut themes = Vec::with_capacity(EXPECTED_TOTAL_BASE_THEMES);
        let mut by_id = BTreeMap::new();
        let mut seen = BTreeSet::new();

        for raw in shipped {
            let id = raw
                .id
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| resolve_palette_slug(&raw.name));
            let primary = Color::parse_hex(&raw.primary)?;
            let accent = Color::parse_hex(&raw.accent)?;
            let background = Color::parse_hex(&raw.background)?;
            let surface = Color::parse_hex(&raw.surface)?;
            let text = Color::parse_hex(&raw.text)?;
            let grid_tokens = derive_grid_tokens(primary, accent, background, surface);
            insert_unique(
                &mut themes,
                &mut by_id,
                &mut seen,
                ThemeDefinition {
                    id,
                    name: raw.name,
                    category: raw.category,
                    source: ThemeSource::ShippedPalette,
                    primary,
                    accent,
                    background,
                    surface,
                    text,
                    grid_tokens,
                    meta: raw.meta,
                },
            )?;
        }

        for raw in built_in {
            let primary = Color::parse_hex(&raw.primary)?;
            let accent = Color::parse_hex(&raw.accent)?;
            let background = Color::parse_hex(&raw.background)?;
            let surface = Color::parse_hex(&raw.surface)?;
            let text = Color::parse_hex(&raw.text)?;
            let grid_tokens = SurfaceGridTokens {
                light_square: Color::parse_hex(&raw.board.light_square)?,
                dark_square: Color::parse_hex(&raw.board.dark_square)?,
                highlight: Color::parse_hex(&raw.board.highlight)?,
            };
            insert_unique(
                &mut themes,
                &mut by_id,
                &mut seen,
                ThemeDefinition {
                    id: raw.id,
                    name: raw.name,
                    category: raw.category,
                    source: ThemeSource::BuiltIn,
                    primary,
                    accent,
                    background,
                    surface,
                    text,
                    grid_tokens,
                    meta: None,
                },
            )?;
        }

        if themes.len() != EXPECTED_TOTAL_BASE_THEMES {
            return Err(ThemeError::InvalidCatalog(format!(
                "expected {EXPECTED_TOTAL_BASE_THEMES} total themes, found {}",
                themes.len()
            )));
        }
        if !by_id.contains_key(NO_WAY_HOME_ID) {
            return Err(ThemeError::InvalidCatalog(format!(
                "missing required '{NO_WAY_HOME_ID}' theme"
            )));
        }
        for (legacy, target) in &dedup_map {
            if !by_id.contains_key(target) {
                return Err(ThemeError::InvalidCatalog(format!(
                    "migration alias '{legacy}' points to missing theme '{target}'"
                )));
            }
        }

        Ok(Self {
            themes,
            by_id,
            dedup_map,
            nwh_bundle,
        })
    }

    /// Returns all base themes in canonical catalogue order (84 items).
    #[must_use]
    pub fn list_themes(&self) -> &[ThemeDefinition] {
        &self.themes
    }

    /// Returns base themes matching a category name (case-sensitive canonical label).
    #[must_use]
    pub fn filter_by_category(&self, category: &str) -> Vec<&ThemeDefinition> {
        self.themes
            .iter()
            .filter(|t| t.category == category)
            .collect()
    }

    /// Returns the legacy-to-canonical ID migration map (38 entries).
    #[must_use]
    pub fn migration_map(&self) -> &BTreeMap<String, String> {
        &self.dedup_map
    }

    /// Resolves a legacy theme ID through the migration map, returning the ID unchanged
    /// when no alias exists.
    #[must_use]
    pub fn migrate_id<'a>(&'a self, raw_id: &'a str) -> &'a str {
        self.dedup_map
            .get(raw_id)
            .map(String::as_str)
            .unwrap_or(raw_id)
    }

    /// Retrieves a base theme definition by exact or migrated identifier.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&ThemeDefinition> {
        let canonical = self.migrate_id(id);
        self.by_id
            .get(canonical)
            .and_then(|&idx| self.themes.get(idx))
    }

    /// Resolves a theme by ID (with migration), applying No Way Home variant rules
    /// when `id` resolves to [`NO_WAY_HOME_ID`].
    pub fn resolve(
        &self,
        id: &str,
        mode: NoWayHomeMode,
        host_appearance: HostAppearance,
    ) -> Result<ResolvedTheme> {
        let canonical = self.migrate_id(id);
        let def = self
            .get(canonical)
            .ok_or_else(|| ThemeError::ThemeNotFound(id.to_owned()))?;

        if def.id == NO_WAY_HOME_ID {
            return self.resolve_no_way_home(def, mode, host_appearance);
        }

        let is_dark = def.background.relative_luminance() < 0.25;
        Ok(ResolvedTheme {
            id: def.id.clone(),
            name: def.name.clone(),
            category: def.category.clone(),
            is_dark,
            active_variant: None,
            primary: def.primary,
            accent: def.accent,
            background: def.background,
            surface: def.surface,
            text: def.text,
            grid_tokens: def.grid_tokens.clone(),
            variant_extras: None,
        })
    }

    /// Exports the base catalogue and migration map as pretty JSON.
    pub fn export_snapshot_json(&self) -> Result<String> {
        let snapshot = ThemeCatalogSnapshot {
            schema_version: 1,
            themes: self.themes.clone(),
            dedup_map: self.dedup_map.clone(),
        };
        serde_json::to_string_pretty(&snapshot).map_err(|e| ThemeError::Json(e.to_string()))
    }

    /// Parses and validates an exported [`ThemeCatalogSnapshot`] JSON document.
    pub fn import_snapshot_json(raw_json: &str) -> Result<ThemeCatalogSnapshot> {
        const MAX_SNAPSHOT_BYTES: usize = 4 * 1024 * 1024;
        if raw_json.len() > MAX_SNAPSHOT_BYTES {
            return Err(ThemeError::InvalidCatalog(format!(
                "snapshot exceeds maximum size of {MAX_SNAPSHOT_BYTES} bytes"
            )));
        }
        let snapshot: ThemeCatalogSnapshot =
            serde_json::from_str(raw_json).map_err(|e| ThemeError::Json(e.to_string()))?;
        let mut seen = BTreeSet::new();
        for theme in &snapshot.themes {
            if theme.id.trim().is_empty() {
                return Err(ThemeError::InvalidCatalog(
                    "snapshot contains a theme with an empty id".to_owned(),
                ));
            }
            if !seen.insert(theme.id.as_str()) {
                return Err(ThemeError::InvalidCatalog(format!(
                    "duplicate theme id '{}' in snapshot",
                    theme.id
                )));
            }
        }
        for (legacy, target) in &snapshot.dedup_map {
            if !seen.contains(target.as_str()) {
                return Err(ThemeError::InvalidCatalog(format!(
                    "snapshot alias '{legacy}' references missing theme '{target}'"
                )));
            }
        }
        Ok(snapshot)
    }

    fn resolve_no_way_home(
        &self,
        def: &ThemeDefinition,
        mode: NoWayHomeMode,
        host_appearance: HostAppearance,
    ) -> Result<ResolvedTheme> {
        let effective = match mode {
            NoWayHomeMode::System => match host_appearance {
                HostAppearance::Light => NoWayHomeMode::Light,
                HostAppearance::Dark => NoWayHomeMode::Dark,
            },
            other => other,
        };
        match effective {
            NoWayHomeMode::Light | NoWayHomeMode::System => {
                let v = &self.nwh_bundle.light;
                build_nwh_light_dark(def, NoWayHomeMode::Light, false, v)
            }
            NoWayHomeMode::Dark => {
                let v = &self.nwh_bundle.dark;
                build_nwh_light_dark(def, NoWayHomeMode::Dark, true, v)
            }
            NoWayHomeMode::Third => {
                let v = &self.nwh_bundle.third;
                Ok(ResolvedTheme {
                    id: def.id.clone(),
                    name: def.name.clone(),
                    category: def.category.clone(),
                    is_dark: v.is_dark,
                    active_variant: Some(NoWayHomeMode::Third),
                    primary: Color::parse_hex(&v.primary)?,
                    accent: Color::parse_hex(&v.accent)?,
                    background: Color::parse_hex(&v.background)?,
                    surface: Color::parse_hex(&v.surface)?,
                    text: Color::parse_hex(&v.text)?,
                    grid_tokens: SurfaceGridTokens {
                        light_square: Color::parse_hex(&v.board.light_square)?,
                        dark_square: Color::parse_hex(&v.board.dark_square)?,
                        highlight: Color::parse_hex(&v.board.highlight)?,
                    },
                    variant_extras: Some(VariantExtras {
                        surface_alpha: v.surface_alpha,
                        button_alpha: v.button_alpha,
                        emblem_fill: Some(Color::parse_hex(&v.spider_fill)?),
                        emblem_fill_alpha: v.spider_fill_alpha,
                        emblem_outline_alpha: v.spider_outline_alpha,
                        pattern_color: Some(Color::parse_hex(&v.web_color)?),
                        pattern_backdrop_alpha: v.web_backdrop_alpha,
                        last_move_alpha: v.board.last_move_alpha,
                        selection_alpha: v.board.selection_alpha,
                        legal_destination_alpha: v.board.legal_destination_alpha,
                        label_on_light: Color::parse_hex(&v.board.coordinate_on_light)?,
                        label_on_dark: Color::parse_hex(&v.board.coordinate_on_dark)?,
                        piece_outline: Color::parse_hex(&v.board.piece_outline)?,
                        dark_piece_outline: Color::parse_hex(&v.board.black_piece_outline)?,
                        white_piece_fill: Some(Color::parse_hex(&v.board.white_piece_fill)?),
                        black_piece_fill: Some(Color::parse_hex(&v.board.black_piece_fill)?),
                        outline_alpha: Some(v.outline_alpha),
                        outline_variant_alpha: Some(v.outline_variant_alpha),
                        on_primary: Some(Color::parse_hex(&v.on_primary)?),
                        on_surface: Some(Color::parse_hex(&v.on_surface)?),
                        on_surface_variant: Some(Color::parse_hex(&v.on_surface_variant)?),
                        on_background: Some(Color::parse_hex(&v.on_background)?),
                        inverse_surface: Some(Color::parse_hex(&v.inverse_surface)?),
                        inverse_on_surface: Some(Color::parse_hex(&v.inverse_on_surface)?),
                        inverse_primary: Some(Color::parse_hex(&v.inverse_primary)?),
                    }),
                })
            }
        }
    }
}

fn build_nwh_light_dark(
    def: &ThemeDefinition,
    variant: NoWayHomeMode,
    is_dark: bool,
    v: &RawNwhLightDark,
) -> Result<ResolvedTheme> {
    let pattern_color = v.web.as_deref().map(Color::parse_hex).transpose()?;
    Ok(ResolvedTheme {
        id: def.id.clone(),
        name: def.name.clone(),
        category: def.category.clone(),
        is_dark,
        active_variant: Some(variant),
        primary: Color::parse_hex(&v.primary)?,
        accent: Color::parse_hex(&v.accent)?,
        background: Color::parse_hex(&v.background)?,
        surface: Color::parse_hex(&v.surface)?,
        text: Color::parse_hex(&v.text)?,
        grid_tokens: SurfaceGridTokens {
            light_square: Color::parse_hex(&v.board.light_square)?,
            dark_square: Color::parse_hex(&v.board.dark_square)?,
            highlight: Color::parse_hex(&v.board.highlight)?,
        },
        variant_extras: Some(VariantExtras {
            surface_alpha: v.surface_alpha,
            button_alpha: v.button_alpha,
            emblem_fill: None,
            emblem_fill_alpha: v.spider_fill_alpha,
            emblem_outline_alpha: v.spider_outline_alpha,
            pattern_color,
            pattern_backdrop_alpha: v.web_backdrop_alpha,
            last_move_alpha: v.board.last_move_alpha,
            selection_alpha: v.board.selection_alpha,
            legal_destination_alpha: v.board.legal_destination_alpha,
            label_on_light: Color::parse_hex(&v.board.coordinate_on_light)?,
            label_on_dark: Color::parse_hex(&v.board.coordinate_on_dark)?,
            piece_outline: Color::parse_hex(&v.board.piece_outline)?,
            dark_piece_outline: Color::parse_hex(&v.board.black_piece_outline)?,
            white_piece_fill: None,
            black_piece_fill: None,
            outline_alpha: None,
            outline_variant_alpha: None,
            on_primary: None,
            on_surface: None,
            on_surface_variant: None,
            on_background: None,
            inverse_surface: None,
            inverse_on_surface: None,
            inverse_primary: None,
        }),
    })
}

fn insert_unique(
    themes: &mut Vec<ThemeDefinition>,
    by_id: &mut BTreeMap<String, usize>,
    seen: &mut BTreeSet<String>,
    def: ThemeDefinition,
) -> Result<()> {
    if !seen.insert(def.id.clone()) {
        return Err(ThemeError::InvalidCatalog(format!(
            "duplicate theme id '{}'",
            def.id
        )));
    }
    let idx = themes.len();
    by_id.insert(def.id.clone(), idx);
    themes.push(def);
    Ok(())
}

/// Resolves stable slug IDs using the exact algorithm in `docs/THEMES_SDK_SPEC.md`.
#[must_use]
pub fn resolve_palette_slug(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    let mut prev_underscore = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_underscore = false;
        } else if !prev_underscore && !slug.is_empty() {
            slug.push('_');
            prev_underscore = true;
        }
    }
    let trimmed = slug.trim_matches('_');
    if trimmed.is_empty() {
        "palette_palette".to_owned()
    } else {
        format!("palette_{trimmed}")
    }
}

/// Exact board/grid colour derivation rule for the 80 shipped palettes.
///
/// Mirrors `docs/THEMES_SDK_SPEC.md` steps 2–6 verbatim.
#[must_use]
pub fn derive_grid_tokens(
    primary: Color,
    accent: Color,
    background: Color,
    surface: Color,
) -> SurfaceGridTokens {
    let bg_lum = background.relative_luminance();
    let surf_lum = surface.relative_luminance();
    let (mut light_square, mut dark_square) = if bg_lum >= surf_lum {
        (background, surface)
    } else {
        (surface, background)
    };
    if (light_square.relative_luminance() - dark_square.relative_luminance()).abs() < 0.06 {
        dark_square = primary;
    }
    if light_square.relative_luminance() < dark_square.relative_luminance() {
        std::mem::swap(&mut light_square, &mut dark_square);
    }
    SurfaceGridTokens {
        light_square,
        dark_square,
        highlight: accent,
    }
}
