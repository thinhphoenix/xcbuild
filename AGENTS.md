# AGENTS.md — xcbuild (Linux/WSL iOS build)

## Goal

This repo is Facebook's `xcbuild`: an open-source, Xcode-compatible build
system (C++11, 2019 snapshot) that reimplements `xcodebuild` — it parses
`.xcodeproj`/`.xcworkspace`/`.xcscheme`, computes build settings, and runs
build phases with its Simple/Ninja executors.

**This project's goal:** extend it so it can build iOS projects on
Linux/WSL, aiming for Xcode-compatible parity (clean-room reimplementation —
never copy reference toolchain code or binaries; its GitHub repo contains only docs).

Work plan and progress live in `TODO.md` + `todos/PHASE-*.md`. Read the
relevant phase file before starting work on it.

## Locked decisions

- **Scope = core build only**: drop-in `xcodebuild`/`xcrun`/`codesign`,
  build ObjC + Swift + Capacitor + React Native + Flutter projects to
  `.app`, then signed `.ipa`. Out of scope: VS Code extension, `App Store tooling`,
  MCP servers, on-device debugging, simulator run/test.
- **Order by difficulty**: spikes first (go/no-go), then Foundation,
  ObjC/C MVP, Swift, Capacitor, React Native, Flutter, Codesign+IPA,
  Hardening. Unsigned builds first; signing/IPA is a later phase.
- **SDK source**: the user self-downloads a pinned Xcode `.xip` with their
  Apple ID; extraction happens on Linux (never handle Apple credentials,
  never use pre-extracted SDK zips from untrusted sources by default).
- **"Certain like reference toolchain"** means the acceptance matrix in
  `todos/PHASE-9-HARDENING-DOCS.md` passes for pinned sample projects —
  not 100% feature identity with reference toolchain.
- Timeline is months-scale; feasibility spikes (Phase 1) run first so
  blockers surface early.

## Language strategy

- **Keep the C++ core.** Do not rewrite it in Rust (that would be a full
  reimplementation, not a conversion). Only fix build compatibility.
- **New components in Rust**: SDK extractor, toolchain shim wrappers,
  `codesign`, IPA packaging.
- Throwaway spikes may use Python/shell for speed; port anything that
  becomes permanent to Rust.

## Environment

- Target environment is **WSL2 (Arch Linux)**. Do real builds inside the
  WSL filesystem (e.g. `~/src/xcbuild`); building from `/mnt/c` is slow
  and breaks symlink behavior. The Windows checkout is for browsing/editing.
- Arch WSL currently has cmake 4.5, ninja, gcc 16, libpng, libxml2, zlib,
  pkgconf. clang/lld are available from `extra` but not yet installed;
  rustup is needed for the Rust components.
- Respect the global toolchain preferences (`uv` for Python, `bun` for
  JS/TS in the user's global AGENTS.md) everywhere else.

## Build & smoke commands

```bash
git submodule update --init
cmake -Bbuild -G Ninja
cmake --build build
ctest --test-dir build
./build/xcbuild -version
DEVELOPER_DIR=<fabricated-dev-dir> ./build/xcbuild -showsdks
```

Known issue: the 2019 project fails on CMake 4.x policy minimums and new
GCC/Clang warnings (`-Werror`). That is Phase 2 work — fix it there, do
not paper over failures by deleting tests.

## Codebase map (C++ core)

- `Libraries/xcdriver/` — CLI actions (`build`, `-list`, `-showBuildSettings`,
  `-showsdks`, `-find`...); `exportArchive`/localizations are stubs here.
- `Libraries/pbxproj/`, `xcworkspace/`, `xcscheme/` — project file parsing.
- `Libraries/pbxsetting/` — build-settings graph and levels.
- `Libraries/pbxspec/` + `Specifications/` — `.xcspec` tool descriptions
  (how clang/swiftc/ld/libtool/actool/ibtool are invoked). The Swift spec
  is a stub (`TODO: Complete`).
- `Libraries/xcexecution/` — Simple/Ninja executors.
- `Libraries/xcsdk/` — SDK/toolchain discovery. Key entry points:
  `DEVELOPER_DIR` env or `~/.xcsdk/xcode_select_link`, extra paths via
  `XCSDK_CONFIGURATION_PATH` / `~/.xcsdk/xcsdk_configuration.plist`
  (`ExtraPlatformsPaths`, `ExtraToolchainsPaths`). Manager expects
  `Platforms/*.platform/Developer/SDKs/*.sdk` and
  `Toolchains/*.xctoolchain` (with `ToolchainInfo.plist`).
- `Libraries/builtin/` — reimplemented small tools (copy, copyPlist,
  infoPlistUtility, validation...). 
- `Libraries/plist/` — plist parsing used everywhere above.

Executable lookup order is target -> platform -> toolchain -> manager
paths, then `PATH`. Mach-O binaries from an extracted Xcode toolchain
will shadow Linux tools and fail with "Exec format error" — shim
directories must contain only Linux wrappers, never the originals.

## Hard constraints

- Apple SDK/toolchain binaries are Mach-O and cannot run on Linux. Only
  SDK contents usable on Linux are headers, `.tbd` stubs, plists, and
  module interfaces, consumed by Linux clang/lld/Swift via `--target` /
  `-isysroot` / `-sdk`.
- `swiftc` for Linux does not officially target iOS — Phase 1 spike
  decides feasibility; whole-module fallback is the known workaround.
- `actool` (`.car`) and `ibtool` (`.nib`) formats are proprietary Apple
  formats; stub them loudly rather than emitting wrong output.
- The iOS Simulator requires macOS; simulator run/test is out of scope.
- Extracted Apple SDKs are under Apple's Xcode license (personal/research
  use only; do not redistribute). Never commit SDKs, `.xip` files,
  certificates (`.p12`), provisioning profiles, or passwords.

## Project skills

Load the relevant skill (by ID) from `.opencode/skills/` before working
in its area:

- `xcbuild-wsl-build` — building/testing the C++ core in WSL.
- `ios-sdk-extraction` — `.xip` extraction and `DEVELOPER_DIR` layout.
- `mach-o-linux-shims` — clang/lld/LLVM/swiftc shim wrappers and spec flags.
- `codesign-ipa-packaging` — Rust `codesign` and `.ipa` packaging.
- `framework-project-integration` — Capacitor/RN/Flutter sample verification.

## TODO.md
- Markdown files are always CAPITALIZED (TODO.md, todos/PHASE-1-SETUP.md).
- When working from TODO.md (or todos/*.md): after each finished task or phase, tick the checkbox and recalculate the progress bars (phase + overall) before moving on. Never leave a stale percentage.
