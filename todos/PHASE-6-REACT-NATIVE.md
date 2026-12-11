# Phase 6: React Native

Progress: ███████░░░░░░░ 50% (2/4)

Goal: a pinned React Native sample builds (unsigned) through the drop-in shims on Linux.

- [x] Pin a React Native sample (fixed version) as a test fixture; generate the `ios/` workspace
- [x] Shim the `PATH` tools RN build scripts call (`xcodebuild`/`xcrun`/`codesign`); verify Node/Metro bundling runs on Linux
- [ ] Handle Hermes and prebuilt XCFrameworks linking through the `ld64.lld` path
- [ ] Build the RN sample as an unsigned `.app`; verify the JS bundle and Mach-O binary are present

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
