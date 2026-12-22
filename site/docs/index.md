---
title: Overview
description: "Build iOS apps on Linux and WSL without a Mac with xcbuild: an Xcode-compatible build system for .xcodeproj/.xcworkspace projects (ObjC, Swift, Capacitor, React Native, Flutter)."
---

[![Release](https://img.shields.io/github/v/release/thinhphoenix/xcbuild)](https://github.com/thinhphoenix/xcbuild/releases)
[![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20Linux%20%7C%20WSL-blue)](#installation)
[![License](https://img.shields.io/badge/license-BSD-blue)](https://github.com/thinhphoenix/xcbuild/blob/master/LICENSE)

An Xcode-compatible build system for **building iOS projects on Linux/WSL2** —
`.xcodeproj`/`.xcworkspace` builds to unsigned `.app`, then signed `.ipa`,
covering ObjC, Swift, Capacitor, React Native, and Flutter (Debug).

This is a fork of Facebook's [xcbuild](https://github.com/facebook/xcbuild)
(2019 C++ snapshot), extended with a Rust toolchain shim and SDK extractor so
the whole flow runs on Linux: Mach-O SDK binaries never execute here — Linux
clang/lld/Swift consume the extracted Apple SDK headers, `.tbd` stubs, and
specs through a shim `DEVELOPER_DIR`.

**Status: the core build, codesigning and IPA export are complete; the
remaining work is hardening and docs.** The acceptance matrix
(`scripts/acceptance.sh --clean`) builds every pinned sample — HelloObjC,
HelloSwift, Capacitor, React Native, Flutter — unsigned, archives, exports a
signed `.ipa`, and verifies signatures. Current progress: [`TODO.md`](https://github.com/thinhphoenix/xcbuild/blob/master/TODO.md).

## Installation

Two things are needed: (1) the `xcbuild` binaries + Linux toolchain shim
(installed by the one-liners below), and (2) an Apple SDK, which you must
download yourself — Apple does not allow redistributing Xcode. Everything
runs in WSL2 (Arch Linux recommended); do all building inside the WSL
filesystem, not on `/mnt/c`.

### Linux / WSL2

**1. Install system prerequisites** (only needed for the from-source
fallback; the release tarball needs just `curl` + `tar`):

```sh
sudo pacman -S --needed base-devel cmake ninja git clang lld llvm \
  libpng libxml2 zlib pkgconf openssl ruby
rustup default stable   # Rust: builds the shim + SDK extractor
```

**2. Install xcbuild:**

```sh
curl -fsSL https://xcbuild.chila.io.vn/install.sh | bash
```

(fallback if the site is unreachable:
`curl -fsSL https://raw.githubusercontent.com/thinhphoenix/xcbuild/master/scripts/install.sh | bash`)

This downloads the release tarball when available (otherwise it clones and
builds from source), installs to `~/.local/xcbuild`, and links `xcbuild`,
`xcodebuild`, and `xcrun` into `~/.local/bin`. Make sure `~/.local/bin` is
on your `PATH` (the installer warns if it is not).

**3. Download Xcode, extract the SDK and assemble the developer dir.**
Sign in with your Apple ID at <https://developer.apple.com/download/all/> and
download the pinned release (`Xcode_27.3_Release_Candidate.xip`, SHA-256
`7307a3ab8971f034b243b66acec488dfa7d783c64338aed7f85bbd4236ee93b0` — verify
with `sha256sum`). Then, inside WSL:

```sh
xcbuild extract ~/Downloads/Xcode_27.3_Release_Candidate.xip --devdir
```

This extracts to `~/.local/xcbuild-sdk` and assembles the shim developer dir
at `~/.local/xcbuild-devdir` in one step (pass explicit directories as
positional/`--devdir` arguments if you want other locations).

(Or re-run the installer with `XCBUILD_XIP=/path/to/Xcode_*.xip` set and it
does steps 3–4 for you.)

**4. Activate it:**

```sh
export DEVELOPER_DIR=~/.local/xcbuild-devdir
```

(`sdk-extract --assemble-only` re-assembles the developer dir without
extracting again.)

Export `DEVELOPER_DIR` for your shell (add the same line to your rc file
to persist it — `~/.bashrc`/`~/.zshrc` on bash/zsh, or
`set -gx DEVELOPER_DIR ~/.local/xcbuild-devdir` in
`~/.config/fish/config.fish` on fish):

```sh
export DEVELOPER_DIR=~/.local/xcbuild-devdir
```

**5. Verify the installation:**

```sh
xcbuild -version        # expect: Xcode 27.3 / Build version 27C47
xcbuild -showsdks       # expect: iOS 27.3 -sdk iphoneos27.3 (among others)
xcrun --show-sdk-path --sdk iphoneos
```

### Windows (Scoop + WSL)

The Scoop package installs the Windows launcher and, during its
`post_install` step, automatically installs or updates the Linux side
inside WSL (Arch by default). WSL itself and network access are still
needed; extracting the Apple SDK later still uses your own Apple ID
`.xip` (see below).

**1. Install the Windows launcher** (PowerShell):

```powershell
irm https://xcbuild.chila.io.vn/install.ps1 | iex
```

If the docs site is unreachable, install the manifest directly:
`scoop install https://raw.githubusercontent.com/thinhphoenix/xcbuild/master/scoop/xcbuild.json`.

The matching release tarball is unpacked into `~/.local/xcbuild` in WSL
automatically; no separate `curl` step is required. Set
`XCBUILD_WSL_DISTRO=<name>` before installing if your distro is not
named `Arch` (or set `XCBUILD_SKIP_WSL_INSTALL=1` to skip the automatic
Linux install).

**2. Point it at your shim devdir** — if you used the standard
`~/.local/xcbuild-devdir` path, the launcher uses it automatically.
For a custom path, set it once in your PowerShell profile so every new
terminal inherits it (the launcher forwards it into WSL):

```powershell
$env:DEVELOPER_DIR = "/home/<your-wsl-user>/.local/xcbuild-devdir"
```

**3. Verify** in a new PowerShell terminal:

```powershell
xcbuild -version        # expect: Xcode 27.3 / Build version 27C47
xcbuild -showsdks
```

The launcher forwards `DEVELOPER_DIR` and the `XCBUILD_*` signing variables
into WSL automatically. The manifest pins the latest release tag with
`checkver`/`autoupdate`, so `scoop update xcbuild` updates both the
launcher and the Linux install.

> Extracted Apple SDKs are under Apple's Xcode license (personal/research
> use). Never redistribute SDKs, `.xip` files, certificates, provisioning
> profiles, or passwords.

Full from-scratch reference (including CocoaPods and the Flutter SDK):
[`docs/WSL-SETUP.md`](https://github.com/thinhphoenix/xcbuild/blob/master/docs/WSL-SETUP.md).

## Install with an AI agent

An agent that can run shell commands can do the setup for you. Paste this
prompt (the full guide is on the [docs site](https://thinhphoenix.github.io/xcbuild/docs/agents)):

```text
Set up xcbuild on this machine so I can build iOS apps without a Mac.
Work inside WSL/Linux, not on /mnt/c.
1. Run: curl -fsSL https://xcbuild.chila.io.vn/install.sh | bash
   and make sure ~/.local/bin is on PATH.
2. Ask me for the path of my Xcode .xip (I downloaded it with my Apple ID -
   never ask for my Apple ID). Verify its SHA-256 against
   https://thinhphoenix.github.io/xcbuild/docs/maintenance/
3. Extract the SDK and assemble the developer dir:
   xcbuild extract <xip-path> --devdir
   (extracts to ~/.local/xcbuild-sdk, assembles ~/.local/xcbuild-devdir)
4. Persist export DEVELOPER_DIR=~/.local/xcbuild-devdir in my shell rc.
5. Verify: xcbuild -version, xcbuild -showsdks,
   xcrun --show-sdk-path --sdk iphoneos.
6. If something fails, follow skills/xcbuild-troubleshoot/SKILL.md and fix it.
Report what you did and what still needs me (Apple ID download, signing).
```

The `skills/` folder in this repository has ready-made agent skills
(`xcbuild-install`, `xcbuild-ios-build`, `xcbuild-troubleshoot`) you can drop
into `.opencode/skills/`, `.claude/skills/` or an `AGENTS.md`.

## Usage

```sh
# Build a workspace (unsigned)
xcbuild -workspace Example.xcworkspace -scheme Example \
  -sdk iphoneos -configuration Debug CODE_SIGNING_ALLOWED=NO ARCHS=arm64

# Archive, then export a signed .ipa
xcbuild -workspace Example.xcworkspace -scheme Example \
  -sdk iphoneos -configuration Release archive \
  -archivePath ~/Archives/Example
xcbuild -exportArchive -archivePath ~/Archives/Example \
  -exportPath ~/Export -exportOptionsPlist ExportOptions.plist

# Query surface (xcodebuild-compatible, exit codes 64/65/66)
xcbuild -showsdks
xcbuild -list -json
xcbuild -showBuildSettings -json
xcbuild -showdestinations
xcrun --show-sdk-path --sdk iphoneos
codesign --verify --deep Example.app
```

Signing material is provided via a `.p12` (`--keychain` or
`XCBUILD_CODESIGN_P12` + `XCBUILD_CODESIGN_P12_PASSWORD`), identity `-` for
ad-hoc, or `XCBUILD_CODESIGN_IDENTITY`; provisioning profiles via
`XCBUILD_PROVISIONING_PROFILE` or ExportOptions. See
`todos/PHASE-8-CODESIGN-IPA.md`.

## Supported / limitations

Supported: ObjC/C, Swift (Linux Swift 6.4.4 matched to the pinned SDK),
Capacitor 7.6.11, React Native 0.89.0, Flutter 3.50.3 — unsigned `.app`
builds, `archive`, signed `.ipa` export with entitlements/CMS signatures.

Limitations (details in [`docs/MAINTENANCE.md`](https://github.com/thinhphoenix/xcbuild/blob/master/docs/MAINTENANCE.md)):

- No iOS Simulator (requires macOS); no device debugging.
- `actool` and `ibtool` ship as real Linux tools (`libexec/actool`,
  `libexec/ibtool`): asset catalogs compile to `Assets.car`, and a
  practical storyboard/XIB subset compiles to NIBArchive (`ibtool`
  constraints/segues are still partial — see `docs/MAINTENANCE.md`).
- Swift Package Manager unsupported; `codesign` handles thin Mach-O only.
- Flutter is Debug-only (AOT `gen_snapshot` is a Mach-O binary).

## Building from source

```sh
git clone https://github.com/thinhphoenix/xcbuild ~/src/xcbuild
cd ~/src/xcbuild
cmake -Bbuild -G Ninja
cmake --build build
ctest --test-dir build   # 55/55
cargo build --release --manifest-path tools/toolchain-shim/Cargo.toml
cargo build --release --manifest-path tools/sdk-extract/Cargo.toml
```

Requirements: CMake + Ninja, clang/lld, libpng/libxml2/zlib, Rust (rustup),
Ruby + CocoaPods (non-root user) for fixture generation. Google Test is only
needed to run the unit tests (`pacman -S gtest`, `apt install libgtest-dev`);
without it `cmake` prints a notice and skips the tests. See
[`docs/WSL-SETUP.md`](https://github.com/thinhphoenix/xcbuild/blob/master/docs/WSL-SETUP.md) for the complete walkthrough.

Keep the C++ core (compatibility fixes only); new long-lived components —
SDK extractor, toolchain shim, `codesign` — are Rust in `tools/`.

## Repository layout

| Path | Contents |
|---|---|
| `Libraries/` | xcbuild C++ core (driver, pbxproj/xcworkspace/xcscheme parsing, executors, specs) |
| `tools/sdk-extract/` | Rust `.xip` → devdir extractor (xar/pbzx/odc cpio) |
| `tools/toolchain-shim/` | Rust multicall shim (clang/ld64.lld translation, swiftc, codesign, ditto, plutil…) + devdir assembly |
| `tests/fixtures/` | Pinned samples: HelloObjC, HelloSwift, CapacitorHello, ReactNativeHello, FlutterHello |
| `scripts/` | `acceptance.sh` (matrix), `install.sh`, `package-release.sh` |
| `skills/` | Agent skills for using xcbuild (install, build iOS apps, troubleshoot) |
| `docs/` | `WSL-SETUP.md`, `MAINTENANCE.md` |
| `site/` | Docusaurus documentation site (deployed to GitHub Pages and Cloudflare Pages) |
| `todos/` | Per-phase plans and progress (Phases 1–9, all complete) |

## Credits

Based on Facebook's [xcbuild](https://github.com/facebook/xcbuild) — an
Xcode-compatible build tool documenting and reimplementing the Xcode build
process, licensed under BSD (see [`LICENSE`](https://github.com/thinhphoenix/xcbuild/blob/master/LICENSE)). This fork's goal is
Xcode-style iOS building on Linux; it is a clean-room effort and does not
use another tool's code or binaries.
