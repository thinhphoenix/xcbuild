# ReactNativeHello fixture (Phase 6)

Pinned React Native sample: **react-native 0.89.0**, `@react-native-community/cli` 21.1.2,
react 19.3.0 (from the RN template). The app itself is generated, not committed;
run `./generate.sh` to recreate it (needs node/npm, Ruby + CocoaPods, and
optionally `XCBUILD_BIN_DIR` pointing at a built `xcbuild` tree so its
`xcodebuild`/`xcrun` shims are on PATH for the Podfile evaluation).

Build (unsigned) once generated:

```sh
export DEVELOPER_DIR=<shim-devdir>
xcbuild -workspace ReactNativeHello/ios/ReactNativeHello.xcworkspace \
  -scheme ReactNativeHello -sdk iphoneos -configuration Debug \
  CODE_SIGNING_ALLOWED=NO
```

Known blockers at time of writing (see todos/PHASE-6-REACT-NATIVE.md):
Swift sources (AppDelegate.swift, SceneDelegate.swift, Capacitor-style
Swift in pods) stop at the `swiftc` shim stub — Phase 4 gate: Swift 6.4
Linux toolchain does not exist yet for the Xcode 27.3 SDK pin.
Hermes/React-Core **prebuilt** pods install cleanly (tarball XCFrameworks),
but linking them through `ld64.lld` has not been reached yet.
