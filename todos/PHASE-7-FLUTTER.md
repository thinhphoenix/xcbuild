# Phase 7: Flutter

Progress: ██████████████ 100% (4/4)

Goal: a pinned Flutter sample builds (unsigned) on Linux despite the Flutter tool's macOS gate. Hardest framework phase.

- [x] Pin a Flutter sample (fixed version) as a test fixture
- [x] Find and document a non-macOS path to produce `ios/Runner.xcworkspace` (bypass the Flutter tool macOS gate)
- [x] Link the Flutter engine XCFramework and Dart AOT snapshot steps through the shims; document workarounds
- [x] Build the Flutter sample as an unsigned `.app`; verify Mach-O binary and `flutter_assets` are embedded

## Notes

- Fixture: `tests/fixtures/FlutterHello/` (generate.sh + README;
  generated app gitignored). Pins: **Flutter 3.50.3 stable**
  (Dart 3.14.3), official Linux tarball (sha256 verified against the
  releases index), installed under the builder user's home in WSL.
- macOS gate bypass: on Linux the `flutter build ios` subcommand is
  not registered at all, but `flutter create --platforms=ios` works
  and generates `ios/Runner.xcworkspace`. Build that workspace
  directly with xcbuild; the project's script phases run
  `xcode_backend.sh`, whose Dart assemble steps (kernel snapshot via
  the frontend server) run on Linux for Debug.
- Template gotchas handled in generate.sh: SwiftPM disabled
  (`flutter config --no-enable-swift-package-manager`; xcbuild has no
  SPM support), the SDK's own CocoaPods `Podfile-ios` template copied
  in (3.50's create no longer emits a Podfile), `flutter precache
  --ios` first (podhelper post_install requires the engine
  `Flutter.xcframework` in the SDK cache), and the Pods xcconfig
  `#include` lines appended to `Flutter/Debug.xcconfig` /
  `Release.xcconfig`.
- xcbuild fix required: `pbxsetting::XC::Config::ParseDirective` had
  an inverted `#include` condition — any xcconfig containing an
  `#include` directive failed to load entirely (silently dropping
  e.g. `FLUTTER_ROOT` / `PODS_ROOT`). Fixed, plus `#include?`
  (optional) support and ancestor-directory fallback for relative
  include paths (Xcode resolves `Pods/...` from a config in
  `ios/Flutter/`). ctest still 55/55; RN/Capacitor re-verified.
- Shim additions required: one-shot clang invocations (compile+link
  in one command, as the Flutter tool issues for its App stub) are
  compiled to temp objects then linked; `plutil` gained
  `-insert`/`-replace`/`-remove` keypath editing with `-json` values
  (Flutter inserts `NSBonjourServices` into the app Info.plist) and
  `-convert json`; `codesign` gained an env-gated placeholder mode
  (`XCBUILD_CODESIGN_PLACEHOLDER=1`, loud warning, Phase 8 does real
  signing) because xcode_backend ad-hoc signs Flutter.framework.
- Verified bundle: `Runner.app/Runner` Mach-O arm64, embedded
  `Frameworks/Flutter.framework` (engine XCFramework linked through
  ld64.lld) and `App.framework` (Mach-O arm64 dylib) containing
  `flutter_assets` with `kernel_blob.bin`, VM/isolate snapshot data,
  fonts and shaders; SwiftSupport dylibs; processed Info.plist.
- Limitation: Debug only. Profile/Release AOT snapshots need
  `gen_snapshot_arm64`, a Mach-O universal binary that cannot run on
  Linux (documented in the fixture README).
