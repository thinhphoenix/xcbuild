# Phase 4: Swift Native

Progress: ██████████████ 100% (5/5)

Goal: Swift/SwiftUI projects build unsigned on Linux. Gated on the Phase 1 S3 spike result; highest-risk phase.

- [x] Expand the Swift spec (`Specifications/Compiler/com.apple.xcode.tools.swift.compiler.xcspec`, currently a stub): module name, emit-module, emit-objc-header, `-j`, whole-module options
- [x] Rust `swiftc` wrapper: map `-target`/`-sdk`/`-resource-dir` onto the extracted SDK Swift libraries; work around the per-file link issue (`...vpfi`) with a whole-module fallback flag/env
- [x] Embed SwiftSupport libraries into the built `.app` for the MVP sample
- [x] Build unsigned Swift/SwiftUI sample `.app`; verify Mach-O arm64 and generated module interfaces
- [x] Document Swift limitations (pinned Swift toolchain version, known linker issues, spike outcome)

## Notes

- **Errata to Phase 1 S3:** the "Swift 6.4 Linux does not exist"
  conclusion was wrong — it probed only the unpatched `swift-6.4-RELEASE`
  URLs. `swift-6.4.4-RELEASE-ubuntu24.04.tar.gz` exists on
  download.swift.org and matches the Xcode 27.3 SDK's Apple Swift 6.4.4.
  No re-pin to Xcode 26.x is needed (keeps the 27.3 pin).
- **SwiftShims fix (the real blocker):** Linux swiftc only resolves the
  SDK's `SwiftShims` clang module when its resource dir points at the
  extracted Xcode toolchain: `-resource-dir <DEVELOPER_DIR>/Toolchains/
  XcodeDefault.xctoolchain/usr/lib/swift` (same mechanism as xtool's
  `swiftResourcesPath` / `SWIFT_RESOURCE_DIR` platform patch, and
  diagnostics doctor's overlay merge). The shim's `swiftc` mode derives
  this path by walking ancestors of the `-sdk` argument.
- Spec: added `SWIFT_VERSION` option (`-swift-version`, normalized by
  the shim to `-language-mode X` for X.0 values, which swiftc 6.4
  requires). SwiftResolver already generates emit-module /
  emit-objc-header / output-file-map / parseable-output invocations
  correctly from the existing spec options.
- Whole-module fallback: `XCBUILD_SWIFT_WHOLE_MODULE=all` env makes the
  shim append `-whole-module-optimization`. It was NOT needed for the
  fixture (two-file program with a defaulted property in another file
  linked fine per-file), but keep it for projects that hit `...vpfi`.
- SwiftSupport embed: spec command changed from the unregistered
  `builtin-swiftStdLibTool` to external `swift-stdlib-tool`, implemented
  in the Rust shim: scans executable/scan-folders for `libswift*.dylib`
  load commands, copies real dylibs from the toolchain's
  `usr/lib/swift-5.5|5.0/<platform>` dirs into Frameworks (+ resource
  libraries). Limitations: no install-name rewriting to `@rpath`
  (load commands stay `/usr/lib/swift/...`, satisfied by the dyld cache
  on modern iOS), and libs with no standalone file in those dirs
  (StringProcessing, System, Observation, XPC, UniformTypeIdentifiers,
  Spatial, OSLog, RemoteMirror resource) are skipped with a warning.
- DittoResolver hardcoded `/usr/bin/ditto`; now resolves `ditto` via
  executable search paths and the shim implements copy mode
  (`-rsrc src dst`, recursive, symlink-preserving).
- Link: objects carry `LC_LINKER_OPTION` autolink entries that
  ld64.lld ignores; the shim's link translation now scans input
  objects, expands autolink groups (deduped per group), adds
  `-L<sysroot>/usr/lib/swift` + toolchain `<platform>` swift dir,
  `-F` for Private/SubFrameworks, and drops framework autolinks with
  no stub anywhere (dyld-cache-only umbrellas like UIUtilities).
- Verified: `tests/fixtures/HelloSwift` (AppDelegate.swift @main UIKit +
  Model.swift) builds unsigned via xcbuild -> **BUILD SUCCEEDED**;
  `App.app/App` is Mach-O arm64, `Frameworks/` contains 15 copied
  SwiftSupport dylibs, Info.plist processed. Swift toolchain binary:
  `~/swift-6.4.4-RELEASE-ubuntu24.04` in WSL (builder home), resolved
  by the shim via `$SWIFT_BIN`, that well-known path, then PATH.
  Pinned pairing: **Xcode 27.3 (Swift 6.4.4) <-> swift-6.4.4 Linux**.
