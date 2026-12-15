// swift-tools-version: 5.9
import CompilerPluginSupport
import PackageDescription

// Minimal Linux stand-in for Apple's SwiftUIMacros compiler plugin. The
// real plugin ships as a Mach-O dylib in the Xcode toolchain and cannot
// run on Linux, which breaks any SwiftUI code using @State. This stub
// implements StateMacro with the classic property-wrapper storage
// pattern. Build with the host (Linux) Swift toolchain and install the
// resulting executable to <prefix>/macro-plugins/SwiftUIMacros; the
// toolchain shim loads it via -load-plugin-executable.
let package = Package(
    name: "SwiftUIMacrosStub",
    products: [
        .executable(name: "SwiftUIMacros", targets: ["SwiftUIMacros"])
    ],
    dependencies: [
        .package(url: "https://github.com/swiftlang/swift-syntax.git", from: "604.0.0-latest")
    ],
    targets: [
        .macro(
            name: "SwiftUIMacros",
            dependencies: [
                .product(name: "SwiftSyntaxMacros", package: "swift-syntax"),
                .product(name: "SwiftCompilerPlugin", package: "swift-syntax"),
            ]
        )
    ]
)
