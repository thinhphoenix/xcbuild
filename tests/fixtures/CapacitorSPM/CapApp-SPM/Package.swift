// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "CapApp-SPM",
    platforms: [
        .iOS(.v14),
    ],
    products: [
        .library(
            name: "CapApp-SPM",
            targets: ["CapApp-SPM"]
        ),
    ],
    dependencies: [
        .package(path: "../Capacitor"),
    ],
    targets: [
        .target(
            name: "CapApp-SPM",
            dependencies: [
                .product(name: "Capacitor", package: "Capacitor"),
            ]
        ),
    ]
)
