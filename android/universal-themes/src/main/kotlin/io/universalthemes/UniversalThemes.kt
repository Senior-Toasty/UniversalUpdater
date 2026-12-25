package io.universalthemes

import android.content.Context
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlin.math.abs
import kotlin.math.pow
import kotlin.math.roundToInt

/**
 * Origin of a base theme record inside the canonical 84-theme catalogue.
 */
@Serializable
enum class ThemeSource {
    SHIPPED_PALETTE,
    BUILT_IN,
}

/**
 * Host application appearance used when resolving [NoWayHomeMode.SYSTEM].
 */
enum class HostAppearance {
    LIGHT,
    DARK,
}

/**
 * Appearance mode selector for No Way Home (`palette_no_way_home`).
 * Variants never count as additional base themes beyond 84.
 */
enum class NoWayHomeMode {
    SYSTEM,
    LIGHT,
    DARK,
    THIRD,
}

/**
 * Parsed 8-bit ARGB color token (`#RRGGBB` or `#AARRGGBB`) with WCAG helpers.
 */
data class ThemeColor(val a: Int, val r: Int, val g: Int, val b: Int) {
    fun toArgbInt(): Int = (a shl 24) or (r shl 16) or (g shl 8) or b

    fun toHex(): String = if (a == 0xFF) {
        "#%02X%02X%02X".format(r, g, b)
    } else {
        "#%02X%02X%02X%02X".format(a, r, g, b)
    }

    fun withAlpha(alpha: Double): ThemeColor =
        copy(a = (alpha.coerceIn(0.0, 1.0) * 255.0).roundToInt())

    fun relativeLuminance(): Double {
        fun linear(ch: Int): Double {
            val c = ch / 255.0
            return if (c <= 0.03928) c / 12.92 else ((c + 0.055) / 1.055).pow(2.4)
        }
        return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }

    fun compositeOver(background: ThemeColor): ThemeColor {
        val alpha = a / 255.0
        val inv = 1.0 - alpha
        fun blend(fg: Int, bg: Int): Int = (fg * alpha + bg * inv).roundToInt().coerceIn(0, 255)
        return ThemeColor(0xFF, blend(r, background.r), blend(g, background.g), blend(b, background.b))
    }

    fun contrastRatio(other: ThemeColor): Double {
        val l1 = relativeLuminance()
        val l2 = other.relativeLuminance()
        val lighter = maxOf(l1, l2)
        val darker = minOf(l1, l2)
        return (lighter + 0.05) / (darker + 0.05)
    }

    companion object {
        fun parseHex(input: String): ThemeColor {
            val trimmed = input.trim()
            require(trimmed.startsWith("#")) { "Color '$trimmed' must start with '#'" }
            val hex = trimmed.substring(1)
            return when (hex.length) {
                6 -> ThemeColor(
                    a = 0xFF,
                    r = hex.substring(0, 2).toInt(16),
                    g = hex.substring(2, 4).toInt(16),
                    b = hex.substring(4, 6).toInt(16),
                )
                8 -> ThemeColor(
                    a = hex.substring(0, 2).toInt(16),
                    r = hex.substring(2, 4).toInt(16),
                    g = hex.substring(4, 6).toInt(16),
                    b = hex.substring(6, 8).toInt(16),
                )
                else -> throw IllegalArgumentException("Expected #RRGGBB or #AARRGGBB, got '$trimmed'")
            }
        }
    }
}

data class SurfaceGridTokens(
    val lightSquare: ThemeColor,
    val darkSquare: ThemeColor,
    val highlight: ThemeColor,
)

data class ThemeDefinition(
    val id: String,
    val name: String,
    val category: String,
    val source: ThemeSource,
    val primary: ThemeColor,
    val accent: ThemeColor,
    val background: ThemeColor,
    val surface: ThemeColor,
    val text: ThemeColor,
    val gridTokens: SurfaceGridTokens,
    val meta: String? = null,
)

data class ResolvedTheme(
    val id: String,
    val name: String,
    val category: String,
    val isDark: Boolean,
    val activeVariant: NoWayHomeMode?,
    val primary: ThemeColor,
    val accent: ThemeColor,
    val background: ThemeColor,
    val surface: ThemeColor,
    val text: ThemeColor,
    val gridTokens: SurfaceGridTokens,
    val surfaceAlpha: Double = 1.0,
    val buttonAlpha: Double = 1.0,
)

@Serializable
private data class RawShippedPalette(
    val id: String? = null,
    val name: String,
    val category: String,
    val primary: String,
    val accent: String,
    val background: String,
    val surface: String,
    val text: String,
    @SerialName("_meta") val meta: String? = null,
)

@Serializable
private data class RawBuiltInBoard(
    val lightSquare: String,
    val darkSquare: String,
    val highlight: String,
)

@Serializable
private data class RawBuiltInPalette(
    val id: String,
    val name: String,
    val category: String,
    val primary: String,
    val accent: String,
    val background: String,
    val surface: String,
    val text: String,
    val board: RawBuiltInBoard,
)

@Serializable
private data class RawNwhBoard(
    val lightSquare: String,
    val darkSquare: String,
    val highlight: String,
)

@Serializable
private data class RawNwhVariant(
    val isDark: Boolean = false,
    val primary: String,
    val accent: String,
    val background: String,
    val surface: String,
    val text: String,
    val board: RawNwhBoard,
    val surfaceAlpha: Double,
    val buttonAlpha: Double,
)

@Serializable
private data class RawNwhBundle(
    val paletteId: String,
    val light: RawNwhVariant,
    val dark: RawNwhVariant,
    val third: RawNwhVariant,
)

/**
 * Independent Universal Themes catalogue for Android.
 * Has zero dependency on UniversalUpdater.
 */
class ThemeCatalog private constructor(
    private val themes: List<ThemeDefinition>,
    private val byId: Map<String, ThemeDefinition>,
    private val dedupMap: Map<String, String>,
    private val nwhBundle: RawNwhBundle,
) {
    fun listThemes(): List<ThemeDefinition> = themes

    fun filterByCategory(category: String): List<ThemeDefinition> =
        themes.filter { it.category == category }

    fun migrationMap(): Map<String, String> = dedupMap

    fun migrateId(rawId: String): String = dedupMap[rawId] ?: rawId

    fun getTheme(id: String): ThemeDefinition? = byId[migrateId(id)]

    fun resolve(
        id: String,
        mode: NoWayHomeMode = NoWayHomeMode.SYSTEM,
        hostAppearance: HostAppearance = HostAppearance.LIGHT,
    ): ResolvedTheme {
        val def = getTheme(id) ?: throw NoSuchElementException("Unknown theme id '$id'")
        if (def.id == NO_WAY_HOME_ID) {
            val effective = when (mode) {
                NoWayHomeMode.SYSTEM -> if (hostAppearance == HostAppearance.DARK) NoWayHomeMode.DARK else NoWayHomeMode.LIGHT
                else -> mode
            }
            val variant = when (effective) {
                NoWayHomeMode.LIGHT, NoWayHomeMode.SYSTEM -> nwhBundle.light
                NoWayHomeMode.DARK -> nwhBundle.dark
                NoWayHomeMode.THIRD -> nwhBundle.third
            }
            return ResolvedTheme(
                id = def.id,
                name = def.name,
                category = def.category,
                isDark = effective == NoWayHomeMode.DARK || variant.isDark,
                activeVariant = effective,
                primary = ThemeColor.parseHex(variant.primary),
                accent = ThemeColor.parseHex(variant.accent),
                background = ThemeColor.parseHex(variant.background),
                surface = ThemeColor.parseHex(variant.surface),
                text = ThemeColor.parseHex(variant.text),
                gridTokens = SurfaceGridTokens(
                    lightSquare = ThemeColor.parseHex(variant.board.lightSquare),
                    darkSquare = ThemeColor.parseHex(variant.board.darkSquare),
                    highlight = ThemeColor.parseHex(variant.board.highlight),
                ),
                surfaceAlpha = variant.surfaceAlpha,
                buttonAlpha = variant.buttonAlpha,
            )
        }
        return ResolvedTheme(
            id = def.id,
            name = def.name,
            category = def.category,
            isDark = def.background.relativeLuminance() < 0.25,
            activeVariant = null,
            primary = def.primary,
            accent = def.accent,
            background = def.background,
            surface = def.surface,
            text = def.text,
            gridTokens = def.gridTokens,
        )
    }

    companion object {
        const val NO_WAY_HOME_ID: String = "palette_no_way_home"
        const val EXPECTED_TOTAL_BASE_THEMES: Int = 84
        private val json = Json { ignoreUnknownKeys = true }

        fun loadFromAssets(context: Context): ThemeCatalog {
            val assets = context.assets
            fun read(name: String): String =
                assets.open("universal_themes/$name").bufferedReader().use { it.readText() }
            return fromJson(
                palettesJson = read("palettes.json"),
                builtInJson = read("built_in_palettes.json"),
                dedupMapJson = read("palette_dedup_map.json"),
                noWayHomeJson = read("no_way_home_variants.json"),
            )
        }

        fun fromJson(
            palettesJson: String,
            builtInJson: String,
            dedupMapJson: String,
            noWayHomeJson: String,
        ): ThemeCatalog {
            val shipped = json.decodeFromString<List<RawShippedPalette>>(palettesJson)
            val builtIn = json.decodeFromString<List<RawBuiltInPalette>>(builtInJson)
            val dedup = json.decodeFromString<Map<String, String>>(dedupMapJson)
            val nwh = json.decodeFromString<RawNwhBundle>(noWayHomeJson)

            val resolved = ArrayList<ThemeDefinition>(shipped.size + builtIn.size)
            val byId = LinkedHashMap<String, ThemeDefinition>(shipped.size + builtIn.size)
            for (raw in shipped) {
                val id = raw.id?.takeIf { it.isNotBlank() } ?: resolvePaletteSlug(raw.name)
                val primary = ThemeColor.parseHex(raw.primary)
                val accent = ThemeColor.parseHex(raw.accent)
                val background = ThemeColor.parseHex(raw.background)
                val surface = ThemeColor.parseHex(raw.surface)
                val text = ThemeColor.parseHex(raw.text)
                val def = ThemeDefinition(
                    id = id,
                    name = raw.name,
                    category = raw.category,
                    source = ThemeSource.SHIPPED_PALETTE,
                    primary = primary,
                    accent = accent,
                    background = background,
                    surface = surface,
                    text = text,
                    gridTokens = deriveGridTokens(primary, accent, background, surface),
                    meta = raw.meta,
                )
                check(byId.putIfAbsent(id, def) == null) { "Duplicate theme id '$id'" }
                resolved.add(def)
            }
            for (raw in builtIn) {
                val def = ThemeDefinition(
                    id = raw.id,
                    name = raw.name,
                    category = raw.category,
                    source = ThemeSource.BUILT_IN,
                    primary = ThemeColor.parseHex(raw.primary),
                    accent = ThemeColor.parseHex(raw.accent),
                    background = ThemeColor.parseHex(raw.background),
                    surface = ThemeColor.parseHex(raw.surface),
                    text = ThemeColor.parseHex(raw.text),
                    gridTokens = SurfaceGridTokens(
                        lightSquare = ThemeColor.parseHex(raw.board.lightSquare),
                        darkSquare = ThemeColor.parseHex(raw.board.darkSquare),
                        highlight = ThemeColor.parseHex(raw.board.highlight),
                    ),
                )
                check(byId.putIfAbsent(raw.id, def) == null) { "Duplicate theme id '${raw.id}'" }
                resolved.add(def)
            }
            check(resolved.size == EXPECTED_TOTAL_BASE_THEMES) {
                "Expected $EXPECTED_TOTAL_BASE_THEMES base themes, found ${resolved.size}"
            }
            return ThemeCatalog(resolved, byId, dedup, nwh)
        }

        fun resolvePaletteSlug(name: String): String {
            val slug = name.lowercase()
                .replace(Regex("[^a-z0-9]+"), "_")
                .trim('_')
            return "palette_" + slug.ifEmpty { "palette" }
        }

        fun deriveGridTokens(
            primary: ThemeColor,
            accent: ThemeColor,
            background: ThemeColor,
            surface: ThemeColor,
        ): SurfaceGridTokens {
            var light = if (background.relativeLuminance() >= surface.relativeLuminance()) background else surface
            var dark = if (background.relativeLuminance() >= surface.relativeLuminance()) surface else background
            if (abs(light.relativeLuminance() - dark.relativeLuminance()) < 0.06) {
                dark = primary
            }
            if (light.relativeLuminance() < dark.relativeLuminance()) {
                val tmp = light
                light = dark
                dark = tmp
            }
            return SurfaceGridTokens(light, dark, accent)
        }
    }
}
