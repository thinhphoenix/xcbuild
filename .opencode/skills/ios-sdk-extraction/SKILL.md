---
name: iOS SDK Extraction
description: Use when obtaining, pinning, extracting, or laying out Apple SDKs from an Xcode .xip on Linux — DEVELOPER_DIR layout, Platforms/*.platform, .sdk structure, ToolchainInfo.plist, XCSDK_CONFIGURATION_PATH registration, and -showsdks verification.
---

# iOS SDK Extraction

Get Apple SDK contents extracted on Linux and arranged as a fabricated
`DEVELOPER_DIR` that `xcsdk` (`Libraries/xcsdk/`) can load. Relevant
TODO phases: `todos/PHASE-1-SPIKE.md` (S1 spike), `todos/PHASE-2-FOUNDATION.md`.

## Rules

- The user self-downloads the `.xip` with their Apple ID. Never handle
  Apple credentials and never fetch credential-gated downloads yourself.
- Pin exactly one Xcode version per setup; record version + checksum in
  the phase file. Extracted SDKs are under Apple's Xcode license
  (personal/research use): never commit the `.xip`, SDKs, or extracted
  platforms to git.
- Mach-O toolchain binaries from Xcode cannot run on Linux. From the
  extraction you need: SDK headers, `.tbd` stubs, module interfaces,
  plists (`Info.plist`, `SDKSettings.plist`, `ToolchainInfo.plist`) —
  the consumable metadata, not the binaries.

## Workflow

1. Spike (Python/shell OK): unpack the `.xip` on Linux (xar/cpio-based)
   and locate `iPhoneOS.platform`, `iPhoneSimulator.platform`,
   `MacOSX.platform` under `Xcode.app/Contents/Developer/Platforms/`.
   Note exact commands; `xip --expand` and PlistBuddy are macOS-only.
2. Production extractor (Rust, Phase 2): extract only the needed
   platform/toolchain metadata into the pinned layout:
   `<DEVELOPER_DIR>/Platforms/*.platform/Developer/SDKs/*.sdk` and
   `<DEVELOPER_DIR>/Toolchains/*.xctoolchain/` (with `ToolchainInfo.plist`).
3. Register the tree either by exporting `DEVELOPER_DIR`, or via
   `XCSDK_CONFIGURATION_PATH` pointing to a plist with
   `ExtraPlatformsPaths` / `ExtraToolchainsPaths`
   (see `Libraries/xcsdk/Sources/Configuration.cpp`).
4. Verify: `xcbuild -showsdks` lists `iphoneos`/`macosx`, and
   `-showBuildSettings` on a sample project returns the expected
   `SDKROOT`. If a platform silently does not appear, check that its
   `Info.plist` parses and SDK dirs end in `.sdk`
   (`Libraries/xcsdk/Sources/SDK/Manager.cpp`, `Platform.cpp`).
5. Tick tasks in the phase file and recalculate progress bars (AGENTS.md
   TODO.md section).
