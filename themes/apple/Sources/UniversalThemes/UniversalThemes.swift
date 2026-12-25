import Foundation

public enum ThemeSource: String, Codable, Sendable {
    case shippedPalette
    case builtIn
}

public enum HostAppearance: String, Codable, Sendable {
    case light
    case dark
}

public enum NoWayHomeMode: String, Codable, Sendable {
    case system = "SYSTEM"
    case light = "LIGHT"
    case dark = "DARK"
    case third = "THIRD"
}

public enum ThemeError: Error, Sendable {
    case resourceMissing(String)
    case invalidColor(String)
    case invalidCatalog(String)
    case themeNotFound(String)
}

public struct ThemeColor: Equatable, Hashable, Sendable {
    public let a: UInt8
    public let r: UInt8
    public let g: UInt8
    public let b: UInt8

    public init(a: UInt8, r: UInt8, g: UInt8, b: UInt8) {
        self.a = a; self.r = r; self.g = g; self.b = b
    }

    public static func parseHex(_ input: String) throws -> ThemeColor {
        let trimmed = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.hasPrefix("#") else { throw ThemeError.invalidColor(trimmed) }
        let hex = String(trimmed.dropFirst())
        guard hex.count == 6 || hex.count == 8, let value = UInt32(hex, radix: 16) else {
            throw ThemeError.invalidColor(trimmed)
        }
        if hex.count == 6 {
            return ThemeColor(
                a: 0xFF,
                r: UInt8((value >> 16) & 0xFF),
                g: UInt8((value >> 8) & 0xFF),
                b: UInt8(value & 0xFF)
            )
        }
        return ThemeColor(
            a: UInt8((value >> 24) & 0xFF),
            r: UInt8((value >> 16) & 0xFF),
            g: UInt8((value >> 8) & 0xFF),
            b: UInt8(value & 0xFF)
        )
    }

    public var hex: String {
        if a == 0xFF {
            return String(format: "#%02X%02X%02X", r, g, b)
        }
        return String(format: "#%02X%02X%02X%02X", a, r, g, b)
    }

    public var relativeLuminance: Double {
        func linear(_ ch: UInt8) -> Double {
            let c = Double(ch) / 255.0
            return c <= 0.03928 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }

    public func withAlpha(_ alpha: Double) -> ThemeColor {
        let clamped = min(max(alpha, 0.0), 1.0)
        return ThemeColor(a: UInt8((clamped * 255.0).rounded()), r: r, g: g, b: b)
    }

    public func compositeOver(_ background: ThemeColor) -> ThemeColor {
        let alpha = Double(a) / 255.0
        let inv = 1.0 - alpha
        func blend(_ fg: UInt8, _ bg: UInt8) -> UInt8 {
            UInt8(min(max((Double(fg) * alpha + Double(bg) * inv).rounded(), 0.0), 255.0))
        }
        return ThemeColor(a: 0xFF, r: blend(r, background.r), g: blend(g, background.g), b: blend(b, background.b))
    }

    public func contrastRatio(with other: ThemeColor) -> Double {
        let l1 = relativeLuminance
        let l2 = other.relativeLuminance
        return (max(l1, l2) + 0.05) / (min(l1, l2) + 0.05)
    }
}

public struct SurfaceGridTokens: Equatable, Sendable {
    public let lightSquare: ThemeColor
    public let darkSquare: ThemeColor
    public let highlight: ThemeColor
}

public struct ThemeDefinition: Equatable, Sendable {
    public let id: String
    public let name: String
    public let category: String
    public let source: ThemeSource
    public let primary: ThemeColor
    public let accent: ThemeColor
    public let background: ThemeColor
    public let surface: ThemeColor
    public let text: ThemeColor
    public let gridTokens: SurfaceGridTokens
}

public struct ResolvedTheme: Equatable, Sendable {
    public let id: String
    public let name: String
    public let category: String
    public let isDark: Bool
    public let activeVariant: NoWayHomeMode?
    public let primary: ThemeColor
    public let accent: ThemeColor
    public let background: ThemeColor
    public let surface: ThemeColor
    public let text: ThemeColor
    public let gridTokens: SurfaceGridTokens
    public let surfaceAlpha: Double
    public let buttonAlpha: Double
}

private struct RawShipped: Decodable {
    let id: String?
    let name: String
    let category: String
    let primary: String
    let accent: String
    let background: String
    let surface: String
    let text: String
}

private struct RawBuiltInBoard: Decodable {
    let lightSquare: String
    let darkSquare: String
    let highlight: String
}

private struct RawBuiltIn: Decodable {
    let id: String
    let name: String
    let category: String
    let primary: String
    let accent: String
    let background: String
    let surface: String
    let text: String
    let board: RawBuiltInBoard
}

private struct RawNwhVariant: Decodable {
    let isDark: Bool?
    let primary: String
    let accent: String
    let background: String
    let surface: String
    let text: String
    let board: RawBuiltInBoard
    let surfaceAlpha: Double
    let buttonAlpha: Double
}

private struct RawNwhBundle: Decodable {
    let paletteId: String
    let light: RawNwhVariant
    let dark: RawNwhVariant
    let third: RawNwhVariant
}

/// Independent Universal Themes catalogue for iOS, iPadOS, and macOS.
public final class ThemeCatalog: Sendable {
    public static let noWayHomeID = "palette_no_way_home"
    public static let expectedTotalBaseThemes = 84

    private let themes: [ThemeDefinition]
    private let byID: [String: ThemeDefinition]
    private let dedupMap: [String: String]
    private let nwhBundle: RawNwhBundle

    private init(themes: [ThemeDefinition], byID: [String: ThemeDefinition], dedupMap: [String: String], nwhBundle: RawNwhBundle) {
        self.themes = themes
        self.byID = byID
        self.dedupMap = dedupMap
        self.nwhBundle = nwhBundle
    }

    public static func loadBundled() throws -> ThemeCatalog {
        func read(_ file: String) throws -> Data {
            guard let url = Bundle.module.url(forResource: file, withExtension: "json", subdirectory: "Catalog") else {
                throw ThemeError.resourceMissing("Catalog/\(file).json")
            }
            return try Data(contentsOf: url)
        }
        let decoder = JSONDecoder()
        let shipped = try decoder.decode([RawShipped].self, from: read("palettes"))
        let builtIn = try decoder.decode([RawBuiltIn].self, from: read("built_in_palettes"))
        let dedup = try decoder.decode([String: String].self, from: read("palette_dedup_map"))
        let nwh = try decoder.decode(RawNwhBundle.self, from: read("no_way_home_variants"))

        var all: [ThemeDefinition] = []
        var map: [String: ThemeDefinition] = [:]
        for raw in shipped {
            let trimmedId = raw.id?.trimmingCharacters(in: .whitespacesAndNewlines)
            let id = (trimmedId?.isEmpty == false ? trimmedId : nil) ?? Self.resolvePaletteSlug(raw.name)
            let primary = try ThemeColor.parseHex(raw.primary)
            let accent = try ThemeColor.parseHex(raw.accent)
            let background = try ThemeColor.parseHex(raw.background)
            let surface = try ThemeColor.parseHex(raw.surface)
            let text = try ThemeColor.parseHex(raw.text)
            let def = ThemeDefinition(
                id: id,
                name: raw.name,
                category: raw.category,
                source: .shippedPalette,
                primary: primary,
                accent: accent,
                background: background,
                surface: surface,
                text: text,
                gridTokens: deriveGridTokens(primary: primary, accent: accent, background: background, surface: surface)
            )
            if map[id] != nil { throw ThemeError.invalidCatalog("duplicate id \(id)") }
            map[id] = def
            all.append(def)
        }
        for raw in builtIn {
            let def = ThemeDefinition(
                id: raw.id,
                name: raw.name,
                category: raw.category,
                source: .builtIn,
                primary: try ThemeColor.parseHex(raw.primary),
                accent: try ThemeColor.parseHex(raw.accent),
                background: try ThemeColor.parseHex(raw.background),
                surface: try ThemeColor.parseHex(raw.surface),
                text: try ThemeColor.parseHex(raw.text),
                gridTokens: SurfaceGridTokens(
                    lightSquare: try ThemeColor.parseHex(raw.board.lightSquare),
                    darkSquare: try ThemeColor.parseHex(raw.board.darkSquare),
                    highlight: try ThemeColor.parseHex(raw.board.highlight)
                )
            )
            if map[raw.id] != nil { throw ThemeError.invalidCatalog("duplicate id \(raw.id)") }
            map[raw.id] = def
            all.append(def)
        }
        guard all.count == expectedTotalBaseThemes else {
            throw ThemeError.invalidCatalog("expected \(expectedTotalBaseThemes), got \(all.count)")
        }
        return ThemeCatalog(themes: all, byID: map, dedupMap: dedup, nwhBundle: nwh)
    }

    public func listThemes() -> [ThemeDefinition] { themes }
    public func filterByCategory(_ category: String) -> [ThemeDefinition] { themes.filter { $0.category == category } }
    public func migrationMap() -> [String: String] { dedupMap }
    public func migrateID(_ rawID: String) -> String { dedupMap[rawID] ?? rawID }
    public func theme(id: String) -> ThemeDefinition? { byID[migrateID(id)] }

    public func resolve(id: String, mode: NoWayHomeMode = .system, hostAppearance: HostAppearance = .light) throws -> ResolvedTheme {
        guard let def = theme(id: id) else { throw ThemeError.themeNotFound(id) }
        if def.id == Self.noWayHomeID {
            let effective: NoWayHomeMode = mode == .system ? (hostAppearance == .dark ? .dark : .light) : mode
            let v: RawNwhVariant = effective == .dark ? nwhBundle.dark : (effective == .third ? nwhBundle.third : nwhBundle.light)
            return ResolvedTheme(
                id: def.id,
                name: def.name,
                category: def.category,
                isDark: effective == .dark || (v.isDark ?? false),
                activeVariant: effective,
                primary: try ThemeColor.parseHex(v.primary),
                accent: try ThemeColor.parseHex(v.accent),
                background: try ThemeColor.parseHex(v.background),
                surface: try ThemeColor.parseHex(v.surface),
                text: try ThemeColor.parseHex(v.text),
                gridTokens: SurfaceGridTokens(
                    lightSquare: try ThemeColor.parseHex(v.board.lightSquare),
                    darkSquare: try ThemeColor.parseHex(v.board.darkSquare),
                    highlight: try ThemeColor.parseHex(v.board.highlight)
                ),
                surfaceAlpha: v.surfaceAlpha,
                buttonAlpha: v.buttonAlpha
            )
        }
        return ResolvedTheme(
            id: def.id,
            name: def.name,
            category: def.category,
            isDark: def.background.relativeLuminance < 0.25,
            activeVariant: nil,
            primary: def.primary,
            accent: def.accent,
            background: def.background,
            surface: def.surface,
            text: def.text,
            gridTokens: def.gridTokens,
            surfaceAlpha: 1.0,
            buttonAlpha: 1.0
        )
    }

    public static func resolvePaletteSlug(_ name: String) -> String {
        let lower = name.lowercased()
        let replaced = lower.replacingOccurrences(of: "[^a-z0-9]+", with: "_", options: .regularExpression)
        let trimmed = replaced.trimmingCharacters(in: CharacterSet(charactersIn: "_"))
        return "palette_\(trimmed.isEmpty ? "palette" : trimmed)"
    }

    public static func deriveGridTokens(primary: ThemeColor, accent: ThemeColor, background: ThemeColor, surface: ThemeColor) -> SurfaceGridTokens {
        var light = background.relativeLuminance >= surface.relativeLuminance ? background : surface
        var dark = background.relativeLuminance >= surface.relativeLuminance ? surface : background
        if abs(light.relativeLuminance - dark.relativeLuminance) < 0.06 {
            dark = primary
        }
        if light.relativeLuminance < dark.relativeLuminance {
            swap(&light, &dark)
        }
        return SurfaceGridTokens(lightSquare: light, darkSquare: dark, highlight: accent)
    }
}
