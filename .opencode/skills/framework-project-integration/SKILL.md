---
name: Framework Project Integration
description: Use when adding or verifying Capacitor, React Native, or Flutter sample projects building through xcbuild on Linux — drop-in xcodebuild/xcrun shims on PATH, pod install on Linux, per-framework build scripts, and pinned acceptance fixtures.
---

# Framework Project Integration

Each framework ultimately produces an Xcode project/workspace and calls
`xcodebuild`/`xcrun` from its own scripts. Integration = provide
drop-in shims with those names first on `PATH` (the same trick other
cross-platform toolchains use), then verify with a pinned sample. Relevant
TODO phases:
`todos/PHASE-5-CAPACITOR.md`, `todos/PHASE-6-REACT-NATIVE.md`,
`todos/PHASE-7-FLUTTER.md`.

## Shared workflow (all frameworks)

1. Pin the framework + sample version; store the sample as a test
   fixture with its version recorded in the phase file. Never float on
   "latest" — upgrades are deliberate phase work.
2. Ensure shim directory is first on `PATH` (`xcodebuild`, `xcrun`,
   `codesign` shims from the mach-o-linux-shims / codesign-ipa-packaging
   skills) before invoking any framework build command.
3. Build **unsigned first** (`CODE_SIGNING_ALLOWED=NO`); signed `.ipa`
   verification belongs to Phase 8/9 acceptance.
4. Verify bundle contents per framework (below), not just exit code 0.
5. Do not hand-edit generated project files; regenerate them with the
   framework tool so the fixture stays reproducible.
6. Tick the phase task and recalculate progress bars (AGENTS.md TODO.md
   section) per framework.

## Per-framework notes

- **Capacitor**: `cap add ios` generates `ios/App/App.xcodeproj` +
  Podfile. `pod install` must run on Linux (CocoaPods is Ruby; most of
  `xcodeproj` manipulation works — document exactly what breaks).
  Verify: `App.app` contains `capacitor.config.json` assets and the
  Mach-O binary.
- **React Native**: generated `ios/*.xcworkspace`; RN shell scripts
  call `xcodebuild`/`xcrun` directly (shims cover this); Metro/Node
  bundling runs natively on Linux; Hermes and prebuilt XCFrameworks
  must link through `ld64.lld`. Verify: `main.jsbundle` embedded and
  binary present.
- **Flutter**: the Flutter tool refuses iOS builds off macOS. Find the
  supported bypass to produce `ios/Runner.xcworkspace` (config-only /
  project generation path), then build that workspace via shims;
  Flutter engine XCFramework links as a prebuilt Mach-O library.
  Verify: `flutter_assets` embedded. Record every workaround — this is
  the most fragile integration.
