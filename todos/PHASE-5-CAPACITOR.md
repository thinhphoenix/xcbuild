# Phase 5: Capacitor

Progress: ██████████████ 100% (4/4)

Goal: a pinned Capacitor sample builds (unsigned) through the drop-in `xcodebuild`/`xcrun` shims on Linux.

- [x] Pin a Capacitor sample app (fixed version) as a test fixture in the repo
- [x] Make `pod install` work on Linux for the generated `ios/` project (CocoaPods/Ruby), or document the exact workaround/shim required
- [x] Ensure the Rust drop-in `xcodebuild`/`xcrun` shims on `PATH` satisfy Capacitor scripts (`cap sync` / build)
- [x] Build the Capacitor sample as an unsigned `.app` via the `xcbuild` workspace; verify bundle contents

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
- **Resolved (later sessions):** with Phase 4 Swift working, the
  workspace now builds end-to-end unsigned (`ARCHS=arm64` override —
  ld64.lld mishandles arm64e ObjC relocations in pod objects).
  Fixes required along the way, all general xcbuild/shim fixes:
  DependencyResolver product-name indexing by path basename + target
  name (CocoaPods aggregate `Pods_App.framework`); `FULL_PRODUCT_NAME`
  from product path basename; `MACH_O_TYPE` in ProductType specs;
  `-dynamiclib` -> `-dylib` link translation; autolink-group expansion
  in the shim linker (incl. SwiftUICore client-restriction drop and a
  generated `__isPlatformVersionAtLeast` stub); libtool `-filelist`;
  HeadersResolver modulemap -> `Modules/module.modulemap` plus
  framework header-folder settings; Swift header also copied into
  framework `Headers/`; generated-files headermap entries for the
  Swift header; `EvaluateCondition` now handles `&&`/`||` (compound
  spec conditions like CLANG_MODULE_IMPLEMENTATION_OF actually fire);
  `CLANG_ALLOW_NON_MODULAR_INCLUDES_IN_FRAMEWORK_MODULES` default YES;
  `TOOLCHAIN_DIR` exported to script phases.
- Placeholder caveat (documented at build time by shim warnings):
  `ibtool`/`actool` emit empty placeholder `.nib`/`.car` only when
  `XCBUILD_IBTOOL_PLACEHOLDER=1` / `XCBUILD_ACTOOL_PLACEHOLDER=1` are
  set — the resulting app builds and bundles correctly but storyboard
  UI and asset catalogs are blank until real implementations land.
- Verified bundle: `App.app/App` Mach-O arm64, `Frameworks/` with
  Capacitor + Cordova frameworks and SwiftSupport dylibs,
  `public/` web assets, `capacitor.config.json`, processed
  `Info.plist`, placeholder storyboardc bundles and Assets.car.
