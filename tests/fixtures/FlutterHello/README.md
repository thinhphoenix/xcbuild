# FlutterHello fixture (Phase 7)

Pinned Flutter sample: **Flutter 3.50.3 stable** (Dart 3.14.3, engine
from the same release). The app itself is generated, not committed;
run `./generate.sh` to recreate it (needs the pinned Flutter SDK on
PATH, Ruby + CocoaPods, and optionally `XCBUILD_BIN_DIR` pointing at a
built `xcbuild` tree so its `xcodebuild`/`xcrun` shims are on PATH).

Build (unsigned, Debug) once generated:

```sh
export DEVELOPER_DIR=<shim-devdir>
export XCBUILD_IBTOOL_PLACEHOLDER=1 XCBUILD_ACTOOL_PLACEHOLDER=1
xcbuild -workspace FlutterHello/ios/Runner.xcworkspace \
  -scheme Runner -sdk iphoneos -configuration Debug \
  CODE_SIGNING_ALLOWED=NO ARCHS=arm64 XCBUILD_CODESIGN_PLACEHOLDER=1
```

Verified bundle: `Runner.app/Runner` Mach-O arm64, embedded
`Flutter.framework` (engine XCFramework through `ld64.lld`) and
`App.framework` with `flutter_assets` (kernel_blob.bin, VM/isolate
snapshots, fonts, shaders), SwiftSupport dylibs, processed Info.plist
with `NSBonjourServices` inserted by the plutil shim.

Known limitations (see todos/PHASE-7-FLUTTER.md):

- Debug only: Profile/Release AOT snapshots need `gen_snapshot_arm64`,
  which ships as a Mach-O universal binary and cannot run on Linux.
- `XCBUILD_CODESIGN_PLACEHOLDER=1` makes the shim `codesign` a warned
  no-op (the Flutter tool ad-hoc signs Flutter.framework during its
  assemble step); real signing is Phase 8.
- Storyboard/asset-catalog outputs are the env-gated ibtool/actool
  placeholders (blank UI/assets until those tools exist).
