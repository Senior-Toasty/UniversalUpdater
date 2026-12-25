/// Independent Universal Themes SDK for Dart and Flutter.
///
/// Preserves the exact 84 base themes (80 shipped palettes + 4 built-in themes),
/// the 38-key legacy migration map, board/grid colour derivation rules, and the
/// exact No Way Home Light, Dark, Third, and System variants.
/// Has zero dependency on `universal_updater`.
library universal_themes;

import 'dart:convert';
import 'dart:math' as math;

enum ThemeSource { shippedPalette, builtIn }

enum HostAppearance { light, dark }

enum NoWayHomeMode { system, light, dark, third }

/// Parsed 8-bit ARGB color token (`#RRGGBB` or `#AARRGGBB`).
class ThemeColor {
  const ThemeColor(this.a, this.r, this.g, this.b);

  final int a;
  final int r;
  final int g;
  final int b;

  static ThemeColor parseHex(String input) {
    final trimmed = input.trim();
    if (!trimmed.startsWith('#')) {
      throw FormatException("Color '$trimmed' must start with '#'");
    }
    final hex = trimmed.substring(1);
    if (hex.length == 6) {
      return ThemeColor(
        0xFF,
        int.parse(hex.substring(0, 2), radix: 16),
        int.parse(hex.substring(2, 4), radix: 16),
        int.parse(hex.substring(4, 6), radix: 16),
      );
    }
    if (hex.length == 8) {
      return ThemeColor(
        int.parse(hex.substring(0, 2), radix: 16),
        int.parse(hex.substring(2, 4), radix: 16),
        int.parse(hex.substring(4, 6), radix: 16),
        int.parse(hex.substring(6, 8), radix: 16),
      );
    }
    throw FormatException("Expected #RRGGBB or #AARRGGBB, got '$trimmed'");
  }

  int get argb => ((a & 0xFF) << 24) | ((r & 0xFF) << 16) | ((g & 0xFF) << 8) | (b & 0xFF);

  String toHex() {
    String h(int v) => v.toRadixString(16).padLeft(2, '0').toUpperCase();
    return a == 0xFF ? '#${h(r)}${h(g)}${h(b)}' : '#${h(a)}${h(r)}${h(g)}${h(b)}';
  }

  double relativeLuminance() {
    double linear(int ch) {
      final c = ch / 255.0;
      return c <= 0.03928 ? c / 12.92 : math.pow((c + 0.055) / 1.055, 2.4).toDouble();
    }
    return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
  }

  ThemeColor withAlpha(double alpha) {
    final clamped = alpha.clamp(0.0, 1.0);
    return ThemeColor((clamped * 255.0).round(), r, g, b);
  }

  ThemeColor compositeOver(ThemeColor background) {
    final alpha = a / 255.0;
    final inv = 1.0 - alpha;
    int blend(int fg, int bg) => (fg * alpha + bg * inv).round().clamp(0, 255);
    return ThemeColor(0xFF, blend(r, background.r), blend(g, background.g), blend(b, background.b));
  }

  double contrastRatio(ThemeColor other) {
    final l1 = relativeLuminance();
    final l2 = other.relativeLuminance();
    return (math.max(l1, l2) + 0.05) / (math.min(l1, l2) + 0.05);
  }
}

class SurfaceGridTokens {
  const SurfaceGridTokens({
    required this.lightSquare,
    required this.darkSquare,
    required this.highlight,
  });

  final ThemeColor lightSquare;
  final ThemeColor darkSquare;
  final ThemeColor highlight;
}

class ThemeDefinition {
  const ThemeDefinition({
    required this.id,
    required this.name,
    required this.category,
    required this.source,
    required this.primary,
    required this.accent,
    required this.background,
    required this.surface,
    required this.text,
    required this.gridTokens,
  });

  final String id;
  final String name;
  final String category;
  final ThemeSource source;
  final ThemeColor primary;
  final ThemeColor accent;
  final ThemeColor background;
  final ThemeColor surface;
  final ThemeColor text;
  final SurfaceGridTokens gridTokens;
}

class ResolvedTheme {
  const ResolvedTheme({
    required this.id,
    required this.name,
    required this.category,
    required this.isDark,
    required this.activeVariant,
    required this.primary,
    required this.accent,
    required this.background,
    required this.surface,
    required this.text,
    required this.gridTokens,
    this.surfaceAlpha = 1.0,
    this.buttonAlpha = 1.0,
  });

  final String id;
  final String name;
  final String category;
  final bool isDark;
  final NoWayHomeMode? activeVariant;
  final ThemeColor primary;
  final ThemeColor accent;
  final ThemeColor background;
  final ThemeColor surface;
  final ThemeColor text;
  final SurfaceGridTokens gridTokens;
  final double surfaceAlpha;
  final double buttonAlpha;
}

class ThemeCatalog {
  ThemeCatalog._(this._themes, this._byId, this._dedupMap, this._nwhBundle);

  static const String noWayHomeId = 'palette_no_way_home';
  static const int expectedTotalBaseThemes = 84;

  final List<ThemeDefinition> _themes;
  final Map<String, ThemeDefinition> _byId;
  final Map<String, String> _dedupMap;
  final Map<String, dynamic> _nwhBundle;

  factory ThemeCatalog.fromJson({
    required String palettesJson,
    required String builtInJson,
    required String dedupMapJson,
    required String noWayHomeJson,
  }) {
    final shipped = (jsonDecode(palettesJson) as List<dynamic>).cast<Map<String, dynamic>>();
    final builtIn = (jsonDecode(builtInJson) as List<dynamic>).cast<Map<String, dynamic>>();
    final dedup = (jsonDecode(dedupMapJson) as Map<String, dynamic>)
        .map((k, v) => MapEntry(k, v as String));
    final nwh = jsonDecode(noWayHomeJson) as Map<String, dynamic>;

    final list = <ThemeDefinition>[];
    final byId = <String, ThemeDefinition>{};

    for (final raw in shipped) {
      final rawId = raw['id'] as String?;
      final name = raw['name'] as String;
      final id = (rawId != null && rawId.trim().isNotEmpty) ? rawId : resolvePaletteSlug(name);
      final primary = ThemeColor.parseHex(raw['primary'] as String);
      final accent = ThemeColor.parseHex(raw['accent'] as String);
      final background = ThemeColor.parseHex(raw['background'] as String);
      final surface = ThemeColor.parseHex(raw['surface'] as String);
      final text = ThemeColor.parseHex(raw['text'] as String);
      final def = ThemeDefinition(
        id: id,
        name: name,
        category: raw['category'] as String,
        source: ThemeSource.shippedPalette,
        primary: primary,
        accent: accent,
        background: background,
        surface: surface,
        text: text,
        gridTokens: deriveGridTokens(primary, accent, background, surface),
      );
      if (byId.containsKey(id)) {
        throw StateError("Duplicate theme id '$id'");
      }
      byId[id] = def;
      list.add(def);
    }

    for (final raw in builtIn) {
      final id = raw['id'] as String;
      final board = raw['board'] as Map<String, dynamic>;
      final def = ThemeDefinition(
        id: id,
        name: raw['name'] as String,
        category: raw['category'] as String,
        source: ThemeSource.builtIn,
        primary: ThemeColor.parseHex(raw['primary'] as String),
        accent: ThemeColor.parseHex(raw['accent'] as String),
        background: ThemeColor.parseHex(raw['background'] as String),
        surface: ThemeColor.parseHex(raw['surface'] as String),
        text: ThemeColor.parseHex(raw['text'] as String),
        gridTokens: SurfaceGridTokens(
          lightSquare: ThemeColor.parseHex(board['lightSquare'] as String),
          darkSquare: ThemeColor.parseHex(board['darkSquare'] as String),
          highlight: ThemeColor.parseHex(board['highlight'] as String),
        ),
      );
      if (byId.containsKey(id)) {
        throw StateError("Duplicate theme id '$id'");
      }
      byId[id] = def;
      list.add(def);
    }

    if (list.length != expectedTotalBaseThemes) {
      throw StateError('Expected $expectedTotalBaseThemes themes, found ${list.length}');
    }
    return ThemeCatalog._(list, byId, dedup, nwh);
  }

  List<ThemeDefinition> listThemes() => List.unmodifiable(_themes);
  List<ThemeDefinition> filterByCategory(String category) =>
      _themes.where((t) => t.category == category).toList(growable: false);
  Map<String, String> migrationMap() => Map.unmodifiable(_dedupMap);
  String migrateId(String rawId) => _dedupMap[rawId] ?? rawId;
  ThemeDefinition? getTheme(String id) => _byId[migrateId(id)];

  ResolvedTheme resolve(
    String id, {
    NoWayHomeMode mode = NoWayHomeMode.system,
    HostAppearance hostAppearance = HostAppearance.light,
  }) {
    final def = getTheme(id);
    if (def == null) {
      throw ArgumentError.value(id, 'id', 'Unknown theme id');
    }
    if (def.id == noWayHomeId) {
      final effective = mode == NoWayHomeMode.system
          ? (hostAppearance == HostAppearance.dark ? NoWayHomeMode.dark : NoWayHomeMode.light)
          : mode;
      final key = effective == NoWayHomeMode.dark
          ? 'dark'
          : (effective == NoWayHomeMode.third ? 'third' : 'light');
      final v = _nwhBundle[key] as Map<String, dynamic>;
      final board = v['board'] as Map<String, dynamic>;
      return ResolvedTheme(
        id: def.id,
        name: def.name,
        category: def.category,
        isDark: effective == NoWayHomeMode.dark || (v['isDark'] == true),
        activeVariant: effective,
        primary: ThemeColor.parseHex(v['primary'] as String),
        accent: ThemeColor.parseHex(v['accent'] as String),
        background: ThemeColor.parseHex(v['background'] as String),
        surface: ThemeColor.parseHex(v['surface'] as String),
        text: ThemeColor.parseHex(v['text'] as String),
        gridTokens: SurfaceGridTokens(
          lightSquare: ThemeColor.parseHex(board['lightSquare'] as String),
          darkSquare: ThemeColor.parseHex(board['darkSquare'] as String),
          highlight: ThemeColor.parseHex(board['highlight'] as String),
        ),
        surfaceAlpha: (v['surfaceAlpha'] as num).toDouble(),
        buttonAlpha: (v['buttonAlpha'] as num).toDouble(),
      );
    }
    return ResolvedTheme(
      id: def.id,
      name: def.name,
      category: def.category,
      isDark: def.background.relativeLuminance() < 0.25,
      activeVariant: null,
      primary: def.primary,
      accent: def.accent,
      background: def.background,
      surface: def.surface,
      text: def.text,
      gridTokens: def.gridTokens,
    );
  }

  static String resolvePaletteSlug(String name) {
    final slug = name
        .toLowerCase()
        .replaceAll(RegExp(r'[^a-z0-9]+'), '_')
        .replaceAll(RegExp(r'^_+|_+$'), '');
    return 'palette_${slug.isEmpty ? 'palette' : slug}';
  }

  static SurfaceGridTokens deriveGridTokens(
    ThemeColor primary,
    ThemeColor accent,
    ThemeColor background,
    ThemeColor surface,
  ) {
    var light = background.relativeLuminance() >= surface.relativeLuminance()
        ? background
        : surface;
    var dark = background.relativeLuminance() >= surface.relativeLuminance()
        ? surface
        : background;
    if ((light.relativeLuminance() - dark.relativeLuminance()).abs() < 0.06) {
      dark = primary;
    }
    if (light.relativeLuminance() < dark.relativeLuminance()) {
      final tmp = light;
      light = dark;
      dark = tmp;
    }
    return SurfaceGridTokens(lightSquare: light, darkSquare: dark, highlight: accent);
  }
}
