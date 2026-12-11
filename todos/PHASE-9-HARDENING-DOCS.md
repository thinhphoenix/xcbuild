# Phase 9: Hardening + Docs

Progress: ██████████████ 100% (4/4)

Goal: Xcode-compatible equivalence proven by the acceptance matrix, reproducible from a clean WSL setup. Out of scope (locked): VS Code extension, `App Store tooling`, MCP servers, on-device debugging, simulator run/test.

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
