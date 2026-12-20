// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "LocalLib",
    platforms: [
        .iOS(.v14),
    ],
    products: [
        .library(
            name: "LocalLib",
            targets: ["LocalLib"]
        ),
    ],
    targets: [
        .target(
            name: "LocalLib",
            dependencies: ["LocalLibC"]
        ),
        .target(
            name: "LocalLibC"
        ),
    ]
)
