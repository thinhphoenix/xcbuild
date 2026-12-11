# Phase 5: Capacitor

Progress: ██████████▒░░░ 75% (3/4)

Goal: a pinned Capacitor sample builds (unsigned) through the drop-in `xcodebuild`/`xcrun` shims on Linux.

- [x] Pin a Capacitor sample app (fixed version) as a test fixture in the repo
- [x] Make `pod install` work on Linux for the generated `ios/` project (CocoaPods/Ruby), or document the exact workaround/shim required
- [x] Ensure the Rust drop-in `xcodebuild`/`xcrun` shims on `PATH` satisfy Capacitor scripts (`cap sync` / build)
- [ ] Build the Capacitor sample as an unsigned `.app` via the `xcbuild` workspace; verify bundle contents

## Notes

- Fixture: `tests/fixtures/CapacitorHello/` pinned to **Capacitor 7.6.11**
  (last CocoaPods-based major; 8/9.x switched iOS to SwiftPM, which
  xcbuild does not support). `generate.sh` = npm install + `cap add ios`
  + `make_scheme.py` + `pod install`. Generated `ios/` and
  `node_modules/` are gitignored.
- `cap add ios` works on Linux (no macOS gate for generation).
  `pod install` works with system CocoaPods 1.17.0 (Ruby gem) — run as a
  non-root user (`builder` in WSL; CocoaPods refuses root). Local-path
  pods (Capacitor/CapacitorCordova) resolve via `node_modules` group
  paths in Pods.xcodeproj; no Pods/Capacitor symlink is created.
- Template ships no shared scheme: `make_scheme.py` deterministically
  writes `App.xcscheme` (target id parsed from project.pbxproj), the
  same thing Xcode would auto-create.
- Drop-in shims for Capacitor scripts: `xcodebuild` = xcbuild binary
  (its `clean` action was implemented in xcdriver: removes the
  project's DerivedData dir by hash; also fixed recursive
  `DefaultFilesystem::removeDirectory` which tried to rmdir non-empty
  subdirectories during the traversal), `xcrun` = xcbuild's own xcrun
  tool (`--sdk iphoneos --show-sdk-path` verified). With these on PATH,
  `npx cap sync ios` completes including its pod-install step.
- Task 4 blocker evidence (build reaches CompileStoryboard, then stops):
  1. `ibtool` stub — Main.storyboard/LaunchScreen compile to proprietary
     `.nib`; implementing storyboard->nib is future work (Phase 3 stub
     operates as designed).
  2. Next after ibtool: Swift files (App `AppDelegate.swift`, Capacitor
     pod Swift sources) hit the `swiftc` stub — Phase 4 gate (Swift 6.4
     Linux toolchain missing for the Xcode 27.3 SDK pin).
  3. `[CP] Embed Pods Frameworks` script will need the Phase 8
     `codesign` shim.
  Workspace/scheme resolution, the `[CP] Check Pods Manifest.lock`
  script phase, and auxiliary-file generation all pass.
