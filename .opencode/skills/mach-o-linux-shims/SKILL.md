---
name: Mach-O Linux Shims
description: Use when implementing or debugging Linux shim tools that stand in for Apple build tools — clang/clang++ wrappers, ld64.lld Mach-O linking, llvm-ar/lipo/dsymutil equivalents, swiftc wrapper, actool/ibtool stubs, and .xcspec ExecPath/flag-translation problems.
---

# Mach-O Linux Shims

Shim directory (e.g. `<DEVELOPER_DIR>/Toolchains/<name>.xctoolchain/usr/bin`)
contains only Linux ELF wrappers written in Rust. Xcode's own Mach-O
`clang`/`swiftc`/`ld` must never sit in these paths: executable lookup is
target -> platform -> toolchain -> manager -> `PATH`, so a Mach-O binary
shadows the Linux one and dies with "Exec format error".

Relevant TODO phases: `todos/PHASE-3-OBJC-C-MVP.md`,
`todos/PHASE-4-SWIFT-NATIVE.md` (swiftc part).

## Workflow

1. **Spike outside xcbuild first.** Directly invoke the Linux tool:
   `clang --target=arm64-apple-ios17.0 -isysroot <iPhoneOS.sdk> -c hello.m`,
   link with `ld64.lld`, verify output with `file` / `llvm-objdump`.
   Only wrap what you have proven works standalone.
2. **clang/clang++ wrapper**: pass through to system clang; ensure the
   Apple target triple is set even when the spec only passes
   `-mios-version-min=` style flags (see `Platform.cpp` flag mapping);
   filter Apple-only flags Linux clang rejects rather than dropping all
   unknown flags blindly.
3. **Linker**: route through the clang driver to `ld64.lld`; handle
   `-filelist` (spec `com.apple.pbx.linkers.ld.xcspec`) explicitly.
4. **Archive/util tools**: `libtool` -> `llvm-ar`,
   `lipo` -> `llvm-lipo`, `dsymutil`/`strip`/`nmedit` -> `llvm-*`.
5. **swiftc wrapper**: the Swift spec
   (`Specifications/Compiler/com.apple.xcode.tools.swift.compiler.xcspec`)
   is a stub — expand options (module-name, emit-module,
   emit-objc-header, whole-module) from real invocations; map
   `-sdk`/`-target`/`-resource-dir` to the extracted SDK Swift
   libraries; if per-file linking fails (`...vpfi` undefined symbols,
   known open-source Swift issue), fall back to whole-module build via
   flag/env and document it.
6. **`actool`/`ibtool`**: stub with a loud, non-zero failure. `.car` and
   `.nib` are proprietary formats; never emit a plausible-but-wrong file.

## Verification

- Every shim: run it directly on a tiny input before wiring into
  `xcbuild`; check exit code and output format (Mach-O arm64).
- Then build the phase's sample project through `xcbuild` and inspect
  the produced `.app` (Mach-O type, linked frameworks).
- Tick the phase task and recalculate progress bars (AGENTS.md TODO.md
  section) after each verified shim.
