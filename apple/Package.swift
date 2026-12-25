// swift-tools-version: 5.10
import PackageDescription

let package = Package(
    name: "UniversalUpdater",
    platforms: [
        .iOS(.v15),
        .macOS(.v12),
    ],
    products: [
        // Core SDK product with zero UI framework requirement (works with UIKit, AppKit, SwiftUI, CLI).
        .library(
            name: "UniversalUpdater",
            targets: ["UniversalUpdater"]
        ),
        // Optional SwiftUI presentation components (never required by UniversalUpdater).
        .library(
            name: "UniversalUpdaterUI",
            targets: ["UniversalUpdaterUI"]
        ),
    ],
    targets: [
        .target(
            name: "UniversalUpdater",
            path: "Sources/UniversalUpdater"
        ),
        .target(
            name: "UniversalUpdaterUI",
            dependencies: ["UniversalUpdater"],
            path: "Sources/UniversalUpdaterUI"
        ),
        .testTarget(
            name: "UniversalUpdaterTests",
            dependencies: ["UniversalUpdater"],
            path: "Tests/UniversalUpdaterTests"
        ),
        .testTarget(
            name: "UniversalUpdaterUITests",
            dependencies: ["UniversalUpdater", "UniversalUpdaterUI"],
            path: "Tests/UniversalUpdaterUITests"
        ),
    ]
)
