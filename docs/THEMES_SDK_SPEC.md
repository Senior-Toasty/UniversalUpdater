# Universal Themes SDK — Source Catalogue and Behaviour Contract

## Purpose and boundary

Universal Themes is a separate reusable SDK/module in the UniversalUpdater ecosystem. It is **not** part of the Rust updater core. The updater discovers, downloads and installs app updates; the theme SDK loads, validates, resolves and renders application theme tokens through platform adapters. Do not couple theme code to chess UI, board widgets, Lokeachess preferences, theme screens, or updater state.

## Verified catalogue count

The Lokeachess `main` source currently defines **84 base themes**:

- **80 shipped palette records** in `assets/themes/palettes.json`, copied unchanged to `themes/catalog/palettes.json`.
- **4 built-in themes** defined in `BoardPalettes.builtIn`, represented in `themes/catalog/built_in_palettes.json`: Mint Club, Sky Mist, Sunny Oak and Coral Clay.
- **Total: 80 + 4 = 84.**

79 of the 80 shipped JSON records do not contain an explicit `id`. Lokeachess resolves those IDs with `palette_` plus a slug of the name: lowercase, replace runs of non-ASCII-alphanumeric characters with `_`, trim leading/trailing `_`, and use `palette` if the result is empty. `themes/catalog/theme_index.json` records the resolved ID for every source record and built-in. The 84 resolved IDs were checked for collisions; none exist. The No Way Home record retains its explicit stable ID `palette_no_way_home`.

The 80 shipped JSON records have these source category counts: Named 9; Duo/Gradient 55; Special 3; Train/Transit 11; Cool 1; Warm 1. The four built-ins are additional and must not be dropped.

No Way Home is one of the 80 shipped palettes. Its Light, Dark and Third appearances are **variants of the same theme**, not additional base themes. SYSTEM means follow the host application's appearance setting. Do not report 87 or 88 themes by counting variants as new palettes.

## Canonical data files

- `themes/catalog/palettes.json`: exact source JSON for all 80 shipped palettes. Preserve every stable `id`, name, category, hex value and metadata field.
- `themes/catalog/built_in_palettes.json`: four built-ins and their explicit board roles.
- `themes/catalog/theme_index.json`: resolved, collision-checked IDs and source references for all 84 base themes.
- `themes/catalog/palette_dedup_map.json`: exact source migration map. The current file has 38 keys. The older `docs/PALETTE_DEDUPE_REPORT.md` says 45 removed entries/migrations; this historical report and the current map count differ. Treat the checked-in map as runtime truth and investigate the discrepancy before claiming 45 live mappings. Never discard migration aliases.
- `themes/catalog/no_way_home_variants.json`: exact No Way Home base values and Light, Dark and Third overrides.

## Exact board-colour derivation for the 80 JSON palettes

Preserve the original derivation, not an approximation:

1. Parse six-digit `#RRGGBB` and eight-digit `#AARRGGBB` values.
2. Calculate relative luminance per sRGB channel: `c / 12.92` when `c <= 0.03928`; otherwise `((c + 0.055) / 1.055)^2.4`. Combine linear channels with `0.2126 R + 0.7152 G + 0.0722 B`.
3. The higher-luminance value of `background` and `surface` becomes `lightSquare`; the other becomes `darkSquare`.
4. If their luminance difference is below `0.06`, use `primary` as `darkSquare`.
5. Ensure `lightSquare` remains lighter than `darkSquare` by swapping if needed.
6. `accent` is the board highlight. Preserve `primary`, `background`, `surface` and `text` separately.

Do not change hex values to make a theme more fashionable. Do not run deduplication again during import. The source deduplication policy used CIEDE2000 perceptual comparison and explicit exemptions for Cherry Blossom and Boipelo's Pick; preserve existing IDs and migration aliases.

## No Way Home — exact visual variants

Base palette (the source JSON record): primary `#D62828`; accent `#F9A825`; background `#FFD9C9`; surface `#E8A0A8`; text `#2B090C`.

### Light

- Primary override `#E72020`; accent `#F9A825`; background `#FFD9C9`; surface `#E8A0A8`; text `#2B090C`.
- Board: light `#FFD9C9`; dark `#E72020`; highlight `#F9A825`.
- Last-move alpha `0.55`; selection alpha `0.32`; legal-destination alpha `0.48`.
- Coordinates: `#99000000` on the light square; `#CCFFFFFF` on the dark square.
- Piece outlines: `#FF1E2024` and `#FFF8FAF7`.
- Cards/surfaces alpha `0.78`; buttons `0.86`; spider fill `0.86`, outline `1.0`; web backdrop `0.60`.

### Dark

- Primary `#E8ECF2`; accent `#B8C0CC`; background `#000000`; surface `#0D0E11`; text `#F4F6F9`; web `#C8D0DC`.
- Board: light `#868B94`; dark `#30343B`; highlight `#B8C0CC`.
- Last-move alpha `0.55`; selection alpha `0.32`; legal-destination alpha `0.48`.
- Coordinates `#CCFFFFFF` on both board squares. Piece outlines remain `#FF1E2024` and `#FFF8FAF7`.
- Surface alpha `0.78`; button alpha `0.86`; spider fill `0.86`, outline `1.0`; web backdrop `0.52`. Preserve the pure-black background.

### Third (custom mode; do not omit)

- Background `#E72020` (red).
- Primary/accent/surface base `#223057` (navy); text and primary/surface labels `#FFFFFF`.
- Surface/card alpha `0.78`; button alpha `0.86`.
- Board light square `#F6ECEC`; dark square `#223057`; highlight `#223057`.
- Last-move alpha `0.50`; selection alpha `0.34`; legal-destination alpha `0.48`.
- Coordinates `#CC000000` on light and `#CCFFFFFF` on dark.
- White piece fill `#FFFFFFFF`; black piece fill and piece outline `#FF1E2024`; black-piece outline `#FFF8FAF7`.
- Spider fill black at alpha `0.96`, outline alpha `1.0`; web backdrop black at alpha `0.85`.
- Outline alpha `0.85`; outline-variant alpha `0.65`; inverse surface and inverse primary white; inverse-on-surface navy.
- Third is a dark Material colour scheme over a red background (`isDark=true`), not a light-mode approximation.

### Third-mode contrast acceptance values

The source tests require WCAG contrast of at least `4.5:1` for these pairs. Using the source RGB compositing formula, the current values are approximately:

- White text on `#E72020`: `4.54:1`.
- Black spider at 96% opacity over red: composited `#090101`, contrast against red `4.55:1`.
- White text on navy surface at 78% opacity over red: composited `#4D2C4B`, `11.82:1`.
- White text on the same navy surface over the black spider: composited `#1C2644`, `14.89:1`.
- Third-mode board squares `#F6ECEC` vs `#223057`: approximately `11.13:1`.

These ratios are verification references, not permission to alter source tokens. Keep automated contrast tests and calculate ratios from composited colours rather than comparing uncomposited hex values.

## SDK implementation requirements

- Keep this theme catalogue in a module/package separate from the Rust updater core.
- Provide stable theme IDs, typed token models, category filtering, palette lookup, variant resolution and host appearance integration.
- Support import/export of theme catalogues without requiring a chess app.
- Preserve all 84 base themes and every original hex value.
- Implement No Way Home's Light, Dark, Third and System modes exactly as described above.
- Expose board-specific tokens as optional generic surface/contrast roles; do not make chessboard rendering a dependency of the shared SDK.
- Add conformance tests for 84 base theme IDs, duplicate IDs, valid colour parsing, exact built-in values, derived light/dark roles, migration resolution, No Way Home variant values and WCAG contrast.
- Cross-platform implementations must produce identical resolved tokens for the same theme and mode.

## Source provenance

Source repository: `Senior-Toasty/lokeachess`, branch `main`. Source files: `assets/themes/palettes.json`, `assets/themes/palette_dedup_map.json`, `app/src/main/kotlin/com/lokeachess/app/data/ThemePreferences.kt`, and `core/designsystem/src/main/kotlin/com/lokeachess/core/designsystem/theme/Color.kt`. The source palette JSON blob SHA is `296127ab5d7b3a4adc47a070fc80904057c5fa0c`; the dedup map blob SHA is `63aab6fd3f621b7b704445f221f60896e8f57c4f`.

This commit adds source data and a behaviour contract only. It does not implement the Universal Themes SDK or modify the Rust updater core.
