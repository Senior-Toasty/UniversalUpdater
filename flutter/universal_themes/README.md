# `universal_themes` (Dart / Flutter)

Independent 84-theme palette catalogue for Dart and Flutter with exact **No Way Home** (`SYSTEM`, `LIGHT`, `DARK`, `THIRD`) variants, 38-key legacy ID migration, and composited WCAG contrast helpers. Zero dependency on `universal_updater`.

Canonical JSON files are stored under `assets/catalog/` and verified byte-for-byte against `themes/catalog/` via `node scripts/validate-packages.mjs`. Because this package has zero Flutter SDK dependency, pass the JSON strings to `ThemeCatalog.fromJson(...)` (from `dart:io` or your app's asset bundle).
