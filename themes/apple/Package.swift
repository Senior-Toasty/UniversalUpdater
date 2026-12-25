// swift-tools-version: 5.10
import PackageDescription

// Independent Swift Package for the Universal Themes SDK (version tag: universal-themes-v0.1.0).
// Has zero dependency on UniversalUpdater.
let package = Package(
    name: "UniversalThemes",
    platforms: [
        .iOS(.v15),
        .macOS(.v12),
    ],
    products: [
        .library(
            name: "UniversalThemes",
            targets: ["UniversalThemes"]
        ),
    ],
    targets: [
        .target(
            name: "UniversalThemes",
            path: "Sources/UniversalThemes",
            resources: [
                .copy("Catalog"),
            ]
        ),
        .testTarget(
            name: "UniversalThemesTests",
            dependencies: ["UniversalThemes"],
            path: "Tests/UniversalThemesTests"
        ),
    ]
)
