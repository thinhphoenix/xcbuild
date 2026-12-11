# Phase 4: Swift Native

Progress: ░░░░░░░░░░░░░░ 0% (0/5)

Goal: Swift/SwiftUI projects build unsigned on Linux. Gated on the Phase 1 S3 spike result; highest-risk phase.

- [ ] Expand the Swift spec (`Specifications/Compiler/com.apple.xcode.tools.swift.compiler.xcspec`, currently a stub): module name, emit-module, emit-objc-header, `-j`, whole-module options
- [ ] Rust `swiftc` wrapper: map `-target`/`-sdk`/`-resource-dir` onto the extracted SDK Swift libraries; work around the per-file link issue (`...vpfi`) with a whole-module fallback flag/env
- [ ] Embed SwiftSupport libraries into the built `.app` for the MVP sample
- [ ] Build unsigned Swift/SwiftUI sample `.app`; verify Mach-O arm64 and generated module interfaces
- [ ] Document Swift limitations (pinned Swift toolchain version, known linker issues, spike outcome)
