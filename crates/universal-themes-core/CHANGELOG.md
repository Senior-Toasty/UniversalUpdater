# Changelog — Universal Themes SDK

All notable changes to the independent `universal-themes` SDK packages are documented here.
Versioning follows Semantic Versioning independently from `UniversalUpdater`.

## [0.1.0] — Unreleased

- Packaged canonical 84-theme catalogue (`80` shipped palettes + `4` built-in themes: Mint Club, Sky Mist, Sunny Oak, Coral Clay).
- Preserved exact 38-key legacy migration map (`palette_dedup_map.json`).
- Implemented exact board/grid colour derivation (`0.06` luminance delta rule) and `#RRGGBB` / `#AARRGGBB` parsing.
- Implemented exact **No Way Home** `SYSTEM`, `LIGHT`, `DARK`, and `THIRD` variants with composited WCAG `>= 4.5:1` contrast verification.
- Added independent packages across Rust (`universal-themes-core`), Android (`io.universalthemes:universal-themes`), Dart/Flutter (`universal_themes`), and Apple SPM (`UniversalThemes`).
