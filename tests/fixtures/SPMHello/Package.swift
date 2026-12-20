// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "SPMHello",
    platforms: [
        .iOS(.v14),
    ],
    products: [
        .library(
            name: "SPMHello",
            type: .dynamic,
            targets: ["SPMHello"]
        ),
    ],
    targets: [
        .target(
            name: "SPMHello"
        ),
    ]
)
