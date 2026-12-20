// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "Capacitor",
    platforms: [
        .iOS(.v14),
    ],
    products: [
        .library(
            name: "Capacitor",
            targets: ["Capacitor"]
        ),
    ],
    targets: [
        .target(
            name: "Capacitor",
            dependencies: ["CapacitorC"]
        ),
        .target(
            name: "CapacitorC"
        ),
    ]
)
