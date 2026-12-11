# Phase 6: React Native

Progress: ██████████████ 100% (4/4)

Goal: a pinned React Native sample builds (unsigned) through the drop-in shims on Linux.

- [x] Pin a React Native sample (fixed version) as a test fixture; generate the `ios/` workspace
- [x] Shim the `PATH` tools RN build scripts call (`xcodebuild`/`xcrun`/`codesign`); verify Node/Metro bundling runs on Linux
- [x] Handle Hermes and prebuilt XCFrameworks linking through the `ld64.lld` path
- [x] Build the RN sample as an unsigned `.app`; verify the JS bundle and Mach-O binary are present

## Notes

- Fixture: `tests/fixtures/ReactNativeHello/` (generate.sh + README;
  generated app gitignored). Pins: react-native **0.89.0**, CLI 21.1.2,
  react 19.3.0 (template). Template ships a shared scheme
  (`ReactNativeHello.xcscheme`) — no scheme generation needed.
- Generation + pod install on Linux work: CLI init (skip-install),
  `npm install` (862 pkgs), `pod install` (88 deps / 87 pods) — but only
  with drop-in `xcodebuild`/`xcrun` on PATH: RN's Podfile evaluates
  `xcodebuild -version` (now prints real `Xcode 27.3 / Build version
  27C47` from DEVELOPER_DIR/version.plist via VersionAction fix) and
  its post_install runs ``command -v ccache`` through Ruby backticks
  (direct exec of `command`; supplied by a tiny `command` shim in
  generate.sh's .shimbin). Prebuilt React-Core/Hermes tarballs download
  and install fine; Codegen runs on Linux.
- Metro bundling verified on Linux: `react-native bundle --platform ios`
  produced a 1.7 MB jsbundle + assets.
- `ARCHS` was empty for template targets (same root cause as Phase 3:
  platform Architecture specs no longer exist as files). Fixed generally
  in `PlatformArchitecturesLevel`: fall back to per-platform defaults
  (ARCHS_STANDARD/VALID_ARCHS) when no Architecture specs are found in
  spec domains. This also unblocks Capacitor/Flutter targets later.
- Task 4 blocker: workspace build generates correct invocations and
  stops at `CompileSwiftSources` on the `swiftc` shim stub (AppDelegate.swift,
  SceneDelegate.swift; deployment target ios15.1 from RN template).
  Hermes/XCFramework *linking* (task 3) not reached yet — build order
  compiles the App target's Swift before linking pod frameworks;
  untested until Phase 4 (Swift) unblocks. `codesign` shim is likewise
  still the Phase 8 stub.
- **Resolved (later sessions):** workspace builds end-to-end unsigned
  (`ARCHS=arm64` override — ld64.lld mishandles arm64e ObjC relocations
  in pod objects; `CODE_SIGNING_ALLOWED=NO`). Verified bundle:
  `ReactNativeHello.app` Mach-O arm64 executable, Hermes-bytecode
  `main.jsbundle` (2.8 MB), embedded `React`/`ReactNativeDependencies`/
  `hermesvm` frameworks + SwiftSupport dylibs, assets, privacy bundles,
  processed Info.plist; placeholder LaunchScreen.storyboardc / Assets.car
  via the env-gated ibtool/actool placeholders (Phase 5).
- Fixes required, all in the toolchain shim (no project-specific hacks):
  - Module handling for clang compiles (verified by replaying the exact
    failing invocations): `-fno-implicit-module-maps` for C++/ObjC++
    units (Linux clang otherwise auto-loads the SDK libc++ modulemap
    and pod header-dir modulemaps, breaking std::underlying_type in
    Yoga and making jsi::Value / std::shared_ptr invisible); explicit
    `-fmodule-map-file` args dropped except for units using `@import`
    in their own sources or implementing a module
    (`-fmodule-implementation-of`). Pure C/ObjC units keep implicit
    discovery (Cordova's `@import Foundation`). `-fno-cxx-modules`
    alone was tried and reverted: it breaks std:: visibility for
    module consumers (RNCSafeAreaContext.mm).
  - swiftc importer: register `<dir>/<dirname>.modulemap` files found
    in `-I` dirs explicitly via `-Xcc -fmodule-map-file` (Xcode's
    importer searches for them; the open-source importer does not) —
    fixes `import ReactAppDependencyProvider` in SceneDelegate.swift.
  - Link: `__isPlatformVersionAtLeast` stub generation now also scans
    BSD-ar archive members (`#1/<len>` name prefix) resolved through
    `-L`/`-l<name>` (reference came from
    `libreact-native-safe-area-context.a`).
- Hermes bundling on Linux: RN's bundle script prefers the macOS
  `hermesc` (`osx-bin`); pass
  `HERMES_CLI_PATH=<ws>/node_modules/hermes-compiler/hermesc/linux64-bin/hermesc`
  as a build-setting override (script phases only see build settings,
  not process env). Same-package Linux hermesc emits matching bytecode.
- Regression-checked after the shim changes: Capacitor workspace and
  HelloSwift fixture rebuild green; xcbuild ctest 55/55.
