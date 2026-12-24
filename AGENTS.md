# AGENTS.md — xcbuild (Linux/WSL iOS build)

## Goal

This repo is Facebook's `xcbuild`: an open-source, Xcode-compatible build
system (C++11, 2019 snapshot) that reimplements `xcodebuild` — it parses
`.xcodeproj`/`.xcworkspace`/`.xcscheme`, computes build settings, and runs
build phases with its Simple/Ninja executors.

**This project's goal:** extend it so it can build iOS projects on
Linux/WSL, aiming for Xcode-compatible behaviour on Linux (a clean-room
reimplementation of documented behaviour; never use another tool's code
or binaries).

Work plan and progress live in the local Obsidian vault:
`C:\Users\ThinhPhoenix\Documents\obsidian\Kho của tôi\Projects\xcbuild\TODO.md`
and `PHASE-*.md` there. Read the relevant phase file before starting work on it.

## Locked decisions

- **Scope = core build only**: drop-in `xcodebuild`/`xcrun`/`codesign`,
  build ObjC + Swift + Capacitor + React Native + Flutter projects to
  `.app`, then signed `.ipa`. Out of scope: VS Code extension, App Store
  Connect tooling, MCP servers, on-device debugging, simulator run/test.
- **Order by difficulty**: spikes first (go/no-go), then Foundation,
  ObjC/C MVP, Swift, Capacitor, React Native, Flutter, Codesign+IPA,
  Hardening. Unsigned builds first; signing/IPA is a later phase.
- **SDK source**: the user self-downloads a pinned Xcode `.xip` with their
  Apple ID; extraction happens on Linux (never handle Apple credentials,
  never use pre-extracted SDK zips from untrusted sources by default).
- **"Certain like Xcode"** means the acceptance matrix in the Obsidian
  `PHASE-9-HARDENING-DOCS.md` passes for pinned sample projects —
  not 100% feature identity with Xcode.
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
- `actool` (`.car`) and `ibtool` (`.nib`) are clean-room Linux
  implementations shipped as `libexec/actool` / `libexec/ibtool`; keep
  their unsupported paths failing loudly rather than emitting wrong output.
- The iOS Simulator requires macOS; simulator run/test is out of scope.
- Extracted Apple SDKs are under Apple's Xcode license (personal/research
  use only; do not redistribute). Never commit SDKs, `.xip` files,
  certificates (`.p12`), provisioning profiles, or passwords.

## Project skills

User-facing skills live in `skills/` (`xcbuild-install`, `xcbuild-ios-build`,
`xcbuild-troubleshoot`). The repo-local `.opencode/` directory was removed.

## Documentation site (`site/`)

- Docusaurus (Rspack, bun). Repo Markdown is copied into `site/docs/` by
  `uv run python site/scripts/gen-docs.py`; edit the source files and
  regenerate instead of editing generated pages.
- Build: `cd site && bun install && bun run build`. `DOCS_URL`/`DOCS_BASE_URL`
  select the host: GitHub Pages uses `/xcbuild/`, the custom domains use `/`.
  On Windows Git Bash prefix with `MSYS_NO_PATHCONV=1` (MSYS rewrites a lone
  `/` to its own install path).
- Deploy: `.github/workflows/docs.yml` publishes GitHub Pages
  (`thinhphoenix.github.io/xcbuild`) and, once secrets exist, Cloudflare
  Pages project `xcbuild-docs` (`xcbuild.chila.io.vn`,
  `xcbuild.thinhphoenix.runs-on.dev` via the runs-on.dev registry CNAME).
- Vietnamese lives in `site/i18n/vi/` (`bun run write-translations --
  --locale vi` regenerates the theme JSON skeletons); untranslated pages
  fall back to English.

## Distribution

- Windows: the Scoop package (`scoop/xcbuild.json`) is only a launcher that
  forwards into WSL — install it once.
- Linux/WSL (the real toolchain): `scripts/install.sh`, short form
  `curl -fsSL https://xcbuild.chila.io.vn/install.sh | bash`.
- Keep tagging GitHub releases as `vX.Y.Z`: the Scoop manifest's
  checkver/autoupdate matches on those tags.

## TODO (Obsidian)
- Markdown files are always CAPITALIZED (TODO.md, PHASE-1-SPIKE.md).
- Plans live in `C:\Users\ThinhPhoenix\Documents\obsidian\Kho của tôi\Projects\xcbuild\` (outside this repo).
- When working from TODO.md or a PHASE file: after each finished task or phase, tick the checkbox and recalculate the progress bars (phase + overall) before moving on. Never leave a stale percentage.
- Reusable knowledge, pitfalls, release steps and tool quirks discovered while working go into `KNOWLEDGE.md` in the same Obsidian folder (update existing sections or add new ones); keep it concise and actionable for future sessions.
