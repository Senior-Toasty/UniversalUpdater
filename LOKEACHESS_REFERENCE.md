# LokeaChess theme reference

Source material only. Each heading is the original file path; contents are copied unchanged.

## app/src/main/kotlin/com/lokeachess/app/data/ThemePreferences.kt

~~~~~~kt
package com.lokeachess.app.data

import android.content.Context
import com.lokeachess.app.audio.ChessSoundPlayer
import com.lokeachess.core.chess.game.PremoveMode
import com.lokeachess.core.designsystem.theme.LokeTheme
import com.lokeachess.core.designsystem.theme.LokeachessColors
import com.lokeachess.core.designsystem.theme.defaultBoardColors
import com.lokeachess.core.designsystem.theme.lokeThemeFromTokens
import com.lokeachess.core.designsystem.theme.withPremoveColors
import com.lokeachess.core.designsystem.theme.withThemedPieces
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.withContext
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import androidx.compose.ui.graphics.Color
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.pow
import kotlin.math.sin
import kotlin.math.sqrt

const val DEFAULT_THEME_ID = "mint_club"
const val DEFAULT_PIECE_SET_ID = "staunty"
const val CHERRY_BLOSSOM_THEME_ID = "palette_cherry_blossom"
const val BOIPELOS_PICK_THEME_ID = "palette_boipelo_s_pick"
const val NO_WAY_HOME_THEME_ID = "palette_no_way_home"
const val NO_WAY_HOME_BOARD_SQUARE_ALPHA = 0.84f
val NO_WAY_HOME_LIGHT_RED = Color(0xFFE72020)
val NO_WAY_HOME_THIRD_BACKGROUND = Color(0xFFE72020)
val NO_WAY_HOME_THIRD_BUTTON_NAVY = Color(0xFF223057)
val NO_WAY_HOME_THIRD_SURFACE = Color(0xFF223057)
val NO_WAY_HOME_THIRD_TEXT = Color(0xFFFFFFFF)
val NO_WAY_HOME_THIRD_LIGHT_SQUARE = Color(0xFFF6ECEC)
val NO_WAY_HOME_THIRD_DARK_SQUARE = Color(0xFF223057)
val NO_WAY_HOME_DARK_PRIMARY = Color(0xFFE8ECF2)
val NO_WAY_HOME_DARK_ACCENT = Color(0xFFB8C0CC)
val NO_WAY_HOME_DARK_BACKGROUND = Color(0xFF000000)
val NO_WAY_HOME_DARK_SURFACE = Color(0xFF0D0E11)
val NO_WAY_HOME_DARK_TEXT = Color(0xFFF4F6F9)
val NO_WAY_HOME_DARK_LIGHT_SQUARE = Color(0xFF868B94)
val NO_WAY_HOME_DARK_DARK_SQUARE = Color(0xFF30343B)
val NO_WAY_HOME_DARK_WEB = Color(0xFFC8D0DC)
const val NO_WAY_HOME_DARK_SPIDER_FILL_ALPHA = 0.86f
const val NO_WAY_HOME_DARK_SPIDER_OUTLINE_ALPHA = 1.0f
const val NO_WAY_HOME_DARK_WEB_BACKDROP_ALPHA = 0.52f
const val NO_WAY_HOME_LIGHT_SPIDER_FILL_ALPHA = 0.86f
const val NO_WAY_HOME_LIGHT_SPIDER_OUTLINE_ALPHA = 1.0f
const val NO_WAY_HOME_LIGHT_WEB_BACKDROP_ALPHA = 0.60f
const val NO_WAY_HOME_THIRD_SPIDER_FILL_ALPHA = 0.96f
const val NO_WAY_HOME_THIRD_SPIDER_OUTLINE_ALPHA = 1.0f
const val NO_WAY_HOME_THIRD_WEB_BACKDROP_ALPHA = 0.85f
const val NO_WAY_HOME_TRANSLUCENT_SURFACE_ALPHA = 0.78f
const val NO_WAY_HOME_TRANSLUCENT_BUTTON_ALPHA = 0.86f
const val LEGACY_BRAND_NEW_DAY_THEME_ID = "palette_brand_new_day"
const val LEGACY_CRIMSON_WEB_THEME_ID = "palette_crimson_web"
const val LEGACY_SCARLET_VIGIL_THEME_ID = "palette_scarlet_vigil"
private val BUILTIN_PALETTE_MIGRATIONS = mapOf(
    LEGACY_BRAND_NEW_DAY_THEME_ID to NO_WAY_HOME_THEME_ID,
    LEGACY_CRIMSON_WEB_THEME_ID to NO_WAY_HOME_THEME_ID,
    LEGACY_SCARLET_VIGIL_THEME_ID to NO_WAY_HOME_THEME_ID,
)

/** App appearance mode controlling light/dark UI surfaces without altering board colours. */
enum class AppearanceMode(val label: String) {
    SYSTEM("System"),
    LIGHT("Light"),
    DARK("Dark"),
}

/** Per-theme appearance mode available on No Way Home. */
enum class ThemeVariantMode(val label: String) {
    LIGHT("Light"),
    DARK("Dark"),
    THIRD("Third"),
    SYSTEM("Follow system"),
}

fun supportsThemeVariantPicker(palette: BoardPalette): Boolean =
    palette.id == NO_WAY_HOME_THEME_ID

fun supportsThemeVariantPicker(themeId: String, category: String = ""): Boolean =
    themeId == NO_WAY_HOME_THEME_ID

/** Restored themes explicitly exempt from the CIEDE2000 near-duplicate rule. */
val NEAR_DUPLICATE_EXEMPT_THEME_IDS: Set<String> = setOf(
    CHERRY_BLOSSOM_THEME_ID,
    BOIPELOS_PICK_THEME_ID,
)

data class AppPreferences(
    val themeId: String = DEFAULT_THEME_ID,
    val appearanceMode: AppearanceMode = AppearanceMode.SYSTEM,
    val showCoordinates: Boolean = true,
    val highlightLegalMoves: Boolean = true,
    val premoveMode: PremoveMode = PremoveMode.ONE,
    val moveSounds: Boolean = true,
    val soundVolume: Float = ChessSoundPlayer.DEFAULT_VOLUME,
    val explosionSounds: Boolean = true,
    val favouriteThemeIds: Set<String> = emptySet(),
    val themeModes: Map<String, ThemeVariantMode> = emptyMap(),
    val pieceSetId: String = DEFAULT_PIECE_SET_ID,
    val analysisEngineEnabled: Boolean = true,
) {
    val boardPaletteId: String get() = themeId

    val premoves: Boolean get() = premoveMode != PremoveMode.OFF

    fun variantModeFor(paletteId: String): ThemeVariantMode =
        themeModes[paletteId] ?: ThemeVariantMode.SYSTEM

    fun resolveIsDark(paletteId: String, systemDark: Boolean): Boolean =
        when (variantModeFor(paletteId)) {
            ThemeVariantMode.LIGHT -> false
            ThemeVariantMode.DARK -> true
            ThemeVariantMode.THIRD -> false
            ThemeVariantMode.SYSTEM -> when (appearanceMode) {
                AppearanceMode.LIGHT -> false
                AppearanceMode.DARK -> true
                AppearanceMode.SYSTEM -> systemDark
            }
        }

    fun isThirdMode(paletteId: String): Boolean =
        variantModeFor(paletteId) == ThemeVariantMode.THIRD
}

class ThemePreferencesRepository(
    context: Context,
    loadCatalogSynchronously: Boolean = true,
) {
    private val appContext = context.applicationContext
    private val prefs = appContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
    private val json = Json { ignoreUnknownKeys = true }
    @Volatile
    private var paletteMigrations: Map<String, String> = if (loadCatalogSynchronously) {
        runCatching {
            appContext.assets.open("themes/palette_dedup_map.json").bufferedReader().use { reader ->
                json.decodeFromString<Map<String, String>>(reader.readText())
            }
        }.getOrDefault(BUILTIN_PALETTE_MIGRATIONS)
    } else {
        BUILTIN_PALETTE_MIGRATIONS
    }
    @Volatile
    private var validThemeIds: Set<String> = if (loadCatalogSynchronously) {
        runCatching {
            val loaded = appContext.assets.open("themes/palettes.json").bufferedReader().use { reader ->
                json.decodeFromString<List<ThemePalette>>(reader.readText())
            }
            val assetIds = BoardPalettes.fromThemePalettes(loaded).mapTo(mutableSetOf()) { it.id }
            if (assetIds.isEmpty()) emptySet() else assetIds + BoardPalettes.builtIn.map { it.id }
        }.getOrDefault(emptySet())
    } else {
        emptySet()
    }

    private val _state = MutableStateFlow(read())
    val state: StateFlow<AppPreferences> = _state.asStateFlow()

    init {
        prefs.edit()
            .remove(KEY_PIECE_STYLE)
            .apply()
    }

    /**
     * Applies the palette catalogue and migration table loaded off the main thread,
     * migrating or falling back any saved theme or favourite IDs only if they changed.
     */
    fun applyPaletteCatalog(migrations: Map<String, String>, validIds: Set<String>) {
        if (migrations.isNotEmpty()) paletteMigrations = migrations
        if (validIds.isNotEmpty()) validThemeIds = validIds
        val current = _state.value
        val resolvedTheme = resolveSavedThemeId(current.themeId, paletteMigrations, validThemeIds)
        val resolvedFavourites = migrateFavouriteThemeIds(current.favouriteThemeIds, paletteMigrations, validThemeIds)
        val resolvedModes = migrateThemeModes(current.themeModes, paletteMigrations, validThemeIds)
        if (resolvedTheme != current.themeId ||
            resolvedFavourites != current.favouriteThemeIds ||
            resolvedModes != current.themeModes
        ) {
            update {
                it.copy(
                    themeId = resolvedTheme,
                    favouriteThemeIds = resolvedFavourites,
                    themeModes = resolvedModes,
                )
            }
        }
    }

    fun setBoardPalette(paletteId: String) = update { it.copy(themeId = paletteId) }

    fun setAppearanceMode(mode: AppearanceMode) = update { it.copy(appearanceMode = mode) }

    fun toggleFavouriteTheme(paletteId: String) = update { current ->
        val next = if (paletteId in current.favouriteThemeIds) {
            current.favouriteThemeIds - paletteId
        } else {
            current.favouriteThemeIds + paletteId
        }
        current.copy(favouriteThemeIds = next)
    }

    fun setThemeVariantMode(themeId: String, mode: ThemeVariantMode) = update { current ->
        val next = current.themeModes.toMutableMap()
        if (mode == ThemeVariantMode.SYSTEM) {
            next.remove(themeId)
        } else {
            next[themeId] = mode
        }
        current.copy(themeModes = next)
    }

    fun setPieceSet(pieceSetId: String) = update {
        it.copy(pieceSetId = pieceSetId.ifBlank { DEFAULT_PIECE_SET_ID })
    }

    fun setShowCoordinates(enabled: Boolean) = update { it.copy(showCoordinates = enabled) }

    fun setHighlightLegalMoves(enabled: Boolean) = update { it.copy(highlightLegalMoves = enabled) }

    fun setPremoveMode(mode: PremoveMode) = update { it.copy(premoveMode = mode) }

    fun setPremoves(enabled: Boolean) =
        setPremoveMode(if (enabled) PremoveMode.ONE else PremoveMode.OFF)

    fun setMoveSounds(enabled: Boolean) = update { it.copy(moveSounds = enabled) }

    fun setSoundVolume(volume: Float) = update { it.copy(soundVolume = volume.coerceIn(0f, 1f)) }

    fun setExplosionSounds(enabled: Boolean) = update { it.copy(explosionSounds = enabled) }

    fun setAnalysisEngineEnabled(enabled: Boolean) = update { it.copy(analysisEngineEnabled = enabled) }

    fun reset() {
        prefs.edit().clear().apply()
        _state.value = AppPreferences()
    }

    private fun update(transform: (AppPreferences) -> AppPreferences) {
        val next = transform(_state.value)
        prefs.edit()
            .putString(KEY_THEME, next.themeId)
            .putString(KEY_APPEARANCE_MODE, next.appearanceMode.name)
            .putStringSet(KEY_FAVOURITE_THEMES, HashSet(next.favouriteThemeIds))
            .putString(KEY_THEME_MODES, encodeThemeModes(next.themeModes))
            .putString(KEY_PIECE_SET, next.pieceSetId)
            .putBoolean(KEY_COORDINATES, next.showCoordinates)
            .putBoolean(KEY_LEGAL_MOVES, next.highlightLegalMoves)
            .putBoolean(KEY_PREMOVES, next.premoves)
            .putString(KEY_PREMOVE_MODE, next.premoveMode.name)
            .putBoolean(KEY_SOUNDS, next.moveSounds)
            .putFloat(KEY_SOUND_VOLUME, next.soundVolume)
            .putBoolean(KEY_EXPLOSION_SOUNDS, next.explosionSounds)
            .putBoolean(KEY_ANALYSIS_ENGINE_ENABLED, next.analysisEngineEnabled)
            .apply()
        _state.value = next
    }

    private fun read(): AppPreferences = AppPreferences(
        themeId = resolveSavedThemeId(
            id = prefs.getString(KEY_THEME, null)
                ?: prefs.getString(KEY_BOARD_PALETTE, null)
                ?: DEFAULT_THEME_ID,
            migrations = paletteMigrations,
            validIds = validThemeIds,
        ),
        appearanceMode = readAppearanceMode(prefs),
        showCoordinates = prefs.getBoolean(KEY_COORDINATES, true),
        highlightLegalMoves = prefs.getBoolean(KEY_LEGAL_MOVES, true),
        premoveMode = readPremoveMode(prefs),
        moveSounds = prefs.getBoolean(KEY_SOUNDS, true),
        soundVolume = prefs.getFloat(KEY_SOUND_VOLUME, ChessSoundPlayer.DEFAULT_VOLUME)
            .coerceIn(0f, 1f),
        explosionSounds = prefs.getBoolean(KEY_EXPLOSION_SOUNDS, true),
        favouriteThemeIds = migrateFavouriteThemeIds(
            ids = prefs.getStringSet(KEY_FAVOURITE_THEMES, emptySet()).orEmpty(),
            migrations = paletteMigrations,
            validIds = validThemeIds,
        ),
        themeModes = decodeThemeModes(
            raw = prefs.getString(KEY_THEME_MODES, null),
            migrations = paletteMigrations,
            validIds = validThemeIds,
        ),
        pieceSetId = prefs.getString(KEY_PIECE_SET, DEFAULT_PIECE_SET_ID)
            ?.takeIf { it.isNotBlank() }
            ?: DEFAULT_PIECE_SET_ID,
        analysisEngineEnabled = prefs.getBoolean(KEY_ANALYSIS_ENGINE_ENABLED, true),
    )

    private fun readAppearanceMode(prefs: android.content.SharedPreferences): AppearanceMode {
        val stored = prefs.getString(KEY_APPEARANCE_MODE, null)
        return AppearanceMode.entries.firstOrNull { it.name == stored } ?: AppearanceMode.SYSTEM
    }

    private fun readPremoveMode(prefs: android.content.SharedPreferences): PremoveMode {
        val stored = prefs.getString(KEY_PREMOVE_MODE, null)
        val parsed = PremoveMode.entries.firstOrNull { it.name == stored }
        if (parsed != null) return parsed
        // Builds before the three-way setting only stored a switch.
        return if (prefs.getBoolean(KEY_PREMOVES, true)) PremoveMode.ONE else PremoveMode.OFF
    }

    private fun encodeThemeModes(modes: Map<String, ThemeVariantMode>): String =
        modes.entries
            .filter { it.value != ThemeVariantMode.SYSTEM }
            .sortedBy { it.key }
            .joinToString(",") { "${it.key}:${it.value.name}" }

    private fun decodeThemeModes(
        raw: String?,
        migrations: Map<String, String>,
        validIds: Set<String>,
    ): Map<String, ThemeVariantMode> {
        if (raw.isNullOrBlank()) return emptyMap()
        val result = LinkedHashMap<String, ThemeVariantMode>()
        raw.split(",").forEach { entry ->
            val sep = entry.indexOf(':')
            if (sep <= 0 || sep >= entry.lastIndex) return@forEach
            val rawId = entry.substring(0, sep).trim()
            val rawMode = entry.substring(sep + 1).trim()
            val mode = ThemeVariantMode.entries.firstOrNull { it.name == rawMode } ?: return@forEach
            if (mode == ThemeVariantMode.SYSTEM) return@forEach
            val migratedId = migratePaletteId(rawId, migrations)
            if (validIds.isEmpty() || migratedId in validIds) {
                result[migratedId] = mode
            }
        }
        return result
    }

    private companion object {
        const val PREFS_NAME = "lokeachess_preferences"
        const val KEY_THEME = "theme_id"
        const val KEY_APPEARANCE_MODE = "appearance_mode"
        const val KEY_FAVOURITE_THEMES = "favourite_theme_ids"
        const val KEY_THEME_MODES = "theme_variant_modes"
        const val KEY_PIECE_SET = "piece_set_id"
        const val KEY_BOARD_PALETTE = "board_palette"
        const val KEY_PIECE_STYLE = "piece_style"
        const val KEY_COORDINATES = "show_coordinates"
        const val KEY_LEGAL_MOVES = "highlight_legal_moves"
        const val KEY_PREMOVES = "premoves"
        const val KEY_PREMOVE_MODE = "premove_mode"
        const val KEY_SOUNDS = "move_sounds"
        const val KEY_SOUND_VOLUME = "sound_volume"
        const val KEY_EXPLOSION_SOUNDS = "explosion_sounds"
        const val KEY_ANALYSIS_ENGINE_ENABLED = "analysis_engine_enabled"
    }
}

@Serializable
data class ThemePalette(
    val name: String,
    val category: String = "Palette",
    val primary: String,
    val accent: String,
    val background: String,
    val surface: String,
    val text: String,
    /** Stable id for a renamed catalog entry; defaults to the name slug. */
    val id: String? = null,
    @SerialName("_meta") val meta: String? = null,
)

data class BoardPalette(
    val id: String,
    val name: String,
    val category: String,
    val lightSquare: Color,
    val darkSquare: Color,
    val highlight: Color,
    val accent: Color,
    val primary: Color = accent,
    val background: Color = LokeachessColors.LightBackground,
    val surface: Color = LokeachessColors.LightSurface,
    val text: Color = LokeachessColors.LightOnSurface,
)

object BoardPalettes {
    val builtIn: List<BoardPalette> = listOf(
        BoardPalette(
            id = "mint_club",
            name = "Mint Club",
            category = "Active",
            lightSquare = LokeachessColors.BoardLightDefault,
            darkSquare = LokeachessColors.BoardDarkDefault,
            highlight = LokeachessColors.BoardHighlightDefault,
            accent = LokeachessColors.LightPrimary,
            primary = LokeachessColors.LightPrimary,
            background = LokeachessColors.LightBackground,
            surface = LokeachessColors.LightSurface,
            text = LokeachessColors.LightOnSurface,
        ),
        BoardPalette(
            id = "sky_mist",
            name = "Sky Mist",
            category = "Cool",
            lightSquare = Color(0xFFF3F6FD),
            darkSquare = LokeachessColors.LightTertiaryContainer,
            highlight = LokeachessColors.BoardHighlightDefault,
            accent = LokeachessColors.LightTertiary,
            primary = LokeachessColors.LightTertiary,
            background = LokeachessColors.WashLilacLight,
            surface = Color(0xFFEEF3FC),
            text = LokeachessColors.LightOnSurface,
        ),
        BoardPalette(
            id = "sunny_oak",
            name = "Sunny Oak",
            category = "Warm",
            lightSquare = Color(0xFFFAF6EB),
            darkSquare = LokeachessColors.LightSurfaceContainerHighest,
            highlight = LokeachessColors.BoardHighlightDefault,
            accent = LokeachessColors.LightOnSurfaceVariant,
            primary = LokeachessColors.LightSecondary,
            background = LokeachessColors.WashButterLight,
            surface = Color(0xFFF7F0DC),
            text = LokeachessColors.LightOnSurface,
        ),
        BoardPalette(
            id = "coral_clay",
            name = "Coral Clay",
            category = "Playful",
            lightSquare = Color(0xFFFDF3F0),
            darkSquare = LokeachessColors.LightSecondaryContainer,
            highlight = LokeachessColors.BoardHighlightDefault,
            accent = LokeachessColors.LightSecondary,
            primary = LokeachessColors.LightSecondary,
            background = LokeachessColors.WashBlushLight,
            surface = Color(0xFFFBEEEA),
            text = LokeachessColors.LightOnSurface,
        ),
    )

    private val NON_ALPHANUMERIC = Regex("[^a-z0-9]+")

    fun resolve(paletteId: String, available: List<BoardPalette>): BoardPalette =
        available.firstOrNull { it.id == paletteId } ?: builtIn.first()

    fun fromThemePalettes(palettes: List<ThemePalette>): List<BoardPalette> =
        palettes.mapNotNull { palette ->
            val background = parseHexColor(palette.background) ?: return@mapNotNull null
            val surface = parseHexColor(palette.surface) ?: return@mapNotNull null
            val primary = parseHexColor(palette.primary) ?: return@mapNotNull null
            val accent = parseHexColor(palette.accent) ?: return@mapNotNull null
            val highlight = accent

            var light = if (relativeLuminance(background) >= relativeLuminance(surface)) background else surface
            var dark = if (light == background) surface else background
            if (abs(relativeLuminance(light) - relativeLuminance(dark)) < 0.06f) {
                dark = primary
            }
            if (relativeLuminance(light) < relativeLuminance(dark)) {
                val swap = light
                light = dark
                dark = swap
            }
            BoardPalette(
                id = palette.id ?: "palette_${slug(palette.name)}",
                name = palette.name,
                category = palette.category,
                lightSquare = light,
                darkSquare = dark,
                highlight = highlight,
                accent = accent,
                primary = primary,
                background = background,
                surface = surface,
                text = parseHexColor(palette.text) ?: LokeachessColors.LightOnSurface,
            )
        }

    fun parseHexColor(hex: String): Color? {
        val cleaned = hex.trim().removePrefix("#")
        val value = when (cleaned.length) {
            6 -> cleaned.toLongOrNull(16)?.let { it or 0xFF000000L }
            8 -> cleaned.toLongOrNull(16)
            else -> null
        } ?: return null
        return Color(value)
    }

    fun relativeLuminance(color: Color): Float =
        0.2126f * linearize(color.red) + 0.7152f * linearize(color.green) + 0.0722f * linearize(color.blue)

    private fun linearize(channel: Float): Float =
        if (channel <= 0.03928f) channel / 12.92f else Math.pow(((channel + 0.055f) / 1.055f).toDouble(), 2.4).toFloat()

    private fun slug(name: String): String =
        name.lowercase().replace(NON_ALPHANUMERIC, "_").trim('_').ifBlank { "palette" }
}

class PaletteAssetLoader(private val context: Context) {
    private val json = Json { ignoreUnknownKeys = true }
    private val mutex = Mutex()
    private val migrationsMutex = Mutex()
    @Volatile
    private var cached: List<ThemePalette>? = null
    @Volatile
    private var cachedMigrations: Map<String, String>? = null

    /**
     * Parses the bundled palette catalogue once per process. Every caller (activity
     * recreation, the theme screen, tests) shares the same list instead of paying for
     * another JSON decode of ~300 palettes.
     */
    suspend fun load(): List<ThemePalette> {
        cached?.let { return it }
        return mutex.withLock {
            cached ?: withContext(Dispatchers.IO) {
                runCatching {
                    context.applicationContext.assets.open("themes/palettes.json").bufferedReader().use { reader ->
                        json.decodeFromString<List<ThemePalette>>(reader.readText())
                    }
                }.getOrElse { emptyList() }
            }.also { loaded ->
                if (loaded.isNotEmpty()) cached = loaded
            }
        }
    }

    /** Parses the palette rename/migration table once per process on [Dispatchers.IO]. */
    suspend fun loadMigrations(): Map<String, String> {
        cachedMigrations?.let { return it }
        return migrationsMutex.withLock {
            cachedMigrations ?: withContext(Dispatchers.IO) {
                runCatching {
                    context.applicationContext.assets.open("themes/palette_dedup_map.json").bufferedReader().use { reader ->
                        json.decodeFromString<Map<String, String>>(reader.readText())
                    }
                }.getOrDefault(BUILTIN_PALETTE_MIGRATIONS)
            }.also { loaded ->
                cachedMigrations = loaded
            }
        }
    }
}

internal fun migratePaletteId(id: String, migrations: Map<String, String>): String {
    var current = id
    val seen = mutableSetOf<String>()
    while (current in migrations && current !in seen) {
        seen += current
        current = migrations.getValue(current)
    }
    return current
}

internal fun resolveSavedThemeId(
    id: String,
    migrations: Map<String, String>,
    validIds: Set<String>,
    fallback: String = DEFAULT_THEME_ID,
): String {
    val migrated = migratePaletteId(id, migrations)
    return if (validIds.isEmpty() || migrated in validIds) migrated else fallback
}

internal fun migrateFavouriteThemeIds(
    ids: Set<String>,
    migrations: Map<String, String>,
    validIds: Set<String>,
): Set<String> = ids.mapNotNullTo(linkedSetOf()) { raw ->
    val migrated = migratePaletteId(raw, migrations)
    if (validIds.isEmpty() || migrated in validIds) migrated else null
}

internal fun migrateThemeModes(
    modes: Map<String, ThemeVariantMode>,
    migrations: Map<String, String>,
    validIds: Set<String>,
): Map<String, ThemeVariantMode> {
    if (modes.isEmpty()) return emptyMap()
    val result = LinkedHashMap<String, ThemeVariantMode>()
    modes.forEach { (rawId, mode) ->
        if (mode == ThemeVariantMode.SYSTEM) return@forEach
        val migrated = migratePaletteId(rawId, migrations)
        if (validIds.isEmpty() || migrated in validIds) {
            result[migrated] = mode
        }
    }
    return result
}

/**
 * Perceptual colour difference using CIEDE2000 (Sharma, Wu, Dalal 2005) with D65 white point.
 */
internal fun ciede2000(a: Color, b: Color): Double {
    val (l1, a1, b1) = colorToLab(a)
    val (l2, a2, b2) = colorToLab(b)
    return ciede2000Lab(l1, a1, b1, l2, a2, b2)
}

internal fun isNearDuplicatePalette(
    a: BoardPalette,
    b: BoardPalette,
    threshold: Double = 10.0,
): Boolean {
    if (a.id in NEAR_DUPLICATE_EXEMPT_THEME_IDS || b.id in NEAR_DUPLICATE_EXEMPT_THEME_IDS) {
        return false
    }
    return ciede2000(a.lightSquare, b.lightSquare) < threshold &&
        ciede2000(a.darkSquare, b.darkSquare) < threshold
}

internal fun ciede2000Lab(
    l1: Double,
    a1: Double,
    b1: Double,
    l2: Double,
    a2: Double,
    b2: Double,
): Double {
    val c1 = sqrt(a1 * a1 + b1 * b1)
    val c2 = sqrt(a2 * a2 + b2 * b2)
    val avgC = (c1 + c2) / 2.0
    val pow25_7 = 25.0.pow(7.0)
    val g = 0.5 * (1.0 - sqrt(avgC.pow(7.0) / (avgC.pow(7.0) + pow25_7)))

    val a1p = (1.0 + g) * a1
    val a2p = (1.0 + g) * a2
    val c1p = sqrt(a1p * a1p + b1 * b1)
    val c2p = sqrt(a2p * a2p + b2 * b2)

    val h1p = hueAngleDeg(b1, a1p)
    val h2p = hueAngleDeg(b2, a2p)

    val deltaLp = l2 - l1
    val deltaCp = c2p - c1p
    val deltaHpDeg = when {
        c1p * c2p == 0.0 -> 0.0
        abs(h2p - h1p) <= 180.0 -> h2p - h1p
        h2p - h1p > 180.0 -> h2p - h1p - 360.0
        else -> h2p - h1p + 360.0
    }
    val deltaHp = 2.0 * sqrt(c1p * c2p) * sin(degToRad(deltaHpDeg / 2.0))

    val avgLp = (l1 + l2) / 2.0
    val avgCp = (c1p + c2p) / 2.0
    val avgHp = when {
        c1p * c2p == 0.0 -> h1p + h2p
        abs(h1p - h2p) <= 180.0 -> (h1p + h2p) / 2.0
        h1p + h2p < 360.0 -> (h1p + h2p + 360.0) / 2.0
        else -> (h1p + h2p - 360.0) / 2.0
    }

    val t = 1.0 -
        0.17 * cos(degToRad(avgHp - 30.0)) +
        0.24 * cos(degToRad(2.0 * avgHp)) +
        0.32 * cos(degToRad(3.0 * avgHp + 6.0)) -
        0.20 * cos(degToRad(4.0 * avgHp - 63.0))

    val deltaTheta = 30.0 * exp(-((avgHp - 275.0) / 25.0).pow(2.0))
    val rC = 2.0 * sqrt(avgCp.pow(7.0) / (avgCp.pow(7.0) + pow25_7))
    val lTerm = (avgLp - 50.0).pow(2.0)
    val sL = 1.0 + (0.015 * lTerm) / sqrt(20.0 + lTerm)
    val sC = 1.0 + 0.045 * avgCp
    val sH = 1.0 + 0.015 * avgCp * t
    val rT = -sin(degToRad(2.0 * deltaTheta)) * rC

    val lPart = deltaLp / sL
    val cPart = deltaCp / sC
    val hPart = deltaHp / sH
    return sqrt(lPart * lPart + cPart * cPart + hPart * hPart + rT * cPart * hPart)
}

private fun colorToLab(color: Color): Triple<Double, Double, Double> {
    val r = srgbToLinear(color.red.toDouble())
    val g = srgbToLinear(color.green.toDouble())
    val b = srgbToLinear(color.blue.toDouble())

    val x = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047
    val y = (0.2126729 * r + 0.7151522 * g + 0.0721750 * b) / 1.00000
    val z = (0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883

    val fx = labF(x)
    val fy = labF(y)
    val fz = labF(z)
    return Triple(116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz))
}

private fun srgbToLinear(c: Double): Double =
    if (c <= 0.04045) c / 12.92 else ((c + 0.055) / 1.055).pow(2.4)

private fun labF(t: Double): Double {
    val delta = 6.0 / 29.0
    return if (t > delta * delta * delta) t.pow(1.0 / 3.0) else t / (3.0 * delta * delta) + 4.0 / 29.0
}

private fun hueAngleDeg(y: Double, x: Double): Double {
    if (y == 0.0 && x == 0.0) return 0.0
    val deg = atan2(y, x) * (180.0 / PI)
    return if (deg >= 0.0) deg else deg + 360.0
}

private fun degToRad(deg: Double): Double = deg * (PI / 180.0)

fun AppPreferences.toLokeTheme(
    palette: BoardPalette,
    darkTheme: Boolean,
    variantOverride: ThemeVariantMode? = null,
): LokeTheme {
    val activeVariant = variantOverride ?: variantModeFor(palette.id)
    val isThird = supportsThemeVariantPicker(palette) && activeVariant == ThemeVariantMode.THIRD
    val effectiveDark = when (activeVariant) {
        ThemeVariantMode.LIGHT -> false
        ThemeVariantMode.DARK -> true
        ThemeVariantMode.THIRD -> false
        ThemeVariantMode.SYSTEM -> darkTheme
    }
    if (palette.id == NO_WAY_HOME_THEME_ID && isThird) {
        return buildNoWayHomeThirdTheme(palette)
    }
    val isNoWayHomeLight = !effectiveDark && palette.id == NO_WAY_HOME_THEME_ID
    val isNoWayHomeDark = effectiveDark && palette.id == NO_WAY_HOME_THEME_ID
    val effectivePrimary = when {
        isNoWayHomeLight -> NO_WAY_HOME_LIGHT_RED
        isNoWayHomeDark -> NO_WAY_HOME_DARK_PRIMARY
        else -> palette.primary
    }
    val effectiveAccent = if (isNoWayHomeDark) NO_WAY_HOME_DARK_ACCENT else palette.accent
    val effectiveBoardLight = if (isNoWayHomeDark) NO_WAY_HOME_DARK_LIGHT_SQUARE else palette.lightSquare
    val effectiveBoardDark = when {
        isNoWayHomeLight -> NO_WAY_HOME_LIGHT_RED
        isNoWayHomeDark -> NO_WAY_HOME_DARK_DARK_SQUARE
        else -> palette.darkSquare
    }
    val tintSeed = com.lokeachess.core.designsystem.theme.selectThemeTintSeed(
        effectivePrimary,
        effectiveAccent,
    )
    val baseTheme = lokeThemeFromTokens(
        id = palette.id,
        name = palette.name,
        category = palette.category,
        isDark = effectiveDark,
        primary = effectivePrimary,
        accent = effectiveAccent,
        background = when {
            isNoWayHomeDark -> NO_WAY_HOME_DARK_BACKGROUND
            effectiveDark -> androidx.compose.ui.graphics.lerp(LokeachessColors.DarkBackground, tintSeed, 0.11f)
            else -> palette.background
        },
        surface = when {
            isNoWayHomeDark -> NO_WAY_HOME_DARK_SURFACE
            effectiveDark -> androidx.compose.ui.graphics.lerp(LokeachessColors.DarkSurface, tintSeed, 0.15f)
            else -> palette.surface
        },
        text = when {
            isNoWayHomeDark -> NO_WAY_HOME_DARK_TEXT
            effectiveDark -> LokeachessColors.DarkOnSurface
            else -> palette.text
        },
        boardLight = effectiveBoardLight,
        boardDark = effectiveBoardDark,
        preservePureBlackBackground = isNoWayHomeDark,
    )
    return if (palette.id == NO_WAY_HOME_THEME_ID) {
        withNoWayHomeTranslucency(baseTheme)
    } else {
        baseTheme
    }
}

private fun buildNoWayHomeThirdTheme(palette: BoardPalette): LokeTheme {
    val navy = NO_WAY_HOME_THIRD_BUTTON_NAVY
    val translucentCard = navy.copy(alpha = NO_WAY_HOME_TRANSLUCENT_SURFACE_ALPHA)
    val translucentButton = navy.copy(alpha = NO_WAY_HOME_TRANSLUCENT_BUTTON_ALPHA)
    val scheme = androidx.compose.material3.darkColorScheme(
        primary = translucentButton,
        onPrimary = Color.White,
        primaryContainer = translucentCard,
        onPrimaryContainer = Color.White,
        secondary = translucentButton,
        onSecondary = Color.White,
        secondaryContainer = translucentCard,
        onSecondaryContainer = Color.White,
        tertiary = translucentButton,
        onTertiary = Color.White,
        tertiaryContainer = translucentCard,
        onTertiaryContainer = Color.White,
        error = LokeachessColors.DarkError,
        onError = LokeachessColors.DarkOnError,
        errorContainer = translucentButton,
        onErrorContainer = Color.White,
        background = NO_WAY_HOME_THIRD_BACKGROUND,
        onBackground = Color.White,
        surface = translucentCard,
        onSurface = Color.White,
        surfaceVariant = translucentCard,
        onSurfaceVariant = Color.White,
        surfaceDim = translucentCard,
        surfaceBright = translucentButton,
        surfaceContainerLowest = translucentCard,
        surfaceContainerLow = translucentCard,
        surfaceContainer = translucentCard,
        surfaceContainerHigh = translucentButton,
        surfaceContainerHighest = translucentButton,
        outline = Color.White.copy(alpha = 0.85f),
        outlineVariant = Color.White.copy(alpha = 0.65f),
        inverseSurface = Color.White,
        inverseOnSurface = navy,
        inversePrimary = Color.White,
    )
    val tints = com.lokeachess.core.designsystem.theme.LokeTints(
        washLilac = translucentCard,
        washBlush = translucentCard,
        washMint = translucentCard,
        washButter = translucentCard,
        evalAdvantage = LokeachessColors.EvalAdvantageDark,
    )
    val boardColors = com.lokeachess.core.designsystem.theme.BoardColors(
        lightSquare = NO_WAY_HOME_THIRD_LIGHT_SQUARE,
        darkSquare = NO_WAY_HOME_THIRD_DARK_SQUARE,
        highlight = navy,
        selection = navy.copy(alpha = 0.34f),
        lastMove = navy.copy(alpha = 0.50f),
        legalDestination = navy.copy(alpha = 0.48f),
        coordinateOnLight = Color(0xCC000000),
        coordinateOnDark = Color(0xCCFFFFFF),
        checkGlow = LokeachessColors.LightError.copy(alpha = 0.55f),
        whitePieceFill = Color(0xFFFFFFFF),
        blackPieceFill = Color(0xFF1E2024),
        pieceOutline = Color(0xFF1E2024),
        blackPieceOutline = Color(0xFFF8FAF7),
    ).withThemedPieces(navy).withPremoveColors()
    return LokeTheme(
        id = palette.id,
        name = palette.name,
        category = palette.category,
        isDark = true,
        colorScheme = scheme,
        tints = tints,
        boardColors = boardColors,
    )
}

private fun withNoWayHomeTranslucency(theme: LokeTheme): LokeTheme {
    val s = theme.colorScheme
    val cardAlpha = NO_WAY_HOME_TRANSLUCENT_SURFACE_ALPHA
    val buttonAlpha = NO_WAY_HOME_TRANSLUCENT_BUTTON_ALPHA
    val scheme = s.copy(
        primary = s.primary.copy(alpha = buttonAlpha),
        primaryContainer = s.primaryContainer.copy(alpha = cardAlpha),
        secondaryContainer = s.secondaryContainer.copy(alpha = cardAlpha),
        tertiaryContainer = s.tertiaryContainer.copy(alpha = cardAlpha),
        surface = s.surface.copy(alpha = cardAlpha),
        surfaceVariant = s.surfaceVariant.copy(alpha = cardAlpha),
        surfaceDim = s.surfaceDim.copy(alpha = cardAlpha),
        surfaceBright = s.surfaceBright.copy(alpha = buttonAlpha),
        surfaceContainerLowest = s.surfaceContainerLowest.copy(alpha = cardAlpha),
        surfaceContainerLow = s.surfaceContainerLow.copy(alpha = cardAlpha),
        surfaceContainer = s.surfaceContainer.copy(alpha = cardAlpha),
        surfaceContainerHigh = s.surfaceContainerHigh.copy(alpha = buttonAlpha),
        surfaceContainerHighest = s.surfaceContainerHighest.copy(alpha = buttonAlpha),
    )
    val tints = theme.tints.copy(
        washLilac = theme.tints.washLilac.copy(alpha = cardAlpha),
        washBlush = theme.tints.washBlush.copy(alpha = cardAlpha),
        washMint = theme.tints.washMint.copy(alpha = cardAlpha),
        washButter = theme.tints.washButter.copy(alpha = cardAlpha),
    )
    return theme.copy(colorScheme = scheme, tints = tints)
}

fun AppPreferences.toBoardColors(
    palette: BoardPalette,
    darkTheme: Boolean = false,
): com.lokeachess.core.designsystem.theme.BoardColors {
    val activeVariant = variantModeFor(palette.id)
    val isThird = supportsThemeVariantPicker(palette) && activeVariant == ThemeVariantMode.THIRD
    val effectiveDark = when (activeVariant) {
        ThemeVariantMode.LIGHT -> false
        ThemeVariantMode.DARK -> true
        ThemeVariantMode.THIRD -> false
        ThemeVariantMode.SYSTEM -> darkTheme
    }
    if (palette.id == NO_WAY_HOME_THEME_ID && isThird) {
        return defaultBoardColors(darkTheme = false).copy(
            lightSquare = NO_WAY_HOME_THIRD_LIGHT_SQUARE,
            darkSquare = NO_WAY_HOME_THIRD_DARK_SQUARE,
            highlight = NO_WAY_HOME_THIRD_BUTTON_NAVY,
            lastMove = NO_WAY_HOME_THIRD_BUTTON_NAVY.copy(alpha = 0.50f),
            selection = NO_WAY_HOME_THIRD_BUTTON_NAVY.copy(alpha = 0.34f),
            legalDestination = NO_WAY_HOME_THIRD_BUTTON_NAVY.copy(alpha = 0.48f),
            coordinateOnLight = Color(0xCC000000),
            coordinateOnDark = Color(0xCCFFFFFF),
            pieceOutline = Color(0xFF1E2024),
            blackPieceOutline = Color(0xFFF8FAF7),
        ).withThemedPieces(NO_WAY_HOME_THIRD_BUTTON_NAVY).withPremoveColors()
    }
    val isNoWayHomeLight = !effectiveDark && palette.id == NO_WAY_HOME_THEME_ID
    val isNoWayHomeDark = effectiveDark && palette.id == NO_WAY_HOME_THEME_ID
    val effectivePrimary = when {
        isNoWayHomeLight -> NO_WAY_HOME_LIGHT_RED
        isNoWayHomeDark -> NO_WAY_HOME_DARK_PRIMARY
        else -> palette.primary
    }
    val effectiveAccent = if (isNoWayHomeDark) NO_WAY_HOME_DARK_ACCENT else palette.accent
    val effectiveLightSquare = if (isNoWayHomeDark) NO_WAY_HOME_DARK_LIGHT_SQUARE else palette.lightSquare
    val effectiveDarkSquare = when {
        isNoWayHomeLight -> NO_WAY_HOME_LIGHT_RED
        isNoWayHomeDark -> NO_WAY_HOME_DARK_DARK_SQUARE
        else -> palette.darkSquare
    }
    val base = defaultBoardColors(darkTheme = false)
    val lightLuminance = BoardPalettes.relativeLuminance(effectiveLightSquare)
    val darkLuminance = BoardPalettes.relativeLuminance(effectiveDarkSquare)
    return base.copy(
        lightSquare = effectiveLightSquare,
        darkSquare = effectiveDarkSquare,
        highlight = effectiveAccent,
        lastMove = effectiveAccent.copy(alpha = 0.55f),
        selection = effectiveAccent.copy(alpha = 0.32f),
        legalDestination = effectiveAccent.copy(alpha = 0.48f),
        coordinateOnLight = if (lightLuminance > 0.4f) Color(0x99000000) else Color(0xCCFFFFFF),
        coordinateOnDark = if (darkLuminance > 0.4f) Color(0x99000000) else Color(0xCCFFFFFF),
        pieceOutline = Color(0xFF1E2024),
        blackPieceOutline = Color(0xFFF8FAF7),
    ).withThemedPieces(effectivePrimary).withPremoveColors()
}

val LocalAppPreferences = androidx.compose.runtime.staticCompositionLocalOf { AppPreferences() }

val LocalLokeIsDark = androidx.compose.runtime.staticCompositionLocalOf { false }

val LocalResolvedThemeIsThird = androidx.compose.runtime.staticCompositionLocalOf { false }

val LocalBoardPalettes = androidx.compose.runtime.staticCompositionLocalOf { BoardPalettes.builtIn }
~~~~~~

## app/src/test/kotlin/com/lokeachess/app/data/AppThemeCatalogTest.kt

~~~~~~kt
package com.lokeachess.app.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class AppThemeCatalogTest {

    @Test
    fun buildsCompleteLightAndDarkThemeFromPalette() {
        val palette = BoardPalettes.builtIn.first()
        val preferences = AppPreferences(themeId = palette.id)
        val light = preferences.toLokeTheme(palette, darkTheme = false)
        val dark = preferences.toLokeTheme(palette, darkTheme = true)

        assertEquals(palette.id, light.id)
        assertEquals(palette.name, light.name)
        assertEquals(palette.primary, light.colorScheme.primary)
        assertEquals(palette.accent, light.boardColors.highlight)
        assertNotEquals(light.colorScheme.background, light.colorScheme.surfaceContainerLowest)
        assertTrue(light.colorScheme.onBackground != light.colorScheme.background)
        assertEquals(dark.id, palette.id)
        assertTrue(dark.isDark)
        assertNotEquals(light.colorScheme.background, dark.colorScheme.background)
    }

    @Test
    fun pieceSetDefaultsToStauntyAndObsoletePieceStyleIsAbsent() {
        val preferenceFields = AppPreferences::class.java.declaredFields.map { it.name.lowercase() }
        assertTrue(preferenceFields.none { it.contains("piecestyle") })
        assertEquals(DEFAULT_PIECE_SET_ID, AppPreferences().pieceSetId)
    }

    @Test
    fun legacyPalettePreferenceFallsBackToThemeId() {
        val preferences = AppPreferences(themeId = "sky_mist")
        assertEquals("sky_mist", preferences.boardPaletteId)
        assertTrue(preferences.showCoordinates)
    }

    @Test
    fun restoredAndNoWayHomeThemesExistInCatalogAndAllThemesPassWcagContrast() {
        val json = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }
        val candidates = listOf(
            java.io.File("assets/themes/palettes.json"),
            java.io.File("../assets/themes/palettes.json"),
            java.io.File("../../assets/themes/palettes.json"),
        )
        val file = candidates.firstOrNull { it.exists() }
            ?: error("Could not locate assets/themes/palettes.json from ${java.io.File(".").absolutePath}")
        val catalog = json.decodeFromString<List<ThemePalette>>(file.readText())
        val allPalettes = BoardPalettes.builtIn + BoardPalettes.fromThemePalettes(catalog)
        val byId = allPalettes.associateBy { it.id }

        assertTrue("Cherry Blossom missing", CHERRY_BLOSSOM_THEME_ID in byId)
        assertTrue("Boipelo's Pick missing", BOIPELOS_PICK_THEME_ID in byId)
        assertTrue("No Way Home missing", NO_WAY_HOME_THEME_ID in byId)
        assertEquals("No Way Home", byId[NO_WAY_HOME_THEME_ID]?.name)
        assertEquals("Special", byId[NO_WAY_HOME_THEME_ID]?.category)
        assertTrue(
            "Brand New Day should be renamed to No Way Home",
            allPalettes.none { it.name.equals("Brand New Day", ignoreCase = true) },
        )
        assertTrue(
            "Crimson Web should be renamed to No Way Home",
            allPalettes.none { it.name.equals("Crimson Web", ignoreCase = true) },
        )
        assertTrue(
            "Scarlet Vigil should be renamed back to No Way Home",
            allPalettes.none { it.name.equals("Scarlet Vigil", ignoreCase = true) },
        )

        val prefs = AppPreferences()
        allPalettes.forEach { palette ->
            val light = prefs.toLokeTheme(palette, darkTheme = false)
            val dark = prefs.toLokeTheme(palette, darkTheme = true)
            if (palette.id == NO_WAY_HOME_THEME_ID) {
                assertEquals(NO_WAY_HOME_LIGHT_RED, light.colorScheme.primary.copy(alpha = 1f))
                assertEquals(NO_WAY_HOME_LIGHT_RED, light.boardColors.darkSquare)
                assertEquals(NO_WAY_HOME_DARK_PRIMARY, dark.colorScheme.primary.copy(alpha = 1f))
                assertEquals(NO_WAY_HOME_DARK_BACKGROUND, dark.colorScheme.background)
                assertEquals(NO_WAY_HOME_DARK_LIGHT_SQUARE, dark.boardColors.lightSquare)
                assertEquals(NO_WAY_HOME_DARK_DARK_SQUARE, dark.boardColors.darkSquare)
                assertEquals(palette.lightSquare, light.boardColors.lightSquare)

                // All No Way Home cards, buttons, panels and nav bar must be slightly translucent.
                assertTrue("No Way Home light surface must be translucent", light.colorScheme.surface.alpha < 1f)
                assertTrue("No Way Home light nav bar must be translucent", light.colorScheme.surfaceContainerLowest.alpha < 1f)
                assertTrue("No Way Home light card tint must be translucent", light.tints.washMint.alpha < 1f)
                assertTrue("No Way Home dark surface must be translucent", dark.colorScheme.surface.alpha < 1f)
                assertTrue("No Way Home dark nav bar must be translucent", dark.colorScheme.surfaceContainerLowest.alpha < 1f)
                assertTrue("No Way Home dark card tint must be translucent", dark.tints.washMint.alpha < 1f)

                val bg = dark.colorScheme.background
                assertTrue(
                    "No Way Home dark primary on black background",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(NO_WAY_HOME_DARK_PRIMARY, bg) >= 4.5f,
                )
                assertTrue(
                    "No Way Home dark accent on black background",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(NO_WAY_HOME_DARK_ACCENT, bg) >= 4.5f,
                )
                assertTrue(
                    "No Way Home dark text on black background",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(NO_WAY_HOME_DARK_TEXT, bg) >= 4.5f,
                )
                val spiderComposite = androidx.compose.ui.graphics.Color.White
                    .copy(alpha = NO_WAY_HOME_DARK_SPIDER_FILL_ALPHA)
                    .let { compositeColor(it, bg) }
                val darkCardOverSpider = compositeColor(dark.colorScheme.surface, spiderComposite)
                val lightSpiderComposite = androidx.compose.ui.graphics.Color.Black
                    .copy(alpha = NO_WAY_HOME_LIGHT_SPIDER_FILL_ALPHA)
                    .let { compositeColor(it, light.colorScheme.background) }
                val lightCardOverSpider = compositeColor(light.colorScheme.surface, lightSpiderComposite)
                assertTrue(
                    "No Way Home dark spider must be bright white on pure black",
                    NO_WAY_HOME_DARK_SPIDER_FILL_ALPHA >= 0.80f && NO_WAY_HOME_DARK_SPIDER_OUTLINE_ALPHA == 1.0f,
                )
                assertTrue(
                    "No Way Home dark silver web must be clearly visible",
                    NO_WAY_HOME_DARK_WEB_BACKDROP_ALPHA >= 0.45f,
                )
                assertTrue(
                    "No Way Home dark text readable on translucent card over white spider",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(
                        dark.colorScheme.onSurface,
                        darkCardOverSpider,
                    ) >= 4.5f,
                )
                assertTrue(
                    "No Way Home light spider must be bold black",
                    NO_WAY_HOME_LIGHT_SPIDER_FILL_ALPHA >= 0.80f && NO_WAY_HOME_LIGHT_SPIDER_OUTLINE_ALPHA == 1.0f,
                )
                assertTrue(
                    "No Way Home light text readable on translucent card over black spider",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(
                        light.colorScheme.onSurface,
                        lightCardOverSpider,
                    ) >= 4.5f,
                )
                assertTrue(
                    "No Way Home dark spider visible over pure black",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(
                        spiderComposite,
                        bg,
                    ) >= 10.0f,
                )
                assertTrue(
                    "No Way Home dark board square separation",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(
                        NO_WAY_HOME_DARK_LIGHT_SQUARE,
                        NO_WAY_HOME_DARK_DARK_SQUARE,
                    ) >= 3.0f,
                )
                assertTrue(
                    "No Way Home dark white-piece contrast on dark square",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(
                        androidx.compose.ui.graphics.Color.White,
                        NO_WAY_HOME_DARK_DARK_SQUARE,
                    ) >= 4.5f,
                )
                assertTrue(
                    "No Way Home dark black-piece contrast on light square",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(
                        androidx.compose.ui.graphics.Color(0xFF1E2024),
                        NO_WAY_HOME_DARK_LIGHT_SQUARE,
                    ) >= 4.5f,
                )
                assertTrue(
                    "No Way Home dark coord contrast on light square",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(
                        dark.boardColors.coordinateOnLight,
                        NO_WAY_HOME_DARK_LIGHT_SQUARE,
                    ) >= 4.5f,
                )
                assertTrue(
                    "No Way Home dark coord contrast on dark square",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(
                        dark.boardColors.coordinateOnDark,
                        NO_WAY_HOME_DARK_DARK_SQUARE,
                    ) >= 4.5f,
                )
            } else {
                // Other themes must remain unchanged and opaque.
                assertEquals(
                    "${palette.name} light surface must stay opaque",
                    1f,
                    light.colorScheme.surface.alpha,
                    0.0001f,
                )
                assertEquals(
                    "${palette.name} dark surface must stay opaque",
                    1f,
                    dark.colorScheme.surface.alpha,
                    0.0001f,
                )
                assertEquals(
                    "${palette.name} light washMint must stay opaque",
                    1f,
                    light.tints.washMint.alpha,
                    0.0001f,
                )
                assertEquals(
                    "${palette.name} lightSquare must stay identical across light and dark modes",
                    light.boardColors.lightSquare,
                    dark.boardColors.lightSquare,
                )
                assertEquals(
                    "${palette.name} darkSquare must stay identical across light and dark modes",
                    light.boardColors.darkSquare,
                    dark.boardColors.darkSquare,
                )
            }
        }

        listOf(false, true).forEach { darkTheme ->
            allPalettes.forEach { palette ->
                val theme = prefs.toLokeTheme(palette, darkTheme = darkTheme)
                val s = theme.colorScheme
                val label = "${palette.name} (${palette.id}, ${if (darkTheme) "dark" else "light"})"
                val surfaceBg = compositeColor(s.surface, s.background)
                val primaryBg = compositeColor(s.primary, s.background)
                val secondaryBg = compositeColor(s.secondary, s.background)
                val primaryContainerBg = compositeColor(s.primaryContainer, s.background)
                assertTrue(
                    "$label onPrimary/primary",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(s.onPrimary, primaryBg) >= 4.5f,
                )
                assertTrue(
                    "$label onSecondary/secondary",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(s.onSecondary, secondaryBg) >= 4.5f,
                )
                assertTrue(
                    "$label onBackground/background",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(s.onBackground, s.background) >= 4.5f,
                )
                assertTrue(
                    "$label onSurface/surface",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(s.onSurface, surfaceBg) >= 4.5f,
                )
                assertTrue(
                    "$label onSurfaceVariant/surface",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(s.onSurfaceVariant, surfaceBg) >= 4.5f,
                )
                assertTrue(
                    "$label onPrimaryContainer/primaryContainer",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(s.onPrimaryContainer, primaryContainerBg) >= 4.5f,
                )
                assertTrue(
                    "$label outline/surface",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(compositeColor(s.outline, surfaceBg), surfaceBg) >= 3.0f,
                )
                assertTrue(
                    "$label outlineVariant/surface",
                    com.lokeachess.core.designsystem.theme.wcagContrastRatio(compositeColor(s.outlineVariant, surfaceBg), surfaceBg) >= 3.0f,
                )
            }
        }

        val resignBg = androidx.compose.ui.graphics.Color(0xFFFF0000)
        val resignFg = com.lokeachess.core.designsystem.theme.contrastOn(resignBg)
        assertTrue(
            "Resign button contrast",
            com.lokeachess.core.designsystem.theme.wcagContrastRatio(resignFg, resignBg) >= 4.5f,
        )
    }

    @Test
    fun heroesAndShowsCategoryRemovedAndOlderThemesRestoredAndNoWayHomeThirdMatchesSpec() {
        val json = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }
        val candidates = listOf(
            java.io.File("assets/themes/palettes.json"),
            java.io.File("../assets/themes/palettes.json"),
            java.io.File("../../assets/themes/palettes.json"),
        )
        val file = candidates.firstOrNull { it.exists() }
            ?: error("Could not locate assets/themes/palettes.json from ${java.io.File(".").absolutePath}")
        val catalog = json.decodeFromString<List<ThemePalette>>(file.readText())
        val allPalettes = BoardPalettes.builtIn + BoardPalettes.fromThemePalettes(catalog)
        val byId = allPalettes.associateBy { it.id }

        // All IDs must be unique.
        assertEquals(allPalettes.size, allPalettes.map { it.id }.toSet().size)

        // Entire "Heroes & Shows" category and its 7 added themes must be gone.
        assertTrue(
            "Heroes & Shows category must be removed",
            allPalettes.none { it.category.equals("Heroes & Shows", ignoreCase = true) },
        )
        val removedIds = listOf(
            "palette_starlight_bastion",
            "palette_crosshair_zero",
            "palette_twin_edge",
            "palette_solar_ascent",
            "palette_garrison_crest",
            "palette_tusk_ridge",
            "palette_creek_scout",
        )
        removedIds.forEach { removed ->
            assertTrue("Removed theme still present: $removed", removed !in byId)
        }

        // All 6 previously upgraded themes must be restored to Duo/Gradient.
        val restoredIds = listOf(
            "palette_dusk",
            "palette_berry_glow",
            "palette_golden_ember",
            "palette_midnight_blue",
            "palette_teal_forest",
            "palette_amber_trail",
        )
        restoredIds.forEach { id ->
            val palette = byId[id] ?: error("Restored theme missing: $id")
            assertEquals("Duo/Gradient", palette.category)
        }
        assertEquals(androidx.compose.ui.graphics.Color(0xFF130073), byId.getValue("palette_dusk").background)
        assertEquals(androidx.compose.ui.graphics.Color(0xFF001F7B), byId.getValue("palette_midnight_blue").primary)
        assertEquals(androidx.compose.ui.graphics.Color(0xFF0B2324), byId.getValue("palette_teal_forest").background)
        assertEquals(androidx.compose.ui.graphics.Color(0xFF211504), byId.getValue("palette_amber_trail").background)

        // Only No Way Home supports the variant picker.
        val noWayHome = byId.getValue(NO_WAY_HOME_THEME_ID)
        assertTrue(supportsThemeVariantPicker(noWayHome))
        assertTrue(
            "Only No Way Home should expose the variant picker",
            allPalettes.filter { supportsThemeVariantPicker(it) }.map { it.id } == listOf(NO_WAY_HOME_THEME_ID),
        )

        // Zero CIEDE2000 near-duplicates across the whole catalog (exempting restored themes).
        for (i in allPalettes.indices) {
            for (j in i + 1 until allPalettes.size) {
                val a = allPalettes[i]
                val b = allPalettes[j]
                assertTrue(
                    "Near-duplicate themes found: ${a.name} (${a.id}) vs ${b.name} (${b.id})",
                    !isNearDuplicatePalette(a, b),
                )
            }
        }

        // Verify No Way Home Third mode exact colours, translucency, white icons/labels, and black spider.
        val thirdPrefs = AppPreferences(themeModes = mapOf(NO_WAY_HOME_THEME_ID to ThemeVariantMode.THIRD))
        val nwhThird = thirdPrefs.toLokeTheme(noWayHome, darkTheme = false)
        val s = nwhThird.colorScheme
        assertEquals(androidx.compose.ui.graphics.Color(0xFFE72020), s.background)
        assertEquals(androidx.compose.ui.graphics.Color(0xFF223057), s.primary.copy(alpha = 1f))
        assertEquals(androidx.compose.ui.graphics.Color(0xFF223057), s.surface.copy(alpha = 1f))
        assertEquals(androidx.compose.ui.graphics.Color(0xFF223057), s.surfaceContainerLowest.copy(alpha = 1f))
        assertEquals(androidx.compose.ui.graphics.Color(0xFF223057), s.surfaceContainerLow.copy(alpha = 1f))
        assertEquals(androidx.compose.ui.graphics.Color(0xFF223057), nwhThird.tints.washMint.copy(alpha = 1f))
        assertTrue("Third buttons must be translucent", s.primary.alpha < 1f)
        assertTrue("Third cards must be translucent", s.surface.alpha < 1f)
        assertTrue("Third nav bar must be translucent", s.surfaceContainerLowest.alpha < 1f)
        assertEquals(androidx.compose.ui.graphics.Color.White, s.onPrimary)
        assertEquals(androidx.compose.ui.graphics.Color.White, s.onSurface)
        assertEquals(androidx.compose.ui.graphics.Color.White, s.onSurfaceVariant)
        assertEquals(androidx.compose.ui.graphics.Color.White, s.onBackground)
        assertTrue(
            "Third mode spider must be solid bold black",
            NO_WAY_HOME_THIRD_SPIDER_FILL_ALPHA >= 0.90f && NO_WAY_HOME_THIRD_SPIDER_OUTLINE_ALPHA == 1.0f,
        )
        assertTrue(
            "Third mode webs must be bold black",
            NO_WAY_HOME_THIRD_WEB_BACKDROP_ALPHA >= 0.80f,
        )
        val thirdSurfaceOnRed = compositeColor(s.surface, s.background)
        val thirdSpiderOnRed = compositeColor(
            androidx.compose.ui.graphics.Color.Black.copy(alpha = NO_WAY_HOME_THIRD_SPIDER_FILL_ALPHA),
            s.background,
        )
        val thirdSurfaceOnSpider = compositeColor(s.surface, thirdSpiderOnRed)
        assertTrue(
            "White text on No Way Home Third red background",
            com.lokeachess.core.designsystem.theme.wcagContrastRatio(
                androidx.compose.ui.graphics.Color.White,
                s.background,
            ) >= 4.5f,
        )
        assertTrue(
            "White text on No Way Home Third navy card over red",
            com.lokeachess.core.designsystem.theme.wcagContrastRatio(
                androidx.compose.ui.graphics.Color.White,
                thirdSurfaceOnRed,
            ) >= 4.5f,
        )
        assertTrue(
            "White text on No Way Home Third navy card over black spider",
            com.lokeachess.core.designsystem.theme.wcagContrastRatio(
                androidx.compose.ui.graphics.Color.White,
                thirdSurfaceOnSpider,
            ) >= 4.5f,
        )
        assertTrue(
            "Solid black spider visible over #E72020",
            com.lokeachess.core.designsystem.theme.wcagContrastRatio(
                thirdSpiderOnRed,
                s.background,
            ) >= 4.5f,
        )
    }

    private fun compositeColor(
        overlay: androidx.compose.ui.graphics.Color,
        background: androidx.compose.ui.graphics.Color,
    ): androidx.compose.ui.graphics.Color {
        val a = overlay.alpha
        val r = overlay.red * a + background.red * (1f - a)
        val g = overlay.green * a + background.green * (1f - a)
        val b = overlay.blue * a + background.blue * (1f - a)
        return androidx.compose.ui.graphics.Color(r, g, b, 1f)
    }
}
~~~~~~

## app/src/test/kotlin/com/lokeachess/app/data/BoardPalettesTest.kt

~~~~~~kt
package com.lokeachess.app.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class BoardPalettesTest {

    @Test
    fun parsesSixAndEightDigitHex() {
        assertNotNull(BoardPalettes.parseHexColor("#00523E"))
        assertNotNull(BoardPalettes.parseHexColor("00523E"))
        assertNotNull(BoardPalettes.parseHexColor("#8000523E"))
        assertNull(BoardPalettes.parseHexColor("nope"))
        assertNull(BoardPalettes.parseHexColor("#12345"))
    }

    @Test
    fun luminanceOrdersWhiteAboveBlack() {
        val white = BoardPalettes.parseHexColor("#FFFFFF")!!
        val black = BoardPalettes.parseHexColor("#000000")!!
        assertTrue(BoardPalettes.relativeLuminance(white) > BoardPalettes.relativeLuminance(black))
        assertEquals(1f, BoardPalettes.relativeLuminance(white), 0.001f)
        assertEquals(0f, BoardPalettes.relativeLuminance(black), 0.001f)
    }

    @Test
    fun derivedPalettesAlwaysSeparateLightAndDarkSquares() {
        val palettes = listOf(
            ThemePalette(
                name = "Wabi-Sabi",
                primary = "#6750A4",
                accent = "#7D5260",
                background = "#F5F0E8",
                surface = "#F5F0E8",
                text = "#1D1B20",
            ),
            ThemePalette(
                name = "Neon Dusk",
                primary = "#00E5FF",
                accent = "#FF4081",
                background = "#101014",
                surface = "#1A1A20",
                text = "#F5F5F5",
            ),
        )
        val boardPalettes = BoardPalettes.fromThemePalettes(palettes)
        assertEquals(2, boardPalettes.size)
        boardPalettes.forEach { palette ->
            val light = BoardPalettes.relativeLuminance(palette.lightSquare)
            val dark = BoardPalettes.relativeLuminance(palette.darkSquare)
            assertTrue("light square must be lighter than dark", light > dark)
            assertTrue("palette id must be stable", palette.id.startsWith("palette_"))
        }
    }

    @Test
    fun boardColorsKeepPieceOutlinesContrasting() {
        val palettes = BoardPalettes.fromThemePalettes(
            listOf(
                ThemePalette(
                    name = "Neon Dusk",
                    primary = "#00E5FF",
                    accent = "#FF4081",
                    background = "#101014",
                    surface = "#1A1A20",
                    text = "#F5F5F5",
                ),
            ),
        )
        val colors = AppPreferences().toBoardColors(palettes.single())
        assertTrue(
            "white piece outline should be darker than the fill",
            BoardPalettes.relativeLuminance(colors.pieceOutline) <
                BoardPalettes.relativeLuminance(colors.whitePieceFill),
        )
        assertTrue(
            "black piece outline should be lighter than the fill",
            BoardPalettes.relativeLuminance(colors.blackPieceOutline) >
                BoardPalettes.relativeLuminance(colors.blackPieceFill),
        )
    }

    @Test
    fun resolveFallsBackToFirstBuiltIn() {
        assertEquals("mint_club", BoardPalettes.resolve("unknown", BoardPalettes.builtIn).id)
        assertEquals("sky_mist", BoardPalettes.resolve("sky_mist", BoardPalettes.builtIn).id)
    }
}
~~~~~~

## app/src/test/kotlin/com/lokeachess/app/data/PaletteMigrationTest.kt

~~~~~~kt
package com.lokeachess.app.data

import org.junit.Assert.assertEquals
import org.junit.Test

class PaletteMigrationTest {

    @Test
    fun removedPaletteMovesToItsKeptReplacement() {
        val migrations = mapOf(
            "palette_baby_lilac" to "palette_lilac_dream",
            "palette_charcoal_noir" to "palette_iron_rail_black",
        )
        assertEquals("palette_lilac_dream", migratePaletteId("palette_baby_lilac", migrations))
        assertEquals("palette_iron_rail_black", migratePaletteId("palette_charcoal_noir", migrations))
    }

    @Test
    fun keptPaletteIsUnchanged() {
        assertEquals("mint_club", migratePaletteId("mint_club", mapOf("old" to "new")))
    }

    @Test
    fun migrationChainsAreResolvedWithoutLooping() {
        val migrations = mapOf("a" to "b", "b" to "c")
        assertEquals("c", migratePaletteId("a", migrations))
        assertEquals("b", migratePaletteId("b", mapOf("b" to "a", "a" to "b")))
    }
}
~~~~~~

## app/src/test/kotlin/com/lokeachess/app/data/PremoveContrastTest.kt

~~~~~~kt
package com.lokeachess.app.data

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import com.lokeachess.core.designsystem.theme.PremoveColors
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The premove highlight must stay visible on both squares of every shipped palette, including the
 * ones whose board is already red (Sangria uses #C0392B for its light squares).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class PremoveContrastTest {

    @Test
    fun everyPaletteKeepsThePremoveRedVisibleOnBothSquares() = runBlocking {
        val context = ApplicationProvider.getApplicationContext<Context>()
        val palettes = PaletteAssetLoader(context).load()
        assertTrue("palette asset should not be empty", palettes.isNotEmpty())

        val boardPalettes = BoardPalettes.fromThemePalettes(palettes)
        boardPalettes.forEach { palette ->
            val colors = AppPreferences().toBoardColors(palette)
            val red = PremoveColors.forBoard(colors.lightSquare, colors.darkSquare)
            val onLight = PremoveColors.distance(red, colors.lightSquare)
            val onDark = PremoveColors.distance(red, colors.darkSquare)
            assertTrue(
                "${palette.name}: premove red too close to the light square ($onLight)",
                onLight >= MIN_DISTANCE,
            )
            assertTrue(
                "${palette.name}: premove red too close to the dark square ($onDark)",
                onDark >= MIN_DISTANCE,
            )
            assertTrue(
                "${palette.name}: destination tone must keep the chosen red",
                colors.premoveBadge == red,
            )
        }
    }

    @Test
    fun theChosenToneIsTheOneThatStaysFurthestFromBothSquares() {
        val boards = listOf(
            "#F5F0E8" to "#B8A88A",
            "#4A4A52" to "#1A1A20",
            "#0B0B0F" to "#16161C",
        )
        boards.forEach { (lightHex, darkHex) ->
            val light = BoardPalettes.parseHexColor(lightHex)!!
            val dark = BoardPalettes.parseHexColor(darkHex)!!
            val chosen = PremoveColors.forBoard(light, dark)
            val deep = minOf(
                PremoveColors.distance(PremoveColors.Deep, light),
                PremoveColors.distance(PremoveColors.Deep, dark),
            )
            val bright = minOf(
                PremoveColors.distance(PremoveColors.Bright, light),
                PremoveColors.distance(PremoveColors.Bright, dark),
            )
            val expected = if (bright > deep) PremoveColors.Bright else PremoveColors.Deep
            assertTrue("$lightHex/$darkHex picked $chosen instead of $expected", chosen == expected)
        }
    }

    @Test
    fun nearBlackBoardsTakeTheBrightRed() {
        val chosen = PremoveColors.forBoard(
            lightSquare = BoardPalettes.parseHexColor("#0B0B0F")!!,
            darkSquare = BoardPalettes.parseHexColor("#16161C")!!,
        )

        assertTrue("near black boards need the bright red", chosen == PremoveColors.Bright)
    }

    private companion object {
        /** A CIE76 difference of 20 is a clearly visible change of colour. */
        const val MIN_DISTANCE = 20f
    }
}
~~~~~~

## app/src/test/kotlin/com/lokeachess/app/data/ThemeDeduplicationAndMigrationTest.kt

~~~~~~kt
package com.lokeachess.app.data

import androidx.compose.ui.graphics.Color
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ThemeDeduplicationAndMigrationTest {

    @Test
    fun ciede2000MatchesSharmaReferencePair() {
        // Sharma, Wu, Dalal (2005) Table 1, pair 1
        val deltaE = ciede2000Lab(
            l1 = 50.0000, a1 = 2.6772, b1 = -79.7751,
            l2 = 50.0000, a2 = 0.0000, b2 = -82.7485,
        )
        assertEquals(2.0425, deltaE, 0.0001)
    }

    @Test
    fun nearDuplicateRequiresBothLightAndDarkSquaresUnderTen() {
        val base = BoardPalette(
            id = "base",
            name = "Base",
            category = "Test",
            lightSquare = Color(0xFFF5F5F5),
            darkSquare = Color(0xFF4A6B5D),
            highlight = Color(0xFF00523E),
            accent = Color(0xFF00523E),
        )
        val bothClose = base.copy(
            id = "both_close",
            lightSquare = Color(0xFFF3F3F1),
            darkSquare = Color(0xFF4D6E60),
        )
        val onlyLightClose = base.copy(
            id = "light_close_only",
            lightSquare = Color(0xFFF3F3F1),
            darkSquare = Color(0xFF1F3B73),
        )
        val onlyDarkClose = base.copy(
            id = "dark_close_only",
            lightSquare = Color(0xFFB8E1CC),
            darkSquare = Color(0xFF4D6E60),
        )

        assertTrue(isNearDuplicatePalette(base, bothClose))
        assertFalse(isNearDuplicatePalette(base, onlyLightClose))
        assertFalse(isNearDuplicatePalette(base, onlyDarkClose))
    }

    @Test
    fun resolveSavedThemeIdMigratesRenamedAndFallsBackForRemoved() {
        val migrations = mapOf(
            "palette_deep_royal_purple_soft_snow_white" to "palette_royal_purple",
        )
        val validIds = setOf("mint_club", "palette_royal_purple")

        assertEquals(
            "palette_royal_purple",
            resolveSavedThemeId("palette_deep_royal_purple_soft_snow_white", migrations, validIds),
        )
        assertEquals(
            DEFAULT_THEME_ID,
            resolveSavedThemeId("palette_removed_vibrant_theme", migrations, validIds),
        )
        assertEquals(
            setOf("palette_royal_purple"),
            migrateFavouriteThemeIds(
                ids = setOf(
                    "palette_deep_royal_purple_soft_snow_white",
                    "palette_removed_jewel_theme",
                ),
                migrations = migrations,
                validIds = validIds,
            ),
        )
    }

    @Test
    fun favouriteThemesSortFirstPreservingRelativeOrder() {
        val palettes = listOf("a", "b", "c", "d")
        val favourites = setOf("b", "d")
        val sorted = palettes.sortedByDescending { it in favourites }
        assertEquals(listOf("b", "d", "a", "c"), sorted)
    }

    @Test
    fun restoredThemesAreExemptFromNearDuplicateRule() {
        val cherry = BoardPalette(
            id = CHERRY_BLOSSOM_THEME_ID,
            name = "Cherry Blossom",
            category = "Warm",
            lightSquare = Color(0xFFFCEFF2),
            darkSquare = Color(0xFFE8A3B5),
            highlight = Color(0xFF5C4A3A),
            accent = Color(0xFF5C4A3A),
        )
        val boipelo = BoardPalette(
            id = BOIPELOS_PICK_THEME_ID,
            name = "Boipelo's Pick",
            category = "Special",
            lightSquare = Color(0xFFFBFDFF),
            darkSquare = Color(0xFFE8F5FF),
            highlight = Color(0xFF0050D8),
            accent = Color(0xFF0050D8),
        )
        val identicalCherry = cherry.copy(id = "other_pink")
        val identicalBoipelo = boipelo.copy(id = "other_blue")

        assertFalse(isNearDuplicatePalette(cherry, identicalCherry))
        assertFalse(isNearDuplicatePalette(boipelo, identicalBoipelo))
    }

    @Test
    fun favouritesFilterShowsOnlyFavouritesAndEmptyWhenNoneSaved() {
        val p1 = BoardPalette(
            id = "mint_club",
            name = "Mint Club",
            category = "Active",
            lightSquare = Color(0xFFFAFBF9),
            darkSquare = Color(0xFF94C9B1),
            highlight = Color(0xFF00523E),
            accent = Color(0xFF00523E),
        )
        val p2 = BoardPalette(
            id = NO_WAY_HOME_THEME_ID,
            name = "No Way Home",
            category = "Special",
            lightSquare = Color(0xFFFCECEE),
            darkSquare = Color(0xFFF7DADF),
            highlight = Color(0xFFF77F00),
            accent = Color(0xFFF77F00),
        )
        val all = listOf(p1, p2)

        assertTrue(
            com.lokeachess.app.ui.screens.more.filterThemePalettes(
                palettes = all,
                favouriteThemeIds = emptySet(),
                selectedCategory = com.lokeachess.app.ui.screens.more.FAVOURITES_THEMES_CATEGORY,
                query = "",
            ).isEmpty(),
        )
        assertEquals(
            listOf(p2),
            com.lokeachess.app.ui.screens.more.filterThemePalettes(
                palettes = all,
                favouriteThemeIds = setOf(NO_WAY_HOME_THEME_ID),
                selectedCategory = com.lokeachess.app.ui.screens.more.FAVOURITES_THEMES_CATEGORY,
                query = "",
            ),
        )
    }

    @Test
    fun legacyBrandNewDayCrimsonWebAndScarletVigilMigrateToNoWayHomeForActiveFavouritesAndModes() {
        val migrations = mapOf(
            LEGACY_BRAND_NEW_DAY_THEME_ID to NO_WAY_HOME_THEME_ID,
            LEGACY_CRIMSON_WEB_THEME_ID to NO_WAY_HOME_THEME_ID,
            LEGACY_SCARLET_VIGIL_THEME_ID to NO_WAY_HOME_THEME_ID,
        )
        val validIds = setOf(DEFAULT_THEME_ID, NO_WAY_HOME_THEME_ID)

        assertEquals(
            NO_WAY_HOME_THEME_ID,
            resolveSavedThemeId(LEGACY_BRAND_NEW_DAY_THEME_ID, migrations, validIds),
        )
        assertEquals(
            NO_WAY_HOME_THEME_ID,
            resolveSavedThemeId(LEGACY_CRIMSON_WEB_THEME_ID, migrations, validIds),
        )
        assertEquals(
            NO_WAY_HOME_THEME_ID,
            resolveSavedThemeId(LEGACY_SCARLET_VIGIL_THEME_ID, migrations, validIds),
        )
        assertEquals(
            setOf(NO_WAY_HOME_THEME_ID),
            migrateFavouriteThemeIds(
                setOf(
                    LEGACY_BRAND_NEW_DAY_THEME_ID,
                    LEGACY_CRIMSON_WEB_THEME_ID,
                    LEGACY_SCARLET_VIGIL_THEME_ID,
                ),
                migrations,
                validIds,
            ),
        )
        assertEquals(
            mapOf(NO_WAY_HOME_THEME_ID to ThemeVariantMode.THIRD),
            migrateThemeModes(
                mapOf(LEGACY_SCARLET_VIGIL_THEME_ID to ThemeVariantMode.THIRD),
                migrations,
                validIds,
            ),
        )
    }

    @Test
    fun removedHeroesAndShowsThemesFallBackSafelyAndAreDroppedFromFavouritesAndModes() {
        val migrations = mapOf(LEGACY_SCARLET_VIGIL_THEME_ID to NO_WAY_HOME_THEME_ID)
        val validIds = setOf(DEFAULT_THEME_ID, NO_WAY_HOME_THEME_ID, "palette_dusk")
        val removed = listOf(
            "palette_starlight_bastion",
            "palette_crosshair_zero",
            "palette_twin_edge",
            "palette_solar_ascent",
            "palette_garrison_crest",
            "palette_tusk_ridge",
            "palette_creek_scout",
        )

        removed.forEach { removedId ->
            assertEquals(
                DEFAULT_THEME_ID,
                resolveSavedThemeId(removedId, migrations, validIds),
            )
        }
        assertEquals(
            setOf(NO_WAY_HOME_THEME_ID),
            migrateFavouriteThemeIds(
                ids = removed.toSet() + LEGACY_SCARLET_VIGIL_THEME_ID,
                migrations = migrations,
                validIds = validIds,
            ),
        )
        assertEquals(
            mapOf(NO_WAY_HOME_THEME_ID to ThemeVariantMode.DARK),
            migrateThemeModes(
                modes = removed.associateWith { ThemeVariantMode.THIRD } +
                    (LEGACY_SCARLET_VIGIL_THEME_ID to ThemeVariantMode.DARK),
                migrations = migrations,
                validIds = validIds,
            ),
        )
    }
}
~~~~~~

## assets/themes/palette_dedup_map.json

~~~~~~json
{
  "palette_bistre_brown_sugar": "palette_brown_sugar",
  "palette_blacklist_purple_transparent_pink": "palette_plum_dusk",
  "palette_brand_new_day": "palette_no_way_home",
  "palette_brass_ink": "palette_brass_ink",
  "palette_coffee_bean_almond": "palette_coffee_bean",
  "palette_crimson_web": "palette_no_way_home",
  "palette_dark_gray_vivid_yellow": "palette_graphite_gold",
  "palette_dark_green_neon_green": "palette_forest_glow",
  "palette_dark_rich_green_golden_yellow": "palette_deep_forest",
  "palette_dark_scarlet_antique_ruby": "palette_dark_scarlet",
  "palette_deep_dark_blue_warm_yellow_orange": "palette_midnight_blue",
  "palette_deep_navy_vibrant_cyan": "palette_deep_navy",
  "palette_deep_rich_purple_light_cream": "palette_rich_purple",
  "palette_deep_rich_red_soft_yellow": "palette_crimson_cream",
  "palette_deep_royal_purple_soft_snow_white": "palette_royal_purple",
  "palette_electric_third_line": "palette_electric_line",
  "palette_fiery_rose_black_pearl": "palette_fiery_rose",
  "palette_freight_line_orange": "palette_freight_orange",
  "palette_japanese_carmine_dark_slate_gray": "palette_carmine_slate",
  "palette_jasmine_dark_graphite": "palette_jasmine",
  "palette_late_night_platform": "palette_night_platform",
  "palette_liver_tan": "palette_chestnut_tan",
  "palette_luxury_noir_soft_oat": "palette_noir_oat",
  "palette_matcha_cream_milky_honey": "palette_matcha_honey",
  "palette_mocha_berry_soft_vanilla": "palette_mocha_berry",
  "palette_night_signal_violet": "palette_signal_violet",
  "palette_old_rose_seashell_sky_reflection": "palette_old_rose",
  "palette_onyx_olive_desert": "palette_onyx_olive",
  "palette_rail_yard_fog": "palette_yard_fog",
  "palette_rapid_transit_cyan": "palette_transit_cyan",
  "palette_sage_black_olive": "palette_sage_olive",
  "palette_scarlet_vigil": "palette_no_way_home",
  "palette_slate_blue_glacier": "palette_glacier_slate",
  "palette_stormy_teal_oxidized_iron_pale_oak": "palette_stormy_teal",
  "palette_thistle_liberty": "palette_thistle",
  "palette_track_ballast_blue": "palette_ballast_blue",
  "palette_tranquil_orange_maastricht_blue": "palette_amber_navy",
  "palette_vanilla_latte_teal_forest": "palette_teal_forest"
}
~~~~~~

## assets/themes/palettes.json

~~~~~~json
[
  {
    "name": "Electric",
    "category": "Named",
    "primary": "#1B4FE4",
    "accent": "#FF4757",
    "background": "#FFE100",
    "surface": "#00E59B",
    "text": "#0D0D0D",
    "_meta": "A1a requester-supplied five-color palette; roles mapped by relative lightness/darkness."
  },
  {
    "name": "Coastal Edit",
    "category": "Named",
    "primary": "#E8D5B7",
    "accent": "#2A7B9B",
    "background": "#F2F7F5",
    "surface": "#E8D5B7",
    "text": "#2A7B9B",
    "_meta": "A1a requester-supplied five-color palette; roles mapped by relative lightness/darkness."
  },
  {
    "name": "Citrus Grove",
    "category": "Named",
    "primary": "#FF8A1E",
    "accent": "#B6D94C",
    "background": "#FFF6E0",
    "surface": "#B6D94C",
    "text": "#262220",
    "_meta": "A1a requester-supplied five-color palette; roles mapped by relative lightness/darkness."
  },
  {
    "name": "Monsoon",
    "category": "Named",
    "primary": "#2C3E76",
    "accent": "#6E7B8B",
    "background": "#EDF1F2",
    "surface": "#6E7B8B",
    "text": "#1A1F26",
    "_meta": "A1a requester-supplied five-color palette; roles mapped by relative lightness/darkness."
  },
  {
    "name": "Harvest Table",
    "category": "Named",
    "primary": "#D9762B",
    "accent": "#E8C77E",
    "background": "#FAF3E3",
    "surface": "#E8C77E",
    "text": "#3B2A21",
    "_meta": "A1a requester-supplied five-color palette; roles mapped by relative lightness/darkness."
  },
  {
    "name": "Royal Court",
    "category": "Named",
    "primary": "#6A2C91",
    "accent": "#D7A33E",
    "background": "#F4EFE2",
    "surface": "#D7A33E",
    "text": "#1B1620",
    "_meta": "A1a requester-supplied five-color palette; roles mapped by relative lightness/darkness."
  },
  {
    "name": "Tidewater",
    "category": "Named",
    "primary": "#0E5C5C",
    "accent": "#8FD9C4",
    "background": "#E8DCC0",
    "surface": "#8FD9C4",
    "text": "#102A3B",
    "_meta": "A1a requester-supplied five-color palette; roles mapped by relative lightness/darkness."
  },
  {
    "name": "Ashfall",
    "category": "Named",
    "primary": "#8A8784",
    "accent": "#D9612B",
    "background": "#EDE6DA",
    "surface": "#8A8784",
    "text": "#211E1C",
    "_meta": "A1a requester-supplied five-color palette; roles mapped by relative lightness/darkness."
  },
  {
    "name": "Frostline",
    "category": "Named",
    "primary": "#C9E4F2",
    "accent": "#4F6B7A",
    "background": "#F7FAFB",
    "surface": "#C9E4F2",
    "text": "#2C3A42",
    "_meta": "A1a requester-supplied five-color palette; roles mapped by relative lightness/darkness."
  },
  {
    "name": "Solar Flare",
    "category": "Duo/Gradient",
    "primary": "#FFAA00",
    "accent": "#E8003A",
    "background": "#68001A",
    "surface": "#970026",
    "text": "#FFE7B8",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Neon Tide",
    "category": "Duo/Gradient",
    "primary": "#00F5AA",
    "accent": "#3B00FF",
    "background": "#1B0073",
    "surface": "#2600A6",
    "text": "#B8FCE7",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Dusk",
    "category": "Duo/Gradient",
    "primary": "#FF5CBA",
    "accent": "#2B00FF",
    "background": "#130073",
    "surface": "#1C00A6",
    "text": "#FFD1EC",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Berry Glow",
    "category": "Duo/Gradient",
    "primary": "#9333EA",
    "accent": "#FB7185",
    "background": "#421769",
    "surface": "#602198",
    "text": "#FED7DD",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Cotton Candy",
    "category": "Duo/Gradient",
    "primary": "#7AA8FF",
    "accent": "#FF9AEF",
    "background": "#374C73",
    "surface": "#4F6DA6",
    "text": "#FFE3FB",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Golden Ember",
    "category": "Duo/Gradient",
    "primary": "#FACC15",
    "accent": "#F97316",
    "background": "#70340A",
    "surface": "#A24B0E",
    "text": "#FEF1BD",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Aqua Depth",
    "category": "Duo/Gradient",
    "primary": "#0F766E",
    "accent": "#22D3EE",
    "background": "#073531",
    "surface": "#0A4D48",
    "text": "#C1F3FA",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Royal Flame",
    "category": "Duo/Gradient",
    "primary": "#DB2777",
    "accent": "#DC2626",
    "background": "#631111",
    "surface": "#8F1919",
    "text": "#F5C3D9",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Dark Scarlet",
    "category": "Duo/Gradient",
    "primary": "#4F0715",
    "accent": "#781728",
    "background": "#240309",
    "surface": "#33050E",
    "text": "#D9BEC3",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Carmine Slate",
    "category": "Duo/Gradient",
    "primary": "#982930",
    "accent": "#39544B",
    "background": "#1A2622",
    "surface": "#253731",
    "text": "#E2C3C5",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Glacier Slate",
    "category": "Duo/Gradient",
    "primary": "#619BB6",
    "accent": "#BAD7E1",
    "background": "#2C4652",
    "surface": "#3F6576",
    "text": "#ECF4F7",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Thistle",
    "category": "Duo/Gradient",
    "primary": "#DEC2DB",
    "accent": "#5B62B3",
    "background": "#292C51",
    "surface": "#3B4074",
    "text": "#F6EEF5",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Stormy Teal",
    "category": "Duo/Gradient",
    "primary": "#32707C",
    "accent": "#A8371C",
    "background": "#4C190D",
    "surface": "#6D2412",
    "text": "#F3EEEB",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Noir Oat",
    "category": "Duo/Gradient",
    "primary": "#060D0C",
    "accent": "#F0EDE5",
    "background": "#FAF9F6",
    "surface": "#FCFCFA",
    "text": "#060D0C",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Chestnut Tan",
    "category": "Duo/Gradient",
    "primary": "#6A3428",
    "accent": "#CFB882",
    "background": "#301712",
    "surface": "#45221A",
    "text": "#F2EBDC",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Brown Sugar",
    "category": "Duo/Gradient",
    "primary": "#3D2C22",
    "accent": "#BB734B",
    "background": "#1B140F",
    "surface": "#281D16",
    "text": "#ECD8CD",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Graphite Gold",
    "category": "Duo/Gradient",
    "primary": "#323232",
    "accent": "#FFDB00",
    "background": "#161616",
    "surface": "#202020",
    "text": "#FFF5B8",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Jasmine",
    "category": "Duo/Gradient",
    "primary": "#F8DE7F",
    "accent": "#3A393F",
    "background": "#1A1A1C",
    "surface": "#262529",
    "text": "#FDF6DB",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Midnight Blue",
    "category": "Duo/Gradient",
    "primary": "#001F7B",
    "accent": "#FFBA09",
    "background": "#000E37",
    "surface": "#001450",
    "text": "#FFECBA",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Forest Glow",
    "category": "Duo/Gradient",
    "primary": "#01210A",
    "accent": "#A8FF00",
    "background": "#E1FFA6",
    "surface": "#EFFFD1",
    "text": "#01210A",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Deep Forest",
    "category": "Duo/Gradient",
    "primary": "#014726",
    "accent": "#FFCF00",
    "background": "#002011",
    "surface": "#012E19",
    "text": "#FFF2B8",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Crimson Cream",
    "category": "Special",
    "primary": "#AB1509",
    "accent": "#FFF8D2",
    "background": "#FFFDEF",
    "surface": "#FFFEF7",
    "text": "#AB1509",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Matcha Honey",
    "category": "Duo/Gradient",
    "primary": "#9CA763",
    "accent": "#F1E8C7",
    "background": "#FAF7EB",
    "surface": "#FCFBF5",
    "text": "#1A1A1A",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Coffee Bean",
    "category": "Duo/Gradient",
    "primary": "#2E0D14",
    "accent": "#EFE1D5",
    "background": "#F9F4F0",
    "surface": "#FCFAF7",
    "text": "#2E0D14",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Mocha Berry",
    "category": "Duo/Gradient",
    "primary": "#784955",
    "accent": "#FAEDDB",
    "background": "#FDF9F2",
    "surface": "#FEFCF9",
    "text": "#784955",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Twilight",
    "category": "Duo/Gradient",
    "primary": "#564A96",
    "accent": "#B75F67",
    "background": "#272144",
    "surface": "#383062",
    "text": "#EBD2D4",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Plum Dusk",
    "category": "Duo/Gradient",
    "primary": "#240A30",
    "accent": "#FFDCF0",
    "background": "#FFF3FA",
    "surface": "#FFF9FC",
    "text": "#240A30",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Magenta",
    "category": "Duo/Gradient",
    "primary": "#4B0C37",
    "accent": "#C8005A",
    "background": "#220519",
    "surface": "#310824",
    "text": "#F0B8D1",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Rich Purple",
    "category": "Duo/Gradient",
    "primary": "#720065",
    "accent": "#FDF9B6",
    "background": "#FEFDE5",
    "surface": "#FFFEF2",
    "text": "#720065",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Royal Purple",
    "category": "Duo/Gradient",
    "primary": "#460B6A",
    "accent": "#FFFBFF",
    "background": "#FFFEFF",
    "surface": "#FFFEFF",
    "text": "#460B6A",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Deep Navy",
    "category": "Duo/Gradient",
    "primary": "#001935",
    "accent": "#2FE8FF",
    "background": "#000B18",
    "surface": "#001022",
    "text": "#C5F9FF",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Teal Forest",
    "category": "Duo/Gradient",
    "primary": "#184E50",
    "accent": "#184E50",
    "background": "#0B2324",
    "surface": "#103334",
    "text": "#BECDCE",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Sage Olive",
    "category": "Duo/Gradient",
    "primary": "#B2B49C",
    "accent": "#B2B49C",
    "background": "#505146",
    "surface": "#747565",
    "text": "#E9EAE3",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Old Rose",
    "category": "Duo/Gradient",
    "primary": "#E19AA6",
    "accent": "#FAF0EA",
    "background": "#FDFAF8",
    "surface": "#FEFCFB",
    "text": "#1A1A1A",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Onyx Olive",
    "category": "Duo/Gradient",
    "primary": "#13140E",
    "accent": "#838236",
    "background": "#090906",
    "surface": "#0C0D09",
    "text": "#F6F5F2",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Fiery Rose",
    "category": "Duo/Gradient",
    "primary": "#FF4D73",
    "accent": "#00181B",
    "background": "#000B0C",
    "surface": "#001012",
    "text": "#FFCDD8",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Amber Navy",
    "category": "Duo/Gradient",
    "primary": "#FFB268",
    "accent": "#001E37",
    "background": "#000D19",
    "surface": "#001424",
    "text": "#FFE9D5",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Sangria",
    "category": "Duo/Gradient",
    "primary": "#C0392B",
    "accent": "#080205",
    "background": "#040102",
    "surface": "#050103",
    "text": "#EDC8C4",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Cyan Spark",
    "category": "Duo/Gradient",
    "primary": "#00D4FF",
    "accent": "#00D4FF",
    "background": "#005F73",
    "surface": "#008AA6",
    "text": "#B8F3FF",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Near Black",
    "category": "Duo/Gradient",
    "primary": "#1A0508",
    "accent": "#1A0508",
    "background": "#0C0204",
    "surface": "#110305",
    "text": "#BFB9BA",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Copper Blaze",
    "category": "Duo/Gradient",
    "primary": "#B5651D",
    "accent": "#3A1A0A",
    "background": "#1A0C04",
    "surface": "#261106",
    "text": "#EAD4C0",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Velvet Plum",
    "category": "Duo/Gradient",
    "primary": "#5A2A5C",
    "accent": "#1A0E1C",
    "background": "#0C060D",
    "surface": "#110912",
    "text": "#D1C3D1",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Seaglass Drift",
    "category": "Duo/Gradient",
    "primary": "#6FBFA0",
    "accent": "#1C3D3A",
    "background": "#0D1B1A",
    "surface": "#122826",
    "text": "#D7EDE4",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Crimson Veil",
    "category": "Duo/Gradient",
    "primary": "#8B1E3F",
    "accent": "#2B0A12",
    "background": "#130408",
    "surface": "#1C060C",
    "text": "#DFC0C9",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Honeycomb",
    "category": "Duo/Gradient",
    "primary": "#F4B400",
    "accent": "#7A4E00",
    "background": "#372300",
    "surface": "#4F3300",
    "text": "#FCEAB8",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Inkwell",
    "category": "Duo/Gradient",
    "primary": "#2E2B5F",
    "accent": "#0B0A1A",
    "background": "#05040C",
    "surface": "#070611",
    "text": "#C4C4D2",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Rosewater Fog",
    "category": "Duo/Gradient",
    "primary": "#E8B4BC",
    "accent": "#5C3A40",
    "background": "#291A1D",
    "surface": "#3C262A",
    "text": "#F9EAEC",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Verdant Spark",
    "category": "Duo/Gradient",
    "primary": "#2E8B57",
    "accent": "#0D2914",
    "background": "#061209",
    "surface": "#081B0D",
    "text": "#C4DFD0",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Amber Trail",
    "category": "Duo/Gradient",
    "primary": "#C8851A",
    "accent": "#4A2E0A",
    "background": "#211504",
    "surface": "#301E06",
    "text": "#F0DDBF",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Glacier Pulse",
    "category": "Duo/Gradient",
    "primary": "#7FB3D5",
    "accent": "#1A3A4A",
    "background": "#0C1A21",
    "surface": "#112630",
    "text": "#DBEAF3",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Wildfire",
    "category": "Duo/Gradient",
    "primary": "#FF4E00",
    "accent": "#8E0000",
    "background": "#400000",
    "surface": "#5C0000",
    "text": "#FFCDB8",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Lagoon Drift",
    "category": "Duo/Gradient",
    "primary": "#00A8A8",
    "accent": "#003C3C",
    "background": "#001B1B",
    "surface": "#002727",
    "text": "#B8E7E7",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Stormfront",
    "category": "Duo/Gradient",
    "primary": "#4A5A6A",
    "accent": "#0E141A",
    "background": "#06090C",
    "surface": "#090D11",
    "text": "#CCD1D5",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Midnight Garnet",
    "category": "Duo/Gradient",
    "primary": "#6B0F1A",
    "accent": "#19060C",
    "background": "#0B0305",
    "surface": "#100408",
    "text": "#D6BCBF",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Frosted Lilac",
    "category": "Duo/Gradient",
    "primary": "#C9B6E4",
    "accent": "#3A2C5C",
    "background": "#1A1429",
    "surface": "#261D3C",
    "text": "#F0EBF7",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Brass Ink",
    "category": "Duo/Gradient",
    "primary": "#B08D57",
    "accent": "#1A1A2E",
    "background": "#0C0C15",
    "surface": "#11111E",
    "text": "#E9DFD0",
    "_meta": "A1b derived roles: lighter supplied anchor tends toward surface/background, darker supplied anchor toward text/primary; contrast checked against a WCAG-AA-ish minimum."
  },
  {
    "name": "Level Crossing",
    "category": "Train/Transit",
    "primary": "#D9B300",
    "accent": "#1A1A1A",
    "background": "#0D0D0D",
    "surface": "#1C1C1C",
    "text": "#F5F1DC"
  },
  {
    "name": "Ballast Blue",
    "category": "Train/Transit",
    "primary": "#3B5E8A",
    "accent": "#E8B93B",
    "background": "#0F1A26",
    "surface": "#182B3D",
    "text": "#EAF0F5"
  },
  {
    "name": "Express Emerald",
    "category": "Train/Transit",
    "primary": "#1E6B4A",
    "accent": "#E8B93B",
    "background": "#0A1A12",
    "surface": "#123322",
    "text": "#E7F5EC"
  },
  {
    "name": "Sidewinder Silver",
    "category": "Train/Transit",
    "primary": "#B8BCC0",
    "accent": "#C8481E",
    "background": "#14161A",
    "surface": "#1F2226",
    "text": "#F0F1F2"
  },
  {
    "name": "Transit Cyan",
    "category": "Train/Transit",
    "primary": "#1E8A9B",
    "accent": "#F2D93B",
    "background": "#0A1E22",
    "surface": "#123840",
    "text": "#E7F5F7"
  },
  {
    "name": "Signal Violet",
    "category": "Train/Transit",
    "primary": "#4A2B6B",
    "accent": "#E8B93B",
    "background": "#12081A",
    "surface": "#1F1230",
    "text": "#EFE7F5"
  },
  {
    "name": "Electric Line",
    "category": "Train/Transit",
    "primary": "#2C9BE8",
    "accent": "#E8B93B",
    "background": "#081826",
    "surface": "#0F2A3D",
    "text": "#E5F2FA"
  },
  {
    "name": "Night Platform",
    "category": "Train/Transit",
    "primary": "#2A3A5A",
    "accent": "#E8B93B",
    "background": "#0A1220",
    "surface": "#132038",
    "text": "#E9EEF7"
  },
  {
    "name": "Freight Orange",
    "category": "Train/Transit",
    "primary": "#D9622C",
    "accent": "#2C3E6B",
    "background": "#1A0F08",
    "surface": "#26170E",
    "text": "#F7EAE1"
  },
  {
    "name": "Yard Fog",
    "category": "Train/Transit",
    "primary": "#8A939B",
    "accent": "#D9762B",
    "background": "#14161A",
    "surface": "#1F2226",
    "text": "#EEEFF0"
  },
  {
    "name": "Depot Fluorescent",
    "category": "Train/Transit",
    "primary": "#D9E8A3",
    "accent": "#3B5E6B",
    "background": "#12140E",
    "surface": "#1E2117",
    "text": "#EEF2E4"
  },
  {
    "name": "Deep Sea",
    "category": "Cool",
    "primary": "#0A3A4A",
    "accent": "#3BC8B5",
    "background": "#050F14",
    "surface": "#0E222A",
    "text": "#E5F2F0",
    "_meta": "A3 requester gave names; prior-session hex derivation used as supplied in Appendix A."
  },
  {
    "name": "Cherry Blossom",
    "category": "Warm",
    "primary": "#E8A3B5",
    "accent": "#5C4A3A",
    "background": "#FCEFF2",
    "surface": "#FFFFFF",
    "text": "#3A262B",
    "_meta": "Restored with exact primary/accent/background/surface hexes from docs/palette-contact-before.png and docs/palette-contact-after.png; text colour chosen for >= 4.5:1 contrast (text swatch not rendered on contact sheets). Exempt from near-duplicate rule."
  },
  {
    "name": "Boipelo's Pick",
    "category": "Special",
    "primary": "#E8F5FF",
    "accent": "#0050D8",
    "background": "#F7FCFF",
    "surface": "#FBFDFF",
    "text": "#0F1F3A",
    "_meta": "Restored with exact primary/accent/background/surface hexes from docs/palette-contact-before.png and docs/palette-contact-after.png; text colour chosen for >= 4.5:1 contrast (text swatch not rendered on contact sheets). Exempt from near-duplicate rule."
  },
  {
    "id": "palette_no_way_home",
    "name": "No Way Home",
    "category": "Special",
    "primary": "#D62828",
    "accent": "#F9A825",
    "background": "#FFD9C9",
    "surface": "#E8A0A8",
    "text": "#2B090C",
    "_meta": "Original red, amber, and peach theme with a spider emblem and subtle procedural geometric web pattern. The stable id is retained for saved preferences. No third-party branding, names, or character art."
  }
]
~~~~~~

## core/designsystem/src/main/kotlin/com/lokeachess/core/designsystem/theme/BoardIndicators.kt

~~~~~~kt
package com.lokeachess.core.designsystem.theme

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import kotlin.math.pow

/**
 * Indicator tones for one board, expressed as solid colours taken from the palette.
 *
 * A tone is not drawn as-is: the board asks for the tone to draw on a specific square, and
 * [BoardIndicatorContrast] moves it away from that square's colour until the painted result
 * is visible. That is why a palette accent that happens to match a square can still mark a
 * legal move.
 */
data class BoardIndicators(
    /** Base tone for the legal-move dot on an empty square. */
    val legal: Color,
    /** Base tone for the ring drawn around a piece that can be captured. */
    val capture: Color,
    /** Base tone for the border of the selected square. */
    val selection: Color,
) {
    /** Colour to paint for a legal-move dot on [square], including its softness. */
    fun legalOn(square: Color): Color = painted(legal, square, DOT_ALPHA)

    /** Colour to paint for the capture ring on [square]. */
    fun captureOn(square: Color): Color = painted(capture, square, RING_ALPHA)

    /** Colour to paint for the selected-square border on [square]. */
    fun selectionOn(square: Color): Color = painted(selection, square, BORDER_ALPHA)

    private fun painted(base: Color, square: Color, alpha: Float): Color =
        BoardIndicatorContrast.on(square, base, alpha).copy(alpha = alpha)

    companion object {
        const val DOT_ALPHA = 0.70f
        const val RING_ALPHA = 0.92f
        const val BORDER_ALPHA = 1f
    }
}

/**
 * Keeps board indicators visible on any square, for any palette.
 *
 * The palette supplies the hue and saturation; this object only moves the tone's lightness
 * until the painted indicator reaches [MIN_CONTRAST] against the square it sits on (WCAG 2.1
 * non-text contrast). A green accent stays green on a dark board, it does not turn grey. No
 * theme is special-cased.
 */
object BoardIndicatorContrast {
    const val MIN_CONTRAST = 3f

    private const val SEARCH_STEPS = 16

    /** Slightly above the requirement so 8-bit colour rounding cannot drop below it. */
    private const val SEARCH_TARGET = MIN_CONTRAST + 0.05f

    /**
     * [base] painted at [alpha] over [background], lightened or darkened only as far as
     * needed to reach [minContrast]. When [base] is already visible it is returned
     * unchanged, so well-matched palettes keep their exact tint.
     */
    fun on(
        background: Color,
        base: Color,
        alpha: Float = 1f,
        minContrast: Float = MIN_CONTRAST,
    ): Color {
        val target = maxOf(minContrast, SEARCH_TARGET)
        if (renderedContrast(base, background, alpha) >= target) return base
        val lighten = renderedContrast(Color.White, background, alpha) >=
            renderedContrast(Color.Black, background, alpha)
        val hsl = base.toHsl()
        var low = if (lighten) hsl.lightness else 0f
        var high = if (lighten) 1f else hsl.lightness
        repeat(SEARCH_STEPS) {
            val mid = (low + high) / 2f
            val reached = renderedContrast(hsl.withLightness(mid), background, alpha) >= target
            if (reached == lighten) high = mid else low = mid
        }
        return hsl.withLightness(if (lighten) high else low)
    }

    /** Contrast of [color] after painting it at [alpha] over [background]. */
    fun renderedContrast(color: Color, background: Color, alpha: Float): Float =
        contrastRatio(color.copy(alpha = alpha).compositeOver(background), background)

    /** Contrast of a colour that is already painted (its own alpha included) over [background]. */
    fun visibleContrast(color: Color, background: Color): Float =
        contrastRatio(color.compositeOver(background), background)

    fun contrastRatio(foreground: Color, background: Color): Float {
        val first = relativeLuminance(foreground)
        val second = relativeLuminance(background)
        return (maxOf(first, second) + 0.05f) / (minOf(first, second) + 0.05f)
    }

    fun relativeLuminance(color: Color): Float =
        0.2126f * linearize(color.red) + 0.7152f * linearize(color.green) + 0.0722f * linearize(color.blue)

    private fun linearize(channel: Float): Float =
        if (channel <= 0.03928f) channel / 12.92f else ((channel + 0.055f) / 1.055f).pow(2.4f)

    /** Hue of [color] in 0..1, so callers can check that a tone kept the palette's colour. */
    internal fun hueOf(color: Color): Float = color.toHsl().hue

    private data class Hsl(val hue: Float, val saturation: Float, val lightness: Float) {
        fun withLightness(value: Float): Color =
            Color.hsl(hue = hue * 360f, saturation = saturation, lightness = value)
    }

    private fun Color.toHsl(): Hsl {
        val highest = maxOf(red, green, blue)
        val lowest = minOf(red, green, blue)
        val lightness = (highest + lowest) / 2f
        val delta = highest - lowest
        if (delta == 0f) return Hsl(0f, 0f, lightness)
        val saturation = if (lightness > 0.5f) {
            delta / (2f - highest - lowest)
        } else {
            delta / (highest + lowest)
        }
        val hue = when (highest) {
            red -> ((green - blue) / delta + if (green < blue) 6f else 0f) / 6f
            green -> ((blue - red) / delta + 2f) / 6f
            else -> ((red - green) / delta + 4f) / 6f
        }
        return Hsl(hue, saturation, lightness)
    }
}
~~~~~~

## core/designsystem/src/main/kotlin/com/lokeachess/core/designsystem/theme/Color.kt

~~~~~~kt
package com.lokeachess.core.designsystem.theme

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import kotlin.math.pow
import kotlin.math.sqrt

/**
 * Lokeachess colour tokens. Values come from the Stitch reference design system
 * (`lokeachess_design_system.md`), light and dark schemes.
 */
object LokeachessColors {
    // Playful tint washes and board tokens (light).
    val WashLilacLight = Color(0xFFE6EEFF)
    val WashBlushLight = Color(0xFFFFE6E0)
    val WashMintLight = Color(0xFFDCF7EB)
    val WashButterLight = Color(0xFFFFF4C2)
    val BoardLightDefault = Color(0xFFFAFBF9)
    val BoardDarkDefault = Color(0xFF94C9B1)
    val BoardHighlightDefault = Color(0xFFF7E57C)
    val EvalAdvantageLight = Color(0xFF1A6B54)

    // Playful tint washes and board tokens (dark).
    val WashLilacDark = Color(0xFF1B2740)
    val WashBlushDark = Color(0xFF3A1A14)
    val WashMintDark = Color(0xFF102B22)
    val WashButterDark = Color(0xFF332B0F)
    val EvalAdvantageDark = Color(0xFF8AD5B9)

    val LightPrimary = Color(0xFF00523E)
    val LightOnPrimary = Color(0xFFFFFFFF)
    val LightPrimaryContainer = Color(0xFF1A6B54)
    val LightOnPrimaryContainer = Color(0xFF9DE9CC)
    val LightSecondary = Color(0xFFAC331B)
    val LightOnSecondary = Color(0xFFFFFFFF)
    val LightSecondaryContainer = Color(0xFFFFDAD3)
    val LightOnSecondaryContainer = Color(0xFF640C00)
    val LightTertiary = Color(0xFF003EA9)
    val LightOnTertiary = Color(0xFFFFFFFF)
    val LightTertiaryContainer = Color(0xFFDBE1FF)
    val LightOnTertiaryContainer = Color(0xFF00174B)
    val LightError = Color(0xFFBA1A1A)
    val LightOnError = Color(0xFFFFFFFF)
    val LightErrorContainer = Color(0xFFFFDAD6)
    val LightOnErrorContainer = Color(0xFF93000A)
    val LightBackground = Color(0xFFF8FAF7)
    val LightOnBackground = Color(0xFF191C1B)
    val LightSurface = Color(0xFFF8FAF7)
    val LightSurfaceDim = Color(0xFFD8DBD8)
    val LightSurfaceBright = Color(0xFFF8FAF7)
    val LightSurfaceContainerLowest = Color(0xFFF2F5F1)
    val LightSurfaceContainerLow = Color(0xFFF2F4F1)
    val LightSurfaceContainer = Color(0xFFECEEEC)
    val LightSurfaceContainerHigh = Color(0xFFE7E9E6)
    val LightSurfaceContainerHighest = Color(0xFFE1E3E0)
    val LightOnSurface = Color(0xFF191C1B)
    val LightSurfaceVariant = Color(0xFFDAE5DE)
    val LightOnSurfaceVariant = Color(0xFF3F4944)
    val LightOutline = Color(0xFF6F7974)
    val LightOutlineVariant = Color(0xFFBEC9C3)
    val LightInverseSurface = Color(0xFF2E3130)
    val LightInverseOnSurface = Color(0xFFEFF1EF)
    val LightInversePrimary = Color(0xFF8AD5B9)

    val DarkPrimary = Color(0xFF8AD5B9)
    val DarkOnPrimary = Color(0xFF00382A)
    val DarkPrimaryContainer = Color(0xFF1A6B54)
    val DarkOnPrimaryContainer = Color(0xFF9DE9CC)
    val DarkSecondary = Color(0xFFFFB4A4)
    val DarkOnSecondary = Color(0xFF640C00)
    val DarkSecondaryContainer = Color(0xFF8B1B05)
    val DarkOnSecondaryContainer = Color(0xFFFF9A85)
    val DarkTertiary = Color(0xFFB4C5FF)
    val DarkOnTertiary = Color(0xFF002A78)
    val DarkTertiaryContainer = Color(0xFF0053DC)
    val DarkOnTertiaryContainer = Color(0xFFCED8FF)
    val DarkError = Color(0xFFFFB4AB)
    val DarkOnError = Color(0xFF690005)
    val DarkErrorContainer = Color(0xFF93000A)
    val DarkOnErrorContainer = Color(0xFFFFDAD6)
    val DarkBackground = Color(0xFF111413)
    val DarkOnBackground = Color(0xFFE1E3E0)
    val DarkSurface = Color(0xFF111413)
    val DarkSurfaceDim = Color(0xFF111413)
    val DarkSurfaceBright = Color(0xFF373A38)
    val DarkSurfaceContainerLowest = Color(0xFF0C0F0E)
    val DarkSurfaceContainerLow = Color(0xFF191C1B)
    val DarkSurfaceContainer = Color(0xFF1D201F)
    val DarkSurfaceContainerHigh = Color(0xFF272B29)
    val DarkSurfaceContainerHighest = Color(0xFF323534)
    val DarkOnSurface = Color(0xFFE1E3E0)
    val DarkSurfaceVariant = Color(0xFF3F4944)
    val DarkOnSurfaceVariant = Color(0xFFBEC9C3)
    val DarkOutline = Color(0xFF89938D)
    val DarkOutlineVariant = Color(0xFF3F4944)
    val DarkInverseSurface = Color(0xFFE1E3E0)
    val DarkInverseOnSurface = Color(0xFF2E3130)
    val DarkInversePrimary = Color(0xFF196A54)
}

/**
 * Extra tint tokens that Material 3's scheme does not model.
 */
data class LokeTints(
    val washLilac: Color,
    val washBlush: Color,
    val washMint: Color,
    val washButter: Color,
    val evalAdvantage: Color,
)

/**
 * The premove red.
 *
 * A board can be red itself (the Sangria palette uses #C0392B for its light squares), so a
 * single fixed red would disappear on some palettes. The design system keeps two tones of the
 * same red and [forBoard] picks the one that stays furthest from both squares of the board it
 * is drawn on, which keeps every palette readable. [PremoveContrastTest] checks the distance.
 */
object PremoveColors {
    /** Deeper tone for light boards. */
    val Deep = Color(0xFFB3261E)

    /** Lighter tone for dark boards. */
    val Bright = Color(0xFFFF7A70)

    fun forBoard(lightSquare: Color, darkSquare: Color): Color {
        val deep = minOf(distance(Deep, lightSquare), distance(Deep, darkSquare))
        val bright = minOf(distance(Bright, lightSquare), distance(Bright, darkSquare))
        return if (bright > deep) Bright else Deep
    }

    /** CIE76 colour difference, so the choice follows perception rather than luminance alone. */
    fun distance(left: Color, right: Color): Float {
        val a = lab(left)
        val b = lab(right)
        val dl = a[0] - b[0]
        val da = a[1] - b[1]
        val db = a[2] - b[2]
        return sqrt(dl * dl + da * da + db * db)
    }

    private fun lab(color: Color): FloatArray {
        val r = linearize(color.red)
        val g = linearize(color.green)
        val b = linearize(color.blue)
        val x = 0.4124f * r + 0.3576f * g + 0.1805f * b
        val y = 0.2126f * r + 0.7152f * g + 0.0722f * b
        val z = 0.0193f * r + 0.1192f * g + 0.9505f * b
        val fx = pivot(x / 0.95047f)
        val fy = pivot(y)
        val fz = pivot(z / 1.08883f)
        return floatArrayOf(116f * fy - 16f, 500f * (fx - fy), 200f * (fy - fz))
    }

    private fun pivot(value: Float): Float =
        if (value > 0.008856f) value.pow(1f / 3f) else 7.787f * value + 16f / 116f

    private fun linearize(channel: Float): Float =
        if (channel <= 0.03928f) channel / 12.92f else ((channel + 0.055f) / 1.055f).pow(2.4f)
}

/**
 * Resolved colours for a rendered chessboard, including interaction overlays.
 */
data class BoardColors(
    val lightSquare: Color,
    val darkSquare: Color,
    val highlight: Color,
    val selection: Color,
    val lastMove: Color,
    val legalDestination: Color,
    val coordinateOnLight: Color,
    val coordinateOnDark: Color,
    val checkGlow: Color,
    val premoveOrigin: Color = PremoveColors.Deep.copy(alpha = 0.30f),
    val premoveDestination: Color = PremoveColors.Deep.copy(alpha = 0.62f),
    val premoveBadge: Color = PremoveColors.Deep,
    val whitePieceFill: Color,
    val blackPieceFill: Color,
    val pieceOutline: Color,
    val blackPieceOutline: Color = Color(0xFFF8FAF7),
    val whitePieceShade: Color = lerp(whitePieceFill, blackPieceFill, 0.22f),
    val whitePieceHighlight: Color = lerp(whitePieceFill, Color.White, 0.65f),
    val blackPieceShade: Color = lerp(blackPieceFill, Color.Black, 0.40f),
    val blackPieceHighlight: Color = lerp(blackPieceFill, whitePieceFill, 0.38f),
) {
    /**
     * Solid tones the board adapts per square, derived from [legalDestination] and
     * [selection] so a `copy()` that restyles the board keeps them in step.
     */
    val indicators: BoardIndicators
        get() = BoardIndicators(
            legal = legalDestination.copy(alpha = 1f),
            capture = legalDestination.copy(alpha = 1f),
            selection = selection.copy(alpha = 1f),
        )
}

/**
 * Theme-derived Staunty piece colours. White pieces use a pale tint of the
 * palette primary; black pieces use a deep tint, with matching shade and
 * highlight tones for the vector gradients.
 */
data class ThemedPieceColors(
    val whiteFill: Color,
    val blackFill: Color,
    val outline: Color,
    val blackOutline: Color,
    val whiteShade: Color,
    val whiteHighlight: Color,
    val blackShade: Color,
    val blackHighlight: Color,
)

fun themedPieceColors(primary: Color): ThemedPieceColors {
    val whiteFill = lerp(primary, Color.White, 0.88f)
    val blackFill = lerp(primary, Color.Black, 0.82f)
    return ThemedPieceColors(
        whiteFill = whiteFill,
        blackFill = blackFill,
        outline = lerp(blackFill, Color.Black, 0.45f),
        blackOutline = lerp(whiteFill, Color.White, 0.45f),
        whiteShade = lerp(whiteFill, blackFill, 0.24f),
        whiteHighlight = lerp(whiteFill, Color.White, 0.70f),
        blackShade = lerp(blackFill, Color.Black, 0.42f),
        blackHighlight = lerp(blackFill, primary, 0.45f),
    )
}

/**
 * Picks the premove red that reads on this board and derives the origin, destination and badge
 * tones from it, so every palette gets exactly one premove colour.
 */
fun BoardColors.withPremoveColors(): BoardColors {
    val base = PremoveColors.forBoard(lightSquare, darkSquare)
    return copy(
        premoveOrigin = base.copy(alpha = 0.30f),
        premoveDestination = base.copy(alpha = 0.62f),
        premoveBadge = base,
    )
}

fun BoardColors.withThemedPieces(primary: Color): BoardColors {
    val pieces = themedPieceColors(primary)
    return copy(
        whitePieceFill = pieces.whiteFill,
        blackPieceFill = pieces.blackFill,
        pieceOutline = pieces.outline,
        blackPieceOutline = pieces.blackOutline,
        whitePieceShade = pieces.whiteShade,
        whitePieceHighlight = pieces.whiteHighlight,
        blackPieceShade = pieces.blackShade,
        blackPieceHighlight = pieces.blackHighlight,
    )
}
~~~~~~

## core/designsystem/src/main/kotlin/com/lokeachess/core/designsystem/theme/Dimens.kt

~~~~~~kt
package com.lokeachess.core.designsystem.theme

import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/**
 * Spacing scale from the reference design system.
 */
object LokeSpacing {
    val Xs: Dp = 4.dp
    val Sm: Dp = 8.dp
    val Md: Dp = 12.dp
    val Lg: Dp = 16.dp
    val Xl: Dp = 24.dp
    val Section: Dp = 32.dp
    val PageMargin: Dp = 16.dp

    /** Height reserved under scrolling content for the floating navigation pill. */
    val BottomBarClearance: Dp = 104.dp
}
~~~~~~

## core/designsystem/src/main/kotlin/com/lokeachess/core/designsystem/theme/LokeTheme.kt

~~~~~~kt
package com.lokeachess.core.designsystem.theme

import androidx.compose.material3.ColorScheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance

/**
 * A complete, serializable-by-id visual theme. Screens consume only MaterialTheme
 * roles plus [tints] and [boardColors], so changing the theme never requires
 * screen-specific colour branches.
 */
data class LokeTheme(
    val id: String,
    val name: String,
    val category: String,
    val isDark: Boolean,
    val colorScheme: ColorScheme,
    val tints: LokeTints,
    val boardColors: BoardColors,
)

fun lokeThemeFromTokens(
    id: String,
    name: String,
    category: String,
    isDark: Boolean,
    primary: Color,
    accent: Color,
    background: Color,
    surface: Color,
    text: Color,
    boardLight: Color,
    boardDark: Color,
    preservePureBlackBackground: Boolean = false,
): LokeTheme {
    val effectiveDark = isDark || wcagLuminance(background) < 0.22f
    val tintSeed = selectThemeTintSeed(primary, accent)
    val themedBackground = if (effectiveDark) {
        if (!preservePureBlackBackground && wcagLuminance(background) < 0.04f) {
            mix(background, tintSeed, 0.12f)
        } else {
            background
        }
    } else {
        when {
            wcagLuminance(background) > 0.88f -> mix(background, tintSeed, 0.09f)
            wcagLuminance(background) > 0.80f -> mix(background, tintSeed, 0.05f)
            else -> background
        }
    }
    val onPrimary = ensureContrast(contrastOn(primary), primary, 4.5f)
    val onAccent = ensureContrast(contrastOn(accent), accent, 4.5f)
    val inkPole = if (effectiveDark) Color.White else Color.Black
    val tintedSurfaceInput = if (effectiveDark) {
        mix(surface, tintSeed, 0.08f)
    } else {
        when {
            wcagLuminance(surface) > 0.86f -> mix(surface, tintSeed, 0.13f)
            wcagLuminance(surface) > 0.78f -> mix(surface, tintSeed, 0.07f)
            else -> mix(surface, tintSeed, 0.04f)
        }
    }
    val effectiveSurface = if (wcagContrastRatio(inkPole, tintedSurfaceInput) >= 4.8f) {
        tintedSurfaceInput
    } else {
        var adjusted = tintedSurfaceInput
        var t = 0.08f
        while (t <= 1.0f && wcagContrastRatio(inkPole, adjusted) < 4.8f) {
            adjusted = mix(tintedSurfaceInput, themedBackground, t)
            t += 0.04f
        }
        adjusted
    }
    val rawLowest = if (effectiveDark) {
        val candidate = mix(effectiveSurface, Color.Black, 0.22f)
        if (candidate != themedBackground) candidate else mix(effectiveSurface, tintSeed, 0.08f)
    } else {
        val candidate = mix(effectiveSurface, tintSeed, 0.06f)
        if (candidate != themedBackground) candidate else mix(effectiveSurface, tintSeed, 0.10f)
    }
    val surfaceContainerLowest = if (wcagContrastRatio(inkPole, rawLowest) >= 4.6f) {
        rawLowest
    } else {
        mix(rawLowest, themedBackground, 0.5f)
    }
    val rawLow = if (effectiveDark) mix(effectiveSurface, tintSeed, 0.09f) else mix(effectiveSurface, tintSeed, 0.10f)
    val surfaceContainerLow = if (wcagContrastRatio(inkPole, rawLow) >= 4.6f) {
        rawLow
    } else {
        mix(rawLow, themedBackground, 0.5f)
    }
    val rawContainer = if (effectiveDark) mix(effectiveSurface, tintSeed, 0.14f) else mix(effectiveSurface, tintSeed, 0.14f)
    val surfaceContainer = if (wcagContrastRatio(inkPole, rawContainer) >= 4.6f) {
        rawContainer
    } else {
        mix(rawContainer, themedBackground, 0.45f)
    }
    val rawHigh = if (effectiveDark) mix(effectiveSurface, tintSeed, 0.18f) else mix(effectiveSurface, tintSeed, 0.18f)
    val surfaceContainerHigh = if (wcagContrastRatio(inkPole, rawHigh) >= 4.5f) {
        rawHigh
    } else {
        mix(rawHigh, themedBackground, 0.45f)
    }
    val rawHighest = if (effectiveDark) mix(effectiveSurface, tintSeed, 0.23f) else mix(effectiveSurface, tintSeed, 0.22f)
    val surfaceContainerHighest = if (wcagContrastRatio(inkPole, rawHighest) >= 4.5f) {
        rawHighest
    } else {
        mix(rawHighest, themedBackground, 0.45f)
    }
    val contrastSurfaces = listOf(themedBackground, effectiveSurface, surfaceContainerLowest, surfaceContainerLow, surfaceContainer)
    val onBackground = ensureContrast(text, themedBackground, 4.5f)
    val onSurface = ensureContrastOnAll(text, listOf(effectiveSurface, surfaceContainerLowest, surfaceContainerLow, surfaceContainer), 4.5f)
    val onSurfaceVariant = ensureContrastOnAll(
        mix(text, themedBackground, if (effectiveDark) 0.20f else 0.22f),
        contrastSurfaces,
        4.5f,
    )
    val outline = ensureContrastOnAll(
        mix(text, themedBackground, if (effectiveDark) 0.44f else 0.48f),
        contrastSurfaces,
        3.0f,
    )
    val outlineVariant = ensureContrastOnAll(
        mix(text, themedBackground, if (effectiveDark) 0.56f else 0.60f),
        contrastSurfaces,
        3.0f,
    )
    val primaryContainer = mix(primary, themedBackground, if (effectiveDark) 0.72f else 0.78f)
    val secondaryContainer = mix(accent, themedBackground, if (effectiveDark) 0.72f else 0.78f)
    val tertiaryContainer = mix(accent, themedBackground, if (effectiveDark) 0.60f else 0.70f)
    val onPrimaryContainer = ensureContrast(
        if (effectiveDark) mix(primary, text, 0.12f) else mix(primary, Color.Black, 0.18f),
        primaryContainer,
        4.5f,
    )
    val onSecondaryContainer = ensureContrast(
        if (effectiveDark) mix(accent, text, 0.12f) else mix(accent, Color.Black, 0.18f),
        secondaryContainer,
        4.5f,
    )
    val onTertiaryContainer = ensureContrast(onBackground, tertiaryContainer, 4.5f)
    val scheme = if (effectiveDark) {
        darkColorScheme(
            primary = primary,
            onPrimary = onPrimary,
            primaryContainer = primaryContainer,
            onPrimaryContainer = onPrimaryContainer,
            secondary = accent,
            onSecondary = onAccent,
            secondaryContainer = secondaryContainer,
            onSecondaryContainer = onSecondaryContainer,
            tertiary = accent,
            onTertiary = onAccent,
            tertiaryContainer = tertiaryContainer,
            onTertiaryContainer = onTertiaryContainer,
            error = LokeachessColors.DarkError,
            onError = LokeachessColors.DarkOnError,
            errorContainer = LokeachessColors.DarkErrorContainer,
            onErrorContainer = LokeachessColors.DarkOnErrorContainer,
            background = themedBackground,
            onBackground = onBackground,
            surface = effectiveSurface,
            onSurface = onSurface,
            surfaceVariant = mix(effectiveSurface, text, 0.12f),
            onSurfaceVariant = onSurfaceVariant,
            surfaceDim = mix(effectiveSurface, Color.Black, 0.18f),
            surfaceBright = mix(effectiveSurface, Color.White, 0.14f),
            surfaceContainerLowest = surfaceContainerLowest,
            surfaceContainerLow = surfaceContainerLow,
            surfaceContainer = surfaceContainer,
            surfaceContainerHigh = surfaceContainerHigh,
            surfaceContainerHighest = surfaceContainerHighest,
            outline = outline,
            outlineVariant = outlineVariant,
            inverseSurface = onBackground,
            inverseOnSurface = themedBackground,
            inversePrimary = mix(primary, Color.White, 0.25f),
        )
    } else {
        lightColorScheme(
            primary = primary,
            onPrimary = onPrimary,
            primaryContainer = primaryContainer,
            onPrimaryContainer = onPrimaryContainer,
            secondary = accent,
            onSecondary = onAccent,
            secondaryContainer = secondaryContainer,
            onSecondaryContainer = onSecondaryContainer,
            tertiary = accent,
            onTertiary = onAccent,
            tertiaryContainer = tertiaryContainer,
            onTertiaryContainer = onTertiaryContainer,
            error = LokeachessColors.LightError,
            onError = LokeachessColors.LightOnError,
            errorContainer = LokeachessColors.LightErrorContainer,
            onErrorContainer = LokeachessColors.LightOnErrorContainer,
            background = themedBackground,
            onBackground = onBackground,
            surface = effectiveSurface,
            onSurface = onSurface,
            surfaceVariant = mix(effectiveSurface, text, 0.1f),
            onSurfaceVariant = onSurfaceVariant,
            surfaceDim = mix(effectiveSurface, Color.Black, 0.08f),
            surfaceBright = mix(effectiveSurface, tintSeed, 0.08f),
            surfaceContainerLowest = surfaceContainerLowest,
            surfaceContainerLow = surfaceContainerLow,
            surfaceContainer = surfaceContainer,
            surfaceContainerHigh = surfaceContainerHigh,
            surfaceContainerHighest = surfaceContainerHighest,
            outline = outline,
            outlineVariant = outlineVariant,
            inverseSurface = onBackground,
            inverseOnSurface = themedBackground,
            inversePrimary = mix(primary, Color.White, 0.25f),
        )
    }

    val tints = LokeTints(
        washLilac = mix(tintSeed, themedBackground, 0.84f),
        washBlush = mix(accent, themedBackground, 0.84f),
        washMint = mix(tintSeed, themedBackground, 0.90f),
        washButter = mix(accent, themedBackground, 0.90f),
        evalAdvantage = if (effectiveDark) LokeachessColors.EvalAdvantageDark else LokeachessColors.EvalAdvantageLight,
    )
    val boardColors = BoardColors(
        lightSquare = boardLight,
        darkSquare = boardDark,
        highlight = accent,
        selection = primary.copy(alpha = 0.34f),
        lastMove = accent.copy(alpha = 0.5f),
        legalDestination = accent.copy(alpha = 0.5f),
        coordinateOnLight = ensureContrast(contrastOn(boardLight), boardLight, 4.5f),
        coordinateOnDark = ensureContrast(contrastOn(boardDark), boardDark, 4.5f),
        checkGlow = LokeachessColors.LightError.copy(alpha = 0.55f),
        whitePieceFill = Color(0xFFFFFFFF),
        blackPieceFill = Color(0xFF1E2024),
        pieceOutline = Color(0xFF1E2024),
        blackPieceOutline = Color(0xFFF8FAF7),
    ).withThemedPieces(primary).withPremoveColors()
    return LokeTheme(
        id = id,
        name = name,
        category = category,
        isDark = isDark,
        colorScheme = scheme,
        tints = tints,
        boardColors = boardColors,
    )
}

private fun mix(from: Color, to: Color, fraction: Float): Color = lerp(from, to, fraction.coerceIn(0f, 1f))

/**
 * Chooses the richer chromatic hue between [primary] and [accent] for tinting screen
 * backgrounds and surface containers. Pale primaries (e.g. near-white washes) fall back
 * to [accent] so themes stay visually distinct instead of rendering stark white.
 */
fun selectThemeTintSeed(primary: Color, accent: Color): Color {
    val primaryChroma = maxOf(primary.red, primary.green, primary.blue) -
        minOf(primary.red, primary.green, primary.blue)
    val accentChroma = maxOf(accent.red, accent.green, accent.blue) -
        minOf(accent.red, accent.green, accent.blue)
    val primaryLum = wcagLuminance(primary)
    return if (primaryLum > 0.65f && accentChroma > primaryChroma + 0.05f) {
        accent
    } else if (primaryChroma < 0.08f && accentChroma >= 0.12f) {
        accent
    } else {
        primary
    }
}

/** Relative luminance per WCAG 2.1 (0.0 black .. 1.0 white). */
fun wcagLuminance(color: Color): Float = color.luminance()

/** WCAG 2.1 contrast ratio (1.0 .. 21.0). */
fun wcagContrastRatio(a: Color, b: Color): Float {
    val la = wcagLuminance(a)
    val lb = wcagLuminance(b)
    val lighter = maxOf(la, lb)
    val darker = minOf(la, lb)
    return (lighter + 0.05f) / (darker + 0.05f)
}

/** Picks dark or light ink with the higher WCAG contrast ratio against [background]. */
fun contrastOn(background: Color): Color {
    val dark = Color(0xFF111413)
    val light = Color(0xFFF8FAF7)
    val bestSoft = if (wcagContrastRatio(dark, background) >= wcagContrastRatio(light, background)) dark else light
    if (wcagContrastRatio(bestSoft, background) >= 4.5f) return bestSoft
    return if (wcagContrastRatio(Color.Black, background) >= wcagContrastRatio(Color.White, background)) {
        Color.Black
    } else {
        Color.White
    }
}

/**
 * Nudges [foreground] minimally toward dark or light ink until it meets [minRatio]
 * WCAG contrast against [background], preserving the original hue whenever possible.
 */
fun ensureContrast(
    foreground: Color,
    background: Color,
    minRatio: Float = 4.5f,
): Color {
    val opaqueForeground = if (foreground.alpha < 1f) foreground.copy(alpha = 1f) else foreground
    if (wcagContrastRatio(opaqueForeground, background) >= minRatio) return opaqueForeground
    val pole = if (wcagContrastRatio(Color.Black, background) >= wcagContrastRatio(Color.White, background)) {
        Color.Black
    } else {
        Color.White
    }
    var low = 0f
    var high = 1f
    var best = pole
    repeat(16) {
        val mid = (low + high) / 2f
        val candidate = lerp(opaqueForeground, pole, mid)
        if (wcagContrastRatio(candidate, background) >= minRatio) {
            best = candidate
            high = mid
        } else {
            low = mid
        }
    }
    return best.copy(alpha = 1f)
}

private fun ensureContrastOnAll(
    foreground: Color,
    backgrounds: List<Color>,
    minRatio: Float,
): Color {
    if (backgrounds.all { wcagContrastRatio(foreground, it) >= minRatio }) return foreground
    val blackMin = backgrounds.minOf { wcagContrastRatio(Color.Black, it) }
    val whiteMin = backgrounds.minOf { wcagContrastRatio(Color.White, it) }
    val pole = if (blackMin >= whiteMin) Color.Black else Color.White
    var low = 0f
    var high = 1f
    var best = pole
    repeat(16) {
        val mid = (low + high) / 2f
        val candidate = lerp(foreground, pole, mid)
        if (backgrounds.all { wcagContrastRatio(candidate, it) >= minRatio }) {
            best = candidate
            high = mid
        } else {
            low = mid
        }
    }
    return best
}
~~~~~~

## core/designsystem/src/main/kotlin/com/lokeachess/core/designsystem/theme/Motion.kt

~~~~~~kt
package com.lokeachess.core.designsystem.theme

import android.content.Context
import android.provider.Settings
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.graphics.graphicsLayer

/**
 * Shared motion durations (100–250 ms for interactive transitions) and reduced-motion helpers.
 * Uses only Compose's built-in animation APIs with zero extra dependencies.
 */
object LokeMotion {
    const val FastMs = 100
    const val StandardMs = 180
    const val EmphasizedMs = 220
    const val ShimmerMs = 1100
    const val PressScale = 0.97f
}

/**
 * Composition local reflecting the system's reduced/disabled animation setting
 * (`Settings.Global.ANIMATOR_DURATION_SCALE == 0f`).
 */
val LocalReducedMotion = staticCompositionLocalOf { false }

/**
 * Returns true when the Android animator duration scale effectively disables animations.
 */
fun isReducedMotionScale(scale: Float): Boolean = scale <= 0f

/**
 * Returns 0 ms when reduced motion is active, otherwise [baseMs].
 */
fun lokeDurationMs(baseMs: Int, reducedMotion: Boolean): Int =
    if (reducedMotion) 0 else baseMs.coerceAtLeast(0)

/**
 * Returns a [snap] spec when reduced motion is enabled, or a smooth [tween] otherwise.
 */
fun <T> lokeTween(
    durationMs: Int = LokeMotion.StandardMs,
    reducedMotion: Boolean = false,
): FiniteAnimationSpec<T> = if (reducedMotion) {
    snap()
} else {
    tween(durationMillis = durationMs)
}

/**
 * Reads `Settings.Global.ANIMATOR_DURATION_SCALE` safely, defaulting to animations enabled.
 */
fun resolveReducedMotion(context: Context): Boolean = runCatching {
    val scale = Settings.Global.getFloat(
        context.contentResolver,
        Settings.Global.ANIMATOR_DURATION_SCALE,
        1f,
    )
    isReducedMotionScale(scale)
}.getOrDefault(false)

/**
 * Adds subtle GPU-composited press scale feedback without blocking input or triggering relayout.
 * Snaps to rest immediately when [LocalReducedMotion] is enabled.
 */
fun Modifier.lokePressFeedback(
    interactionSource: InteractionSource,
    enabled: Boolean = true,
    pressedScale: Float = LokeMotion.PressScale,
): Modifier = composed {
    val reducedMotion = LocalReducedMotion.current
    val pressed by interactionSource.collectIsPressedAsState()
    val targetScale = if (enabled && pressed && !reducedMotion) pressedScale else 1f
    val scale by animateFloatAsState(
        targetValue = targetScale,
        animationSpec = lokeTween(durationMs = LokeMotion.FastMs, reducedMotion = reducedMotion),
        label = "loke-press-scale",
    )
    this.graphicsLayer {
        scaleX = scale
        scaleY = scale
    }
}
~~~~~~

## core/designsystem/src/main/kotlin/com/lokeachess/core/designsystem/theme/Shape.kt

~~~~~~kt
package com.lokeachess.core.designsystem.theme

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Shapes
import androidx.compose.ui.unit.dp

val LokeachessShapes = Shapes(
    extraSmall = RoundedCornerShape(8.dp),
    small = RoundedCornerShape(14.dp),
    medium = RoundedCornerShape(18.dp),
    large = RoundedCornerShape(24.dp),
    extraLarge = RoundedCornerShape(32.dp),
)

/** Full pill used by primary actions, chips and segmented controls. */
val PillShape = RoundedCornerShape(percent = 50)

/** Crisp board frame radius from the reference. */
val BoardShape = RoundedCornerShape(14.dp)
~~~~~~

## core/designsystem/src/main/kotlin/com/lokeachess/core/designsystem/theme/Theme.kt

~~~~~~kt
package com.lokeachess.core.designsystem.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.LocalMinimumInteractiveComponentSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf

private val DarkColorScheme = darkColorScheme(
    primary = LokeachessColors.DarkPrimary,
    onPrimary = LokeachessColors.DarkOnPrimary,
    primaryContainer = LokeachessColors.DarkPrimaryContainer,
    onPrimaryContainer = LokeachessColors.DarkOnPrimaryContainer,
    secondary = LokeachessColors.DarkSecondary,
    onSecondary = LokeachessColors.DarkOnSecondary,
    secondaryContainer = LokeachessColors.DarkSecondaryContainer,
    onSecondaryContainer = LokeachessColors.DarkOnSecondaryContainer,
    tertiary = LokeachessColors.DarkTertiary,
    onTertiary = LokeachessColors.DarkOnTertiary,
    tertiaryContainer = LokeachessColors.DarkTertiaryContainer,
    onTertiaryContainer = LokeachessColors.DarkOnTertiaryContainer,
    error = LokeachessColors.DarkError,
    onError = LokeachessColors.DarkOnError,
    errorContainer = LokeachessColors.DarkErrorContainer,
    onErrorContainer = LokeachessColors.DarkOnErrorContainer,
    background = LokeachessColors.DarkBackground,
    onBackground = LokeachessColors.DarkOnBackground,
    surface = LokeachessColors.DarkSurface,
    onSurface = LokeachessColors.DarkOnSurface,
    surfaceVariant = LokeachessColors.DarkSurfaceVariant,
    onSurfaceVariant = LokeachessColors.DarkOnSurfaceVariant,
    surfaceDim = LokeachessColors.DarkSurfaceDim,
    surfaceBright = LokeachessColors.DarkSurfaceBright,
    surfaceContainerLowest = LokeachessColors.DarkSurfaceContainerLowest,
    surfaceContainerLow = LokeachessColors.DarkSurfaceContainerLow,
    surfaceContainer = LokeachessColors.DarkSurfaceContainer,
    surfaceContainerHigh = LokeachessColors.DarkSurfaceContainerHigh,
    surfaceContainerHighest = LokeachessColors.DarkSurfaceContainerHighest,
    outline = LokeachessColors.DarkOutline,
    outlineVariant = LokeachessColors.DarkOutlineVariant,
    inverseSurface = LokeachessColors.DarkInverseSurface,
    inverseOnSurface = LokeachessColors.DarkInverseOnSurface,
    inversePrimary = LokeachessColors.DarkInversePrimary,
)

private val LightColorScheme = lightColorScheme(
    primary = LokeachessColors.LightPrimary,
    onPrimary = LokeachessColors.LightOnPrimary,
    primaryContainer = LokeachessColors.LightPrimaryContainer,
    onPrimaryContainer = LokeachessColors.LightOnPrimaryContainer,
    secondary = LokeachessColors.LightSecondary,
    onSecondary = LokeachessColors.LightOnSecondary,
    secondaryContainer = LokeachessColors.LightSecondaryContainer,
    onSecondaryContainer = LokeachessColors.LightOnSecondaryContainer,
    tertiary = LokeachessColors.LightTertiary,
    onTertiary = LokeachessColors.LightOnTertiary,
    tertiaryContainer = LokeachessColors.LightTertiaryContainer,
    onTertiaryContainer = LokeachessColors.LightOnTertiaryContainer,
    error = LokeachessColors.LightError,
    onError = LokeachessColors.LightOnError,
    errorContainer = LokeachessColors.LightErrorContainer,
    onErrorContainer = LokeachessColors.LightOnErrorContainer,
    background = LokeachessColors.LightBackground,
    onBackground = LokeachessColors.LightOnBackground,
    surface = LokeachessColors.LightSurface,
    onSurface = LokeachessColors.LightOnSurface,
    surfaceVariant = LokeachessColors.LightSurfaceVariant,
    onSurfaceVariant = LokeachessColors.LightOnSurfaceVariant,
    surfaceDim = LokeachessColors.LightSurfaceDim,
    surfaceBright = LokeachessColors.LightSurfaceBright,
    surfaceContainerLowest = LokeachessColors.LightSurfaceContainerLowest,
    surfaceContainerLow = LokeachessColors.LightSurfaceContainerLow,
    surfaceContainer = LokeachessColors.LightSurfaceContainer,
    surfaceContainerHigh = LokeachessColors.LightSurfaceContainerHigh,
    surfaceContainerHighest = LokeachessColors.LightSurfaceContainerHighest,
    outline = LokeachessColors.LightOutline,
    outlineVariant = LokeachessColors.LightOutlineVariant,
    inverseSurface = LokeachessColors.LightInverseSurface,
    inverseOnSurface = LokeachessColors.LightInverseOnSurface,
    inversePrimary = LokeachessColors.LightInversePrimary,
)

val LocalLokeTheme = staticCompositionLocalOf<LokeTheme?> { null }

val LocalLokeTints = staticCompositionLocalOf {
    LokeTints(
        washLilac = LokeachessColors.WashLilacLight,
        washBlush = LokeachessColors.WashBlushLight,
        washMint = LokeachessColors.WashMintLight,
        washButter = LokeachessColors.WashButterLight,
        evalAdvantage = LokeachessColors.EvalAdvantageLight,
    )
}

val LocalBoardColors = staticCompositionLocalOf {
    BoardColors(
        lightSquare = LokeachessColors.BoardLightDefault,
        darkSquare = LokeachessColors.BoardDarkDefault,
        highlight = LokeachessColors.BoardHighlightDefault,
        selection = LokeachessColors.LightPrimary.copy(alpha = 0.35f),
        lastMove = LokeachessColors.BoardHighlightDefault.copy(alpha = 0.55f),
        legalDestination = LokeachessColors.LightPrimary.copy(alpha = 0.45f),
        coordinateOnLight = LokeachessColors.LightOnSurfaceVariant,
        coordinateOnDark = LokeachessColors.LightOnSurface.copy(alpha = 0.72f),
        checkGlow = LokeachessColors.LightError.copy(alpha = 0.55f),
        whitePieceFill = androidx.compose.ui.graphics.Color(0xFFFFFFFF),
        blackPieceFill = androidx.compose.ui.graphics.Color(0xFF1E2024),
        pieceOutline = androidx.compose.ui.graphics.Color(0xFF1E2024),
        blackPieceOutline = androidx.compose.ui.graphics.Color(0xFFF8FAF7),
    ).withPremoveColors()
}

/**
 * Applies the Lokeachess colour scheme, typography and shapes.
 *
 * [boardColors] lets the theme picker restyle boards without touching screen code.
 */
@Composable
fun LokeachessTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    boardColors: BoardColors? = null,
    lokeTheme: LokeTheme? = null,
    content: @Composable () -> Unit,
) {
    if (lokeTheme != null) {
        CompositionLocalProvider(
            LocalLokeTheme provides lokeTheme,
            LocalLokeTints provides lokeTheme.tints,
            LocalBoardColors provides (boardColors ?: lokeTheme.boardColors),
            LocalMinimumInteractiveComponentSize provides LokeTouchTargets.MinHeight,
        ) {
            MaterialTheme(
                colorScheme = lokeTheme.colorScheme,
                typography = LokeachessTypography,
                shapes = LokeachessShapes,
                content = content,
            )
        }
        return
    }
    val colorScheme = if (darkTheme) DarkColorScheme else LightColorScheme
    val tints = if (darkTheme) {
        LokeTints(
            washLilac = LokeachessColors.WashLilacDark,
            washBlush = LokeachessColors.WashBlushDark,
            washMint = LokeachessColors.WashMintDark,
            washButter = LokeachessColors.WashButterDark,
            evalAdvantage = LokeachessColors.EvalAdvantageDark,
        )
    } else {
        LokeTints(
            washLilac = LokeachessColors.WashLilacLight,
            washBlush = LokeachessColors.WashBlushLight,
            washMint = LokeachessColors.WashMintLight,
            washButter = LokeachessColors.WashButterLight,
            evalAdvantage = LokeachessColors.EvalAdvantageLight,
        )
    }
    val resolvedBoard = boardColors ?: defaultBoardColors(darkTheme)

    CompositionLocalProvider(
        LocalLokeTheme provides null,
        LocalLokeTints provides tints,
        LocalBoardColors provides resolvedBoard,
        LocalMinimumInteractiveComponentSize provides LokeTouchTargets.MinHeight,
    ) {
        MaterialTheme(
            colorScheme = colorScheme,
            typography = LokeachessTypography,
            shapes = LokeachessShapes,
            content = content,
        )
    }
}

fun defaultBoardColors(darkTheme: Boolean): BoardColors = BoardColors(
    lightSquare = if (darkTheme) LokeachessColors.LightSurfaceContainerLow else LokeachessColors.BoardLightDefault,
    darkSquare = LokeachessColors.BoardDarkDefault,
    highlight = LokeachessColors.BoardHighlightDefault,
    selection = LokeachessColors.LightPrimary.copy(alpha = 0.35f),
    lastMove = LokeachessColors.BoardHighlightDefault.copy(alpha = 0.55f),
    legalDestination = LokeachessColors.LightPrimary.copy(alpha = 0.45f),
    coordinateOnLight = LokeachessColors.LightOnSurfaceVariant,
    coordinateOnDark = LokeachessColors.LightOnSurface.copy(alpha = 0.72f),
    checkGlow = LokeachessColors.LightError.copy(alpha = 0.55f),
    whitePieceFill = androidx.compose.ui.graphics.Color(0xFFFFFFFF),
    blackPieceFill = androidx.compose.ui.graphics.Color(0xFF1E2024),
    pieceOutline = androidx.compose.ui.graphics.Color(0xFF1E2024),
).withThemedPieces(LokeachessColors.LightPrimary).withPremoveColors()
~~~~~~

## core/designsystem/src/main/kotlin/com/lokeachess/core/designsystem/theme/TouchTargets.kt

~~~~~~kt
package com.lokeachess.core.designsystem.theme

import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.widthIn
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

/** Minimum interactive size required by the device-test fix list. */
object LokeTouchTargets {
    val MinHeight = 56.dp
    val MinWidth = 48.dp
}

fun Modifier.lokeTouchTarget(): Modifier =
    heightIn(min = LokeTouchTargets.MinHeight).widthIn(min = LokeTouchTargets.MinWidth)
~~~~~~

## core/designsystem/src/main/kotlin/com/lokeachess/core/designsystem/theme/Type.kt

~~~~~~kt
package com.lokeachess.core.designsystem.theme

import androidx.compose.material3.Typography
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import com.lokeachess.core.designsystem.R

val RedHatDisplay = FontFamily(
    Font(R.font.red_hat_display_regular, FontWeight.Normal),
    Font(R.font.red_hat_display_semibold, FontWeight.SemiBold),
    Font(R.font.red_hat_display_bold, FontWeight.Bold),
)

val Commissioner = FontFamily(
    Font(R.font.commissioner_regular, FontWeight.Normal),
    Font(R.font.commissioner_medium, FontWeight.Medium),
    Font(R.font.commissioner_semibold, FontWeight.SemiBold),
)

val RedHatMono = FontFamily(
    Font(R.font.red_hat_mono_regular, FontWeight.Normal),
    Font(R.font.red_hat_mono_medium, FontWeight.Medium),
    Font(R.font.red_hat_mono_semibold, FontWeight.SemiBold),
)

/**
 * Monospace styles used for clocks, coordinates, notation and evaluation numbers.
 */
object LokeType {
    val MonoLarge = TextStyle(
        fontFamily = RedHatMono,
        fontWeight = FontWeight.SemiBold,
        fontSize = 28.sp,
        lineHeight = 32.sp,
        letterSpacing = (-0.5).sp,
    )
    val MonoMedium = TextStyle(
        fontFamily = RedHatMono,
        fontWeight = FontWeight.Medium,
        fontSize = 14.sp,
        lineHeight = 20.sp,
    )
    val MonoSmall = TextStyle(
        fontFamily = RedHatMono,
        fontWeight = FontWeight.Normal,
        fontSize = 12.sp,
        lineHeight = 16.sp,
    )
    val DisplayMobile = TextStyle(
        fontFamily = RedHatDisplay,
        fontWeight = FontWeight.Bold,
        fontSize = 30.sp,
        lineHeight = 36.sp,
        letterSpacing = (-0.3).sp,
    )
}

val LokeachessTypography = Typography(
    displayLarge = TextStyle(
        fontFamily = RedHatDisplay,
        fontWeight = FontWeight.Bold,
        fontSize = 40.sp,
        lineHeight = 46.sp,
        letterSpacing = (-0.5).sp,
    ),
    displayMedium = LokeType.DisplayMobile,
    displaySmall = TextStyle(
        fontFamily = RedHatDisplay,
        fontWeight = FontWeight.Bold,
        fontSize = 28.sp,
        lineHeight = 34.sp,
        letterSpacing = (-0.25).sp,
    ),
    headlineLarge = TextStyle(
        fontFamily = RedHatDisplay,
        fontWeight = FontWeight.Bold,
        fontSize = 26.sp,
        lineHeight = 32.sp,
        letterSpacing = (-0.25).sp,
    ),
    headlineMedium = TextStyle(
        fontFamily = RedHatDisplay,
        fontWeight = FontWeight.Bold,
        fontSize = 20.sp,
        lineHeight = 26.sp,
        letterSpacing = (-0.1).sp,
    ),
    headlineSmall = TextStyle(
        fontFamily = RedHatDisplay,
        fontWeight = FontWeight.Bold,
        fontSize = 18.sp,
        lineHeight = 24.sp,
        letterSpacing = (-0.1).sp,
    ),
    titleLarge = TextStyle(
        fontFamily = Commissioner,
        fontWeight = FontWeight.SemiBold,
        fontSize = 18.sp,
        lineHeight = 24.sp,
        letterSpacing = (-0.1).sp,
    ),
    titleMedium = TextStyle(
        fontFamily = Commissioner,
        fontWeight = FontWeight.SemiBold,
        fontSize = 15.sp,
        lineHeight = 21.sp,
    ),
    titleSmall = TextStyle(
        fontFamily = Commissioner,
        fontWeight = FontWeight.SemiBold,
        fontSize = 14.sp,
        lineHeight = 20.sp,
    ),
    bodyLarge = TextStyle(
        fontFamily = Commissioner,
        fontWeight = FontWeight.Normal,
        fontSize = 16.sp,
        lineHeight = 24.sp,
    ),
    bodyMedium = TextStyle(
        fontFamily = Commissioner,
        fontWeight = FontWeight.Normal,
        fontSize = 14.sp,
        lineHeight = 20.sp,
    ),
    bodySmall = TextStyle(
        fontFamily = Commissioner,
        fontWeight = FontWeight.Normal,
        fontSize = 12.sp,
        lineHeight = 16.sp,
        letterSpacing = 0.1.sp,
    ),
    labelLarge = TextStyle(
        fontFamily = Commissioner,
        fontWeight = FontWeight.SemiBold,
        fontSize = 14.sp,
        lineHeight = 20.sp,
    ),
    labelMedium = TextStyle(
        fontFamily = Commissioner,
        fontWeight = FontWeight.SemiBold,
        fontSize = 12.sp,
        lineHeight = 16.sp,
        letterSpacing = 0.2.sp,
    ),
    labelSmall = TextStyle(
        fontFamily = Commissioner,
        fontWeight = FontWeight.Medium,
        fontSize = 12.sp,
        lineHeight = 14.sp,
        letterSpacing = 0.2.sp,
    ),
)
~~~~~~

## core/designsystem/src/test/kotlin/com/lokeachess/core/designsystem/theme/BoardIndicatorsTest.kt

~~~~~~kt
package com.lokeachess.core.designsystem.theme

import androidx.compose.ui.graphics.Color
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class BoardIndicatorsTest {

    private val indicators = BoardIndicators(
        legal = Color(0xFF00523E),
        capture = Color(0xFF00523E),
        selection = Color(0xFFAC331B),
    )

    @Test
    fun contrastRatioFollowsWcag() {
        assertEquals(21f, BoardIndicatorContrast.contrastRatio(Color.Black, Color.White), 0.01f)
        assertEquals(1f, BoardIndicatorContrast.contrastRatio(Color.White, Color.White), 0.001f)
    }

    @Test
    fun aToneThatAlreadyStandsOutIsKeptExactly() {
        val base = Color(0xFF102030)
        assertEquals(base, BoardIndicatorContrast.on(Color.White, base, alpha = 1f))
        assertEquals(Color(0xFFF0F0F0), BoardIndicatorContrast.on(Color.Black, Color(0xFFF0F0F0), alpha = 1f))
    }

    @Test
    fun aToneThatMatchesTheSquareIsPushedAwayFromIt() {
        val square = Color(0xFF94C9B1)
        val tone = BoardIndicatorContrast.on(square, square, BoardIndicators.DOT_ALPHA)
        assertNotEquals(square, tone)
        assertTrue(
            BoardIndicatorContrast.renderedContrast(tone, square, BoardIndicators.DOT_ALPHA) >=
                BoardIndicatorContrast.MIN_CONTRAST,
        )
    }

    @Test
    fun lightSquaresDarkenTheToneAndDarkSquaresLightenIt() {
        val accent = Color(0xFF7A9E8A)
        val onLight = BoardIndicatorContrast.on(Color(0xFFFAFBF9), accent, BoardIndicators.DOT_ALPHA)
        val onDark = BoardIndicatorContrast.on(Color(0xFF1B1F1D), accent, BoardIndicators.DOT_ALPHA)
        assertTrue(
            BoardIndicatorContrast.relativeLuminance(onLight) <
                BoardIndicatorContrast.relativeLuminance(onDark),
        )
    }

    @Test
    fun theAdjustedToneKeepsTheHueOfThePalette() {
        val cases = listOf(
            Color(0xFF292F91) to Color(0xFF1B1F5E),
            Color(0xFF4A1528) to Color(0xFF300E1A),
            Color(0xFFB6D94C) to Color(0xFFB6D94C),
            Color(0xFFFF6F3C) to Color(0xFFA64827),
        )
        cases.forEach { (base, square) ->
            val tone = BoardIndicatorContrast.on(square, base, BoardIndicators.DOT_ALPHA)
            val difference = kotlin.math.abs(BoardIndicatorContrast.hueOf(base) - BoardIndicatorContrast.hueOf(tone))
            assertTrue(
                "hue drifted from ${BoardIndicatorContrast.hueOf(base)} to ${BoardIndicatorContrast.hueOf(tone)}",
                minOf(difference, 1f - difference) < 0.01f,
            )
        }
    }

    @Test
    fun thePaletteHueSurvivesTheAdjustmentWhenItCan() {
        val accent = Color(0xFF00523E)
        val onLight = BoardIndicatorContrast.on(Color(0xFFFAFBF9), accent, BoardIndicators.DOT_ALPHA)
        assertTrue(onLight.green > onLight.red)
        assertTrue(onLight.green > onLight.blue)
    }

    @Test
    fun everyHueOnEveryLightnessStaysVisibleAtTheDotAlpha() {
        for (hue in 0 until 360 step 15) {
            for (step in 0..10) {
                val lightness = (step / 10f).coerceIn(0.02f, 0.98f)
                val square = Color.hsl(hue.toFloat(), 0.45f, lightness)
                val tone = BoardIndicatorContrast.on(square, square, BoardIndicators.DOT_ALPHA)
                val contrast = BoardIndicatorContrast.renderedContrast(tone, square, BoardIndicators.DOT_ALPHA)
                assertTrue(
                    "hue $hue lightness $lightness gave $contrast",
                    contrast >= BoardIndicatorContrast.MIN_CONTRAST,
                )
            }
        }
    }

    @Test
    fun eachIndicatorIsPaintedWithItsOwnAlpha() {
        val square = Color(0xFF94C9B1)
        // Color stores alpha in 8 bits, so 0.7 comes back as 179/255.
        assertEquals(BoardIndicators.DOT_ALPHA, indicators.legalOn(square).alpha, 0.01f)
        assertEquals(BoardIndicators.RING_ALPHA, indicators.captureOn(square).alpha, 0.01f)
        assertEquals(BoardIndicators.BORDER_ALPHA, indicators.selectionOn(square).alpha, 0.01f)
    }

    @Test
    fun paintedIndicatorsAreVisibleOnTheSquareTheyAreDrawnOn() {
        val squares = listOf(
            Color(0xFFFAFBF9),
            Color(0xFF94C9B1),
            Color(0xFF1B1F1D),
            Color(0xFF3E6B57),
            Color(0xFF7A9E8A),
        )
        squares.forEach { square ->
            listOf(
                indicators.legalOn(square),
                indicators.captureOn(square),
                indicators.selectionOn(square),
            ).forEach { painted ->
                val contrast = BoardIndicatorContrast.visibleContrast(painted, square)
                assertTrue("contrast $contrast on $square", contrast >= BoardIndicatorContrast.MIN_CONTRAST)
            }
        }
    }

    @Test
    fun aRestyledBoardCopyAlsoRestyledItsIndicators() {
        val restyled = defaultBoardColors(darkTheme = false).copy(
            legalDestination = Color(0xFF4A1528).copy(alpha = 0.48f),
            selection = Color(0xFF292F91).copy(alpha = 0.32f),
        )
        assertEquals(Color(0xFF4A1528), restyled.indicators.legal)
        assertEquals(Color(0xFF4A1528), restyled.indicators.capture)
        assertEquals(Color(0xFF292F91), restyled.indicators.selection)
    }

    @Test
    fun boardColoursDeriveTheirTonesFromTheExistingPaletteTints() {
        val colors = BoardColors(
            lightSquare = Color(0xFFFAFBF9),
            darkSquare = Color(0xFF94C9B1),
            highlight = Color(0xFFF7E57C),
            selection = Color(0xFF00523E).copy(alpha = 0.34f),
            lastMove = Color(0xFFF7E57C).copy(alpha = 0.55f),
            legalDestination = Color(0xFFAC331B).copy(alpha = 0.48f),
            coordinateOnLight = Color.Black,
            coordinateOnDark = Color.White,
            checkGlow = Color(0xFFBA1A1A).copy(alpha = 0.55f),
            whitePieceFill = Color.White,
            blackPieceFill = Color(0xFF1E2024),
            pieceOutline = Color(0xFF1E2024),
        )
        assertEquals(Color(0xFFAC331B), colors.indicators.legal)
        assertEquals(Color(0xFF00523E), colors.indicators.selection)
    }
}
~~~~~~

## core/designsystem/src/test/kotlin/com/lokeachess/core/designsystem/theme/MotionTest.kt

~~~~~~kt
package com.lokeachess.core.designsystem.theme

import androidx.compose.animation.core.SnapSpec
import androidx.compose.animation.core.TweenSpec
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class MotionTest {

    @Test
    fun animatorScaleZeroEnablesReducedMotion() {
        assertTrue(isReducedMotionScale(0f))
        assertTrue(isReducedMotionScale(-0.5f))
        assertFalse(isReducedMotionScale(0.5f))
        assertFalse(isReducedMotionScale(1f))
    }

    @Test
    fun durationCollapsesToZeroWhenReducedMotionIsActive() {
        assertEquals(0, lokeDurationMs(LokeMotion.StandardMs, reducedMotion = true))
        assertEquals(0, lokeDurationMs(LokeMotion.FastMs, reducedMotion = true))
        assertEquals(LokeMotion.StandardMs, lokeDurationMs(LokeMotion.StandardMs, reducedMotion = false))
        assertEquals(0, lokeDurationMs(-10, reducedMotion = false))
    }

    @Test
    fun lokeTweenReturnsSnapSpecWhenReducedMotionIsActive() {
        val reduced = lokeTween<Float>(durationMs = LokeMotion.StandardMs, reducedMotion = true)
        val normal = lokeTween<Float>(durationMs = LokeMotion.StandardMs, reducedMotion = false)

        assertTrue("Expected SnapSpec when reduced motion is enabled", reduced is SnapSpec<*>)
        assertTrue("Expected TweenSpec when animations are enabled", normal is TweenSpec<*>)
        assertEquals(LokeMotion.StandardMs, (normal as TweenSpec<*>).durationMillis)
    }

    @Test
    fun interactiveDurationsStaySubtleBetween100And250Ms() {
        assertTrue(LokeMotion.FastMs in 100..250)
        assertTrue(LokeMotion.StandardMs in 100..250)
        assertTrue(LokeMotion.EmphasizedMs in 100..250)
    }
}
~~~~~~
