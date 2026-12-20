# Phase 9: Hardening + Docs

Progress: ██████████████ 100% (47/47)

Goal: Xcode-compatible equivalence proven by the acceptance matrix, reproducible from a clean WSL setup. Out of scope (locked): VS Code extension, App Store Connect tooling, MCP servers, on-device debugging, simulator run/test.

- [x] Add/verify common `xcodebuild` query surface and exit-code conventions (64 usage / 65 build failure / 66 not found): `-list -json`, `-showBuildSettings`, `-showsdks`, `-showdestinations`, `xcrun --show-sdk-path`, `codesign` verify
- [x] Acceptance matrix script: builds every pinned sample (ObjC, Swift, Capacitor, React Native, Flutter) unsigned first, then signed `.ipa`; reports pass/fail per row
- [x] Clean-environment regression: from-scratch WSL setup script/README section reproduces a full build; run it and record results
- [x] Document limitations + maintenance: simulator unavailable, `actool`/`ibtool` status, pinned Xcode SDK version and upgrade procedure, Apple SDK license note

## Notes

- Query surface: `-list -json` and `-showBuildSettings -json` added
  (xcodebuild-shaped JSON); `-showdestinations` added (generic
  per-SDK destinations from the SDK manager — no devices/simulators
  exist on Linux; duplicates deduped); `-showsdks`, text `-list` /
  `-showBuildSettings`, `xcrun --show-sdk-path` (separate xcrun tool,
  already working), and shim `codesign --verify` verified.
- Exit codes verified: 64 for unknown arguments (usage), 65 for
  build/action failures, 66 for missing project/archive inputs.
- Acceptance matrix: `scripts/acceptance.sh` (unsigned build ->
  archive -> signed export with a generated test certificate +
  per-app provisioning profile -> `codesign --verify --deep` on the
  extracted .ipa, plus per-sample content checks). `--clean` wipes
  DerivedData per sample.
- Clean-environment regression (2026-12-11, `acceptance.sh --clean`,
  DerivedData wiped per sample): **all five samples PASS every
  stage** — helloswift, helloobjc, capacitor (+capacitor.config.json),
  flutter (+flutter_assets/kernel_blob.bin), reactnative
  (+main.jsbundle): unsigned-build, archive, export, signed-verify.
  Setup steps reproducible from `docs/WSL-SETUP.md`.
- Docs: `docs/WSL-SETUP.md` (from-scratch setup),
  `docs/MAINTENANCE.md` (limitations: no simulator, actool/ibtool
  placeholder status, thin-only codesign, no SPM, Flutter
  Debug-only/gen_snapshot; pinned versions incl. Xcode 27.3 RC
  SHA-256; upgrade procedure; Apple SDK license note).
- Post-release regression fix (shim): one-shot stdin links such as
  Expo's `xcrun --sdk macosx clang -x c - -dynamiclib` during
  `pod install` failed three ways — `-` (stdin) not recognized as a
  source, no default `-arch` in link translation, and
  `triple_platform` emitting malformed platform `macos15.0`. Fixed in
  the Rust shim (stdin sources compiled with inherited stdin, arm64 +
  sysroot/SDKROOT-derived platform defaults, version-suffix
  stripping), plus Rust unit tests (7 passing). All report repro
  variants now produce valid Mach-O dylibs; acceptance `--clean` and
  ctest stay green. Note: `xcrun --show-sdk-path` prints the
  canonicalized SDK path (devdir `Platforms` is a symlink to the
  extracted tree) rather than the literal `$DEVELOPER_DIR` prefix —
  cosmetic, no functional impact found.
- plist "unhandled key" noise fixed properly (option A): xcsdk now
  parses the Xcode 27.3 keys it previously warned about and stores
  them — Platform `FamilyDisplayName`/`FamilyPlatforms`, Target
  `SupportedTargets` (per-target setting levels), `VersionMap`,
  `DebuggerOptions`, `DefaultVariant`, `Variants` (name + build
  settings level), Product `BuildID`/`iOSSupportVersion`, each with
  a public getter. `xcrun --show-sdk-path` and `xcodebuild
  -showsdks` go from 105 warning lines to 0; acceptance and ctest
  stay green. Users saw these during `pod install` (Expo/RN) because
  Podfile scripts invoke `xcodebuild`/`xcrun`.
- pbxproj keys learned the same way (objectVersion 54 projects):
  `ShellScriptBuildPhase` `inputFileListPaths`/`outputFileListPaths`
  (now expanded into script inputs/outputs by ScriptResolver,
  including per-line variable expansion) and `alwaysOutOfDate`
  (wired as a phony input so Ninja always reruns the phase);
  `Group.usesTabs`; `FileReference.indentWidth/tabWidth`;
  `Project.minimizedProjectReferenceProxies`/
  `preferredProjectObjectVersion`; object-version warning threshold
  raised to 54. Build logs for current Xcode projects are now
  warning-free for these keys.
- Swift "underlying Objective-C module not found" fixed in
  `SwiftResolver`: the generated unextended module map is now also
  discoverable via `-Xcc -I<TARGET_TEMP_DIR>` search (explicit
  `-fmodule-map-file` caused module redefinition when the importer
  also found the same map via search paths), and the umbrella
  header is copied next to it as an auxiliary file. The shim's
  swift_mode additionally exposes `<swift/bridging>` from the
  extracted toolchain to the Clang importer and skips registering
  the to-be-compiled module itself.
- Minimal SwiftPM support in the driver (`SPMBuildAction`): when
  invoked from a package directory (no project/workspace), xcbuild
  runs `swift-package describe` + `dump-package` and builds the
  scheme's library product directly with the devdir clang/swiftc
  shims — Swift and Clang targets, generated modulemaps for Clang
  deps (with `requires cplusplus`), framework layout matching
  Xcode's SPM output (`PackageFrameworks/`, `.swiftmodule`,
  `GeneratedModuleMaps-<platform>/`). This unblocks pod script
  phases that build XCFrameworks via a nested xcodebuild (e.g.
  ExpoModulesJSI's build-xcframework.sh). Known narrowness: single
  main Swift target, no external/binary/executable packages deps;
  Swift targets that hit the C++-interop library-evolution
  limitation retry once without `-enable-library-evolution`.
- ditto symlink handling fixed in the shim: symlinks inside the
  copied tree are re-relativized to the destination, symlinks
  pointing outside are dereferenced (CocoaPods compatibility-header
  scripts copy the relative symlinks under Pods/Headers/Public and
  append to them). Covered by Rust unit tests (10 passing).
- Shim: Xcode's `-enforce-exclusivity=runtime` (the spec default; also
  `full`/`on`/`compile-time`/`off`) is normalized to `none` before
  invoking Linux swiftc, which accepts only `none`. Without it every
  Swift compile failed with `unsupported argument 'runtime' to option
  '-enforce-exclusivity='`. Covered by a Rust unit test
  (`cargo test` 32/32).

## Post-release follow-ups: real Expo project (ppsm)

Building a real Expo SDK 58 / React Native project (not just the pinned
fixtures) exposed gaps the acceptance matrix did not cover. Progress
below is honest about what is verified vs still open; the overall
100% figure previously shown here did not include this work.

- [x] Swift 6 flat swiftmodule layout in the SPM driver:
  `<Module>.swiftmodule/<triple>.swiftmodule` (per-triple files directly
  under the bundle), not `<triple>/` subdirectories — the Linux importer
  only finds the flat layout via `-F` frameworks.
- [x] SPM library-evolution retry strips upcoming/experimental feature
  flags correctly (unquoted flag + quoted value surgery), so the
  retried module imports in consumers that do not enable them.
- [x] SPM driver ships consumer modulemaps inside the framework
  `Headers/`: external maps referenced from Swift flags (e.g. Expo's
  generated `jsi` map, renamed after its module) and public-only
  Clang-target maps (`include/Public/` headers only, e.g.
  `ExpoModulesJSI_Cxx`), matching SwiftPM's public-header modulemap.
- [x] `SwiftResolver` forwards `OTHER_SWIFT_FLAGS` (quote-aware) and,
  when `CLANG_CXX_LANGUAGE_STANDARD` is set, adds formal C++
  interoperability (`-cxx-interoperability-mode=default`) plus
  `-Xcc -std=<standard>`, mirroring Xcode.
- [x] Shim importer adaptations: textual-include farm for `-F`
  frameworks (symlinked Headers dirs via `-Xcc -I`, fixes cross-importer
  textual-header duplication), registration of framework
  `Headers/*.modulemap` files with derived `-I` prepends, and a shadow
  copy of `ExpoFabricViewObjC.h` guarded by
  `#if defined(__cplusplus) && !defined(__swift__)` (the importer
  defines `__swift__`; the Linux C++ importer otherwise picks the
  `RCTViewComponentView` superclass branch where Xcode's ObjC importer
  picks `UIView`).
- [x] Linux Swift macro plugins: build `ExpoModulesMacros` from source
  with the host Swift toolchain and rewrite Mach-O
  `-load-plugin-executable` references to it in the shim; add a
  `SwiftUIMacros` `@State` stub plugin (`tools/swiftui-macro-stub`)
  loaded via `-load-plugin-executable`/`-plugin-path` (the real plugin
  is a Mach-O dylib that cannot run on Linux).
- [x] `install.sh` preserves `macro-plugins/` across reinstalls (the
  prefix wipe previously deleted locally built Linux macro plugins).
- [x] Incremental builds in the `SimpleExecutor`: an invocation whose
  outputs are all newer than its inputs *and* whose recorded command
  signature (tool, arguments, environment) matches is skipped, so a
  rebuild only redoes what changed. Auxiliary files (module maps,
  xcconfigs) are only rewritten when their contents change — rewriting
  them unconditionally bumped their mtime and invalidated everything
  downstream. `XCBUILD_INCREMENTAL=0` restores the old always-run
  behavior, `XCBUILD_INCREMENTAL_DEBUG=1` logs skips. Covered by three
  new unit tests (signature stability, signature persistence,
  skip/re-run on command/output/input changes); `ctest` 55/55.
- [x] Remove the bundled `ThirdParty` git submodules (bundled
  googletest 1.8 + linenoise). `CMakeLists.txt` now uses the system
  Google Test (`find_package(GTest)`, C++17 for test targets only),
  falls back to a vendored copy if present, and skips the unit tests
  with a notice when neither exists; `install.sh` passes
  `-DBUILD_TESTING=OFF` and no longer initializes submodules
  (nothing links Google Test at runtime). `linenoise` was only a
  line-editing nicety for `PlistBuddy`, which `install.sh` never
  installs — removed from the source and its CMake block. Verified:
  configure/build/`ctest` 55/55 with `ThirdParty/` moved away.
- [x] Build settings: `Setting::Parse` mis-parsed xcconfig values that
  contain a `[` — it treated *any* bracket on the line as the start of a
  condition, so a value like CocoaPods' `-DFEATURE_FLAGS="[A:false][B:true]"`
  truncated the name and silently dropped the flags in the middle.
  react-native-worklets hit this (`-DWORKLETS_VERSION` lost ⇒
  `use of undeclared identifier 'WORKLETS_VERSION_STRING'`). Now only an
  `=` outside a `[...]` group separates name from value, conditions are
  parsed from the name only, and brackets in the value are literal text.
  New test `Setting.ParseBracketsInValue`.
- [x] Header maps: the project-headers map (`-project-headers.hmap`, passed
  as `-iquote` and therefore searched *before* the `-I` maps) was keyed by
  flat basenames for every header the project references. In
  `Pods.xcodeproj` — which references every pod's sources — two pods can
  ship a header with the same name, and `HeaderMap::add` is first-wins, so
  a foreign copy shadowed the target's own header: `SDWebImage`'s
  `UIImage+Transform.m` picked `SDWebImageWebPCoder`'s
  `Private/SDInternalMacros.h` (which lacks `SD_LOG`). Keys are now the
  path relative to `SRCROOT` (as Xcode does), with a flat entry only for
  names unique within the project.
- [x] Shim `shasum`: build scripts use it for content hashes
  (`ExpoModulesJSI`'s `build-xcframework.sh` keys its cache on
  `shasum -a 256`). Implemented SHA-1/224/256/384/512 with `-a <alg>`,
  `-b`/`-t`/`-p` accepted, files or stdin, Perl-compatible output; wired
  into `assemble-devdir.sh` and covered by tests against the coreutils
  digests.
- [x] Shim devdir exposes `xcodebuild`/`xcrun` in `usr/bin` so script
  phases that shell out to them (nested SwiftPM builds, e.g.
  ExpoModulesJSI) run this xcbuild instead of a binary later on `PATH` —
  under WSL interop a Windows `xcodebuild` is reachable through the
  inherited Windows `PATH` and failed with `couldn't create build system`.
- [x] Library pods: headers in the Headers build phase are now copied into
  `$(TARGET_BUILD_DIR)` when the product is a non-wrapper library with
  `DEFINES_MODULE=YES` (`HeadersResolver`). CocoaPods' per-pod script
  `ditto`s the module map and umbrella header there and the umbrella
  imports its headers by bare name, so the importer needs them next to it
  (Xcode installs a library's headers in the product directory for the
  same reason). CocoaPods marks such headers `Project`, not `Public`, so
  nothing had been copied: `import NitroImage` failed with
  `'PixelFormat.hpp' file not found`.
- [x] Shim: emulate macOS's Clang importer for ObjC classes a module only
  forward-declares. Linux `swiftc` imports `@class Foo;` as an opaque type
  and silently drops the ObjC methods using `Foo *` (initializers
  included), while macOS maps the type to `AnyObject`. Expo SDK's
  `EXReactRootViewFactory.h` depends on that (`@class EXReactDelegate;`
  where `EXReactDelegate` is only the `@objc` name of a Swift class in
  another pod), surfacing as `incorrect argument labels in call (...
  expected 'turboModuleDelegate:hostDelegate:configuration:')` in
  `ExpoReactNativeFactory.swift`. The shim now rewrites those pointers to
  `id` in header copies and installs a VFS overlay for the Clang importer
  only (ObjC compiles and the ABI are untouched). Only classes that a
  `*-Swift.h` on the include path declares with `SWIFT_CLASS` are rewritten,
  so a class that merely lives in a header the scan did not read (RN's
  `RCTDevMenuConfiguration`) keeps its real type.
- [x] Shim: `@import` in generated Swift headers. ObjC++ units that include a
  pod's `<Module>-Swift.h` failed with `module 'CoreFoundation' not found`:
  the generated header imports its frameworks with `@import`, while the shim
  disables implicit module maps for C++-family units (textual inclusion is
  what those units need to avoid duplicate-header module breakage). The shim
  now indexes the SDK's module maps once (frameworks under
  `System/Library/Frameworks/*/Modules`, SDK modules such as `ObjectiveC`
  and `Dispatch` under `usr/include`) and registers the ones the Swift
  headers on the include path import, so `@import` resolves without
  re-enabling implicit module maps. The index is cached per SDK.
- [x] Install the generated Swift compatibility header into
  `DERIVED_FILE_DIR` regardless of `SWIFT_INSTALL_OBJC_HEADER`
  (`SourcesResolver`): CocoaPods' per-pod script phases `ditto` it from
  there into `BUILT_PRODUCTS_DIR/Swift Compatibility Header/`, so pods
  that set the flag to `NO` (e.g. `NitroImage`) left the installed
  modulemap pointing at a missing header. Verified by the green `ppsm`
  build (NitroImage included).
- [x] Second compatibility patch: `expo-file-system`'s
  `FileSystemHelpers.swift` named `EXFileSystemPermissionFlags` directly, which
  Swift's ClangImporter reports as `ambiguous for type lookup` (the type is
  visible from two module contexts); the patch uses a module-qualified alias.
  Verified by replaying the failing `CompileSwiftSources`: `exit=0 errors=0`.
- [x] Per-file `COMPILER_FLAGS` are expanded like every other build setting
  (`ClangResolver`), and `$(inherited)` — which CocoaPods writes on every pod
  source as `COMPILER_FLAGS = "$(inherited)"` — is dropped. They used to be
  passed verbatim, so clang received `$(inherited)` as an input path:
  `no such file or directory: '$(inherited)'`.
- [x] `scripts/apply-patches.sh` also repairs dependency layouts a stale
  `Pods.xcodeproj` still references: `expo-updates` keeps `bspatch.c` under
  `vendor/bspatch` while the generated project compiles
  `ios/EXUpdates/BSPatch/bspatch.c`, so the script restores the symlink the
  podspec expects (documented in `patches/README.md`).
- [x] Build settings: define `BUNDLE_FORMAT` (default `shallow`) in the
  standard build-settings spec. iOS projects rely on it (Xcode sets it per
  platform) and script phases such as expo-updates'
  `create-updates-resources-ios.sh` abort with `Unsupported bundle format:`
  when it is missing.
- [x] Shim: C++ consumers of generated Swift headers. Pods that use C++
  interop (`ExpoModulesCore`) emit a `*-Swift.h` whose C++ thunk section
  references `_impl` types declared later in the same section, so an ObjC++
  unit that includes it failed with `incomplete result type
  'OptimizedAsyncFunctionDefinition'` (and `EXAppContext` forward-declaration
  errors if the header was emptied wholesale). `clang_mode` now retries a
  failed compile with a VFS overlay that first *sanitizes* the blamed
  `*-Swift.h` (drops the C++ section, keeps the ObjC declarations) and only
  falls back to emptying it if that is not enough. The replay of the failing
  `ExpoReactNativeFactory.mm` compile now succeeds and produces its object.
- [x] Shim: define the Xcode 27 SDK's bounds-safety macros. Pod compiles that
  pull in `<copyfile.h>`/`<removefile.h>` failed with `a type specifier is
  required for all declarations` at `__ptrcheck_abi_assume_single()`: clang 21
  has no pointer-check support, and while building the `Darwin` module the SDK's
  `sys/cdefs.h` fallback branch did not provide the macros. The shim now passes
  `-D__ptrcheck_abi_assume_single()=`, `-D__ptrcheck_abi_assume_unsafe_indexable()=`,
  `-D__ptrcheck_unavailable=` and `-D__ptrcheck_unavailable_r(REPLACEMENT)=`
  (empty expansions, exactly as the SDK does for compilers without ptrcheck)
  to clang and to the Swift importer; `cargo test` 30/30.
- [x] Real Expo/RN app (`ppsm`) launches on a physical iPhone (iOS 27,
  via LiveContainer) on 18/12. The last startup crash was the Swift 6
  dynamic actor-isolation check aborting in `ExpoModulesCore`'s
  `ModuleDefinition.build`; the shim now passes
  `-disable-dynamic-actor-isolation` (and `-disable-actor-data-race-checks`)
  for `-language-mode 6` compiles, which removes the emitted
  `_checkExpectedExecutor` calls.
- [x] Invocation graph cycle in the app target: `SortInvocations` failed with `cycle detected building
  invocation graph` for `PhongPhu`. The wrapper `touch` invocation depends on
  every output inside the bundle — including the Copy Pods Resources and Embed
  Frameworks script phases that run after it in phase order — while the
  priority barrier made those phases depend back on the touch. Fixes:
  phase-ordering edges are now skipped when explicit file dependencies already
  contradict them, and the target-level priority bump in `PhaseInvocations`
  now mutates the real invocations (`auto &` instead of a copy). Verified:
  the app build no longer reports a cycle and proceeds past graph sorting.
- [x] Shim link: `ld64.lld` (distro 23.1.5 and 22.1.8 alike) crashes in
  `ObjCMethListSection::setUp` on the relative ObjC method lists clang 21
  emits for the Xcode 27 SDK. Link translation now appends
  `-no_objc_relative_method_lists`, which makes the linker emit the absolute
  method-list form libobjc also accepts; the app link then proceeds past the
  crash to symbol resolution. `XCBUILD_LD64` overrides the linker binary.
- [x] Tree repair: point `HERMES_CLI_PATH` at the Linux hermesc.
  CocoaPods writes the macOS binary path into the Pods xcconfigs, which
  override the process environment, so the bundle phase died with `cannot
  execute binary file` on the Mach-O `hermesc`. `apply-patches.sh` rewrites
  the xcconfig value to the statically linked `linux64-bin/hermesc` the
  `hermes-compiler` package ships; verified by compiling the Metro bundle to
  a 16 MB `.hbc`.
- [x] Fourth compatibility patch: `expo-updates-bspatch-extern-c.patch` adds
  the missing `extern "C"` guards to `EXUpdatesBSPatch.h`; without them the
  Swift C++-interop import mangles `EXUpdatesApplyBSDiffPatch` as C++ and the
  app link fails with an undefined symbol. Verified: the rebuilt archive
  exports the C symbol and the app target links.
- [x] Third compatibility patch: `expo-modules-autolinking-linux-scan.patch`
  removes the `process.platform !== 'darwin'` early return in
  `scanNativeModulesAsync` — the scanner binary ships per platform (Linux ELF
  included), so the guard made every build fail with `Scanning for @ExpoModule
  classes didn't complete` for packages that do not declare their modules in
  `expo-module.config.json`. Verified: `generate-modules-provider` now exits 0.
- [x] Shim `plutil`: `-convert json -o -` wrote the JSON to a file literally
  named `-` instead of stdout (the `Some(p)` output arm treated `-` as a path).
  Expo's autolinking (`expo-configure-project.sh`) spawns exactly that form on
  the entitlements plist, so it failed with `Unexpected end of JSON input`.
  `-o -` now writes to stdout; verified on
  `PhongPhu.entitlements` → `{"aps-environment":"development"}` and the
  configure-project script now exits 0.
- [x] Linux compatibility patches: added `patches/` and
  `scripts/apply-patches.sh <project-root>` (idempotent, loud on failure) for
  third-party sources the pinned toolchain cannot compile unmodified. First
  patch: `expo-notifications-unsendable-handler.patch` bridges the delegate
  completion handler that the Linux Clang importer types as `@Sendable (Int)
  -> Void` (because `ExpoModulesCore`'s Swift 6 module is imported from a
  Swift 5 target). Verified by replaying the failing `CompileSwiftSources`
  command with the patch applied: `exit=0 errors=0`.
- [x] Resolved: `expo-notifications` (Swift) failed with
  `cannot convert '(UNNotificationPresentationOptions) -> Void' to
  '@Sendable (Int) -> Void'` in `NotificationCenterManager.swift`. Minimal
  reproduction: a file that does `import ExpoModulesCore` then
  `import UserNotifications` imports the delegate's completion handler as
  `Int`, while `import UIKit`/`Foundation` keep the option set. Ruled out:
  flag order, `-import-underlying-module`, the forward-class shadow, pod
  module maps/overlays, the Clang module cache, `-language-mode 5/6`, the
  framework-header farm, and the pod headers' own UserNotifications import.
  Additional attempts, all still failing: rebuilding the
  `ExpoModulesCore.swiftmodule` in Swift 5, compiling the consumer in Swift 6
  (fixes the type but exposes 13 strict-concurrency errors in upstream code),
  `-Xcc -fno-implicit-module-maps` plus explicit SDK module-map registration
  (needs the whole SDK map graph and then hits `NSObject` redefinitions),
  removing the `.Swift` submodule from the pod module map, and clearing the
  Clang module cache. Alternative toolchains were also tried by running the
  saved `CompileSwiftSources` probe through the shim with `SWIFT_BIN`:
  Swift 6.4.3 and 6.4.4 both import the handler as `Int`, and Swift 6.3 cannot
  build the pinned Xcode 27.3 SDK (`Swift.swiftinterface` uses `~Copyable`
  syntax it rejects), so no Linux Swift release fixes it. The remaining options
  are patching the dependency or excluding the pod from the gate.
  Resolved by patching the dependency (see the patches item above): the
  handler is bridged back to the option set and the app target now builds.
- [x] Build the real project from an ext4 copy (`/root/ppsm`) instead of
  `/mnt/c` (all Gate 3/4 runs build from `/root/ppsm` on ext4).
- [x] Verify single-target build end-to-end (`expo-dev-menu-interface`,
  i.e. `ExpoModulesCore` Swift compile) — superseded by the full app target
  build: `-target PhongPhu` reached `BUILD SUCCEEDED` on 15/12, which
  includes the `ExpoModulesCore` Swift compile and link.
- [x] Full unsigned build of the real `ppsm` Expo project passes
  (`test_build_unsigned.sh`): `BUILD SUCCEEDED` / `ARCHIVE SUCCEEDED`,
  producing `build/PhongPhu-unsigned.ipa` (53 MB, 293 files).
- [x] Commit and push the accumulated post-release batch (held until
  the `ppsm` build passes — condition met 15/12: app target + archive +
  unsigned IPA all green, acceptance 5/5, `ctest` 55/55).
- [x] Re-run acceptance + `ctest` after all post-release fixes: `ctest`
  55/55 passed; `scripts/acceptance.sh --clean` (as user `builder`) passes
  every stage for all five samples (helloswift, helloobjc, capacitor,
  reactnative, flutter), including signed export + verify.
- [x] Investigate Expo `@ExpoModule` scan-incomplete warning: root cause was
  autolinking's macOS-only scan guard, not the project location (see the
  linux-scan patch above).
- [x] Full `ppsm` build passes unattended through the default Ninja
  executor: `BuildAction` applies the compatibility patches automatically,
  duplicate-output rules and phase cycles are handled in `NinjaExecutor`
  and `PhaseInvocations`, CocoaPods compatibility-header scripts depend on
  `DerivedSources/<Module>-Swift.h`, and the shim's C++-interop retry keeps
  ObjC protocols (sanitized headers instead of empty ones) while
  `XCBUILD_NINJA_JOBS` bounds parallelism. Built `PhongPhu.app` (72.9 MB
  executable, 16.3 MB `main.jsbundle`); `ctest` 55/55 and shim `cargo test`
  31/31. The shim wraps clang with ccache (`CCACHE_DEPEND=1`,
  sloppiness `modules`, content-hashed VFS overlays), verified with a
  miss-then-direct-hit compile test.
- [x] Verified on real projects across stacks on WSL: Flutter (Debug, and
  Profile/AOT with a locally built arm64 gen_snapshot), bare React Native
  (Release/Hermes), Capacitor, Lynx engine, and plain Swift/Objective-C apps
  on an iPhone. Fixed what they exposed: product references resolved per
  producing target, xcconfig paths mixing symlinks with `..`, conditional
  build settings (`[sdk=...]`, `[arch=...]`) in project files and xcspec
  conditions, `@rpath` install names for frameworks, module map umbrella and
  Swift submodule handling, `BuiltInBuildRules.plist` flattening.
- [x] Ship macro plugins reproducibly: `scripts/build-macro-plugins.sh`
  builds `SwiftUIMacros` (from `tools/swiftui-macro-stub`) and
  `ExpoModulesMacros` (from a given Expo Swift package),
  `scripts/package-release.sh --macro-plugins <dir>` puts them in the
  release tarball under `macro-plugins/`, and `install.sh` keeps an
  existing directory across reinstalls. Verified: the tarball contains
  `macro-plugins/SwiftUIMacros` and `macro-plugins/ExpoModulesMacros`.
- [x] Widen SPM driver narrowness: multiple Swift targets, static
  Swift library products, external/binary package dependencies. The
  engine (now `pbxbuild::SwiftPackage`, shared with project builds)
  loads the whole package graph (`swift package resolve` into a scratch
  directory for remote dependencies, checkouts matched by identity;
  local path packages loaded directly), compiles every Swift target in
  a product's closure (module + whole-module object, library-evolution
  retry kept), archives static products, links dynamic ones (framework
  carrying every dependency module under `Modules/`), and links
  XCFramework binary targets (iOS slice: framework or static library +
  headers + modulemap). `PBXProject.packageReferences`,
  `PBXNativeTarget.packageProductDependencies` and
  `PBXBuildFile.productRef` are parsed (new `test_pbxproj_Project`),
  and a target's package products are built when its environment is
  created, injecting `FRAMEWORK_SEARCH_PATHS`, `SWIFT_INCLUDE_PATHS`,
  `HEADER_SEARCH_PATHS`, module-map registrations in
  `OTHER_SWIFT_FLAGS` and `OTHER_LDFLAGS`. Fixtures: `SPMHello`,
  `SPMChain` (local package, two Swift targets, Clang target, static
  product) and `CapacitorSPM` (App.xcodeproj -> CapApp-SPM ->
  Capacitor, added to `acceptance.sh`). Verified: all fixtures build,
  acceptance `capacitorspm` passes unsigned/archive/export/verify, a
  `file://` git dependency resolves and builds, an XCFramework binary
  target links, `ctest` 56/56.
- [x] Complete the Swift compiler spec beyond `OTHER_SWIFT_FLAGS` and
  C++ interop: mapped `SWIFT_ACTIVE_COMPILATION_CONDITIONS`, `ENABLE_TESTABILITY`,
  `SWIFT_TREAT_WARNINGS_AS_ERRORS`, `GCC_TREAT_WARNINGS_AS_ERRORS`,
  `SWIFT_SUPPRESS_WARNINGS`, `SWIFT_ENFORCE_EXCLUSIVE_ACCESS`,
  `SWIFT_SANITIZE`, `SWIFT_COMPILATION_MODE` and `DEBUG_INFORMATION_FORMAT`,
  and taught `CommandLineArgs` dictionary mappings to accept single strings
  (`"value" = "-flag"`), which `SWIFT_OPTIMIZATION_LEVEL` also needs.
  Verified: `-generate` with overrides emits `-DFOO -DBAR -enable-testing
  -warnings-as-errors -suppress-warnings -enable-batch-mode -g`.
