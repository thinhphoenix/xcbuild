# Phase 6: React Native

Progress: ░░░░░░░░░░░░░░ 0% (0/4)

Goal: a pinned React Native sample builds (unsigned) through the drop-in shims on Linux.

- [ ] Pin a React Native sample (fixed version) as a test fixture; generate the `ios/` workspace
- [ ] Shim the `PATH` tools RN build scripts call (`xcodebuild`/`xcrun`/`codesign`); verify Node/Metro bundling runs on Linux
- [ ] Handle Hermes and prebuilt XCFrameworks linking through the `ld64.lld` path
- [ ] Build the RN sample as an unsigned `.app`; verify the JS bundle and Mach-O binary are present
