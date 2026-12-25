import XCTest
@testable import UniversalThemes

final class UniversalThemesTests: XCTestCase {
    func testCatalogCountAndNoWayHomeVariants() throws {
        let catalog = try ThemeCatalog.loadBundled()
        XCTAssertEqual(catalog.listThemes().count, 84)
        XCTAssertEqual(catalog.migrationMap().count, 38)
        XCTAssertEqual(catalog.migrateID("palette_crimson_web"), ThemeCatalog.noWayHomeID)

        let third = try catalog.resolve(id: ThemeCatalog.noWayHomeID, mode: .third, hostAppearance: .light)
        XCTAssertTrue(third.isDark)
        XCTAssertEqual(third.background.hex, "#E72020")
        XCTAssertEqual(third.primary.hex, "#223057")

        let sysDark = try catalog.resolve(id: ThemeCatalog.noWayHomeID, mode: .system, hostAppearance: .dark)
        XCTAssertTrue(sysDark.isDark)
        XCTAssertEqual(sysDark.background.hex, "#000000")
    }
}
