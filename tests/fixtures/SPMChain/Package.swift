// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "SPMChain",
    platforms: [
        .iOS(.v14),
    ],
    products: [
        .library(
            name: "SPMChain",
            type: .static,
            targets: ["SPMChain"]
        ),
    ],
    dependencies: [
        .package(path: "LocalLib"),
    ],
    targets: [
        .target(
            name: "SPMChain",
            dependencies: [
                .product(name: "LocalLib", package: "LocalLib"),
            ]
        ),
    ]
)
