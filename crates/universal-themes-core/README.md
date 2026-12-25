# Universal Themes Core (`universal-themes-core`)

Independent cross-platform theme catalogue and WCAG contrast resolution SDK. Has zero dependency on UniversalUpdater, chess UI, or platform widget libraries.

- **Version**: `0.1.0` (independently versioned from UniversalUpdater)
- **License**: Apache-2.0
- **MSRV**: Rust `1.85`
- **Catalogue**: Exactly **84 base themes** (`80` shipped palettes + `4` built-in themes), `38` legacy ID migration aliases, and exact **No Way Home** `LIGHT`, `DARK`, `THIRD`, and `SYSTEM` variants.

## Quick Start

```rust
use universal_themes_core::{HostAppearance, NO_WAY_HOME_ID, NoWayHomeMode, ThemeCatalog};

let catalog = ThemeCatalog::load_embedded()?;
assert_eq!(catalog.list_themes().len(), 84);

let third = catalog.resolve(NO_WAY_HOME_ID, NoWayHomeMode::Third, HostAppearance::Light)?;
assert!(third.is_dark);
assert_eq!(third.background.to_hex(), "#E72020");
```

Run conformance tests and quickstart example:

```bash
cargo test -p universal-themes-core --all-targets
cargo run -p universal-themes-core --example themes_quickstart
```

See [docs/THEMES_SDK_SPEC.md](../../docs/THEMES_SDK_SPEC.md) for the authoritative contract and [docs/PACKAGING_AND_DISTRIBUTION.md](../../docs/PACKAGING_AND_DISTRIBUTION.md) for Android, Flutter, and Apple packages.
