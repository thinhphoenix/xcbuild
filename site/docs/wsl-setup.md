---
title: WSL setup
description: "Set up xcbuild from scratch on WSL2 (Arch Linux): system packages, Apple SDK extraction, Swift toolchain, shim DEVELOPER_DIR and the acceptance matrix."
---

Reproduces the full Linux build environment (WSL2, Arch Linux) used by
the acceptance matrix (`scripts/acceptance.sh`). Everything happens
inside the WSL filesystem — building from `/mnt/c` is slow and breaks
symlink behavior.

## Quick install (curl / scoop)

Linux/WSL, one line (downloads the release tarball when available,
otherwise clones and builds from source; needs git/cmake/ninja/
clang/cargo for the fallback path):

```sh
curl -fsSL https://xcbuild.chila.io.vn/install.sh | bash
```

Installs to `~/.local/xcbuild` and links `xcbuild`/`xcodebuild`/`xcrun`
into `~/.local/bin`. Set `XCBUILD_XIP=/path/to/Xcode_*.xip` to also
extract your SDK and assemble the shim devdir in one go. You still
need your own Apple ID download of the pinned `.xip` (see below) —
SDKs cannot be redistributed.

Windows (PowerShell, via [Scoop](https://scoop.sh)):

```powershell
irm https://xcbuild.chila.io.vn/install.ps1 | iex
```

(or `scoop install https://raw.githubusercontent.com/thinhphoenix/xcbuild/master/scoop/xcbuild.json`
if the docs site is unreachable)

The scoop package installs the launcher and runs the Linux installer
inside WSL as its `post_install` step, so no manual `curl` step is
needed. `xcbuild` on Windows then forwards into WSL (Arch by default) to
`~/.local/xcbuild/bin/xcbuild`. If `DEVELOPER_DIR` is unset, the
launchers use `~/.local/xcbuild-devdir` when it exists (set the variable
for a custom devdir). Forwarded env vars: `DEVELOPER_DIR`,
`XCBUILD_CODESIGN_*`, `XCBUILD_PROVISIONING_PROFILE`,
`XCBUILD_*_PLACEHOLDER`; distro override via `XCBUILD_WSL_DISTRO`; skip
the automatic Linux install with `XCBUILD_SKIP_WSL_INSTALL=1`. The
manifest pins the latest release tag with `checkver`/`autoupdate`, so
`scoop update xcbuild` updates both the launcher and the WSL install.

The manual path below remains the reference for what the installer
does.

## 1. System packages

```sh
sudo pacman -S --needed base-devel cmake ninja git clang lld llvm \
  libpng libxml2 zlib pkgconf openssl ruby podman  # podman optional
sudo pacman -S --needed gtest   # unit tests only; optional, tests auto-skip if absent
rustup default stable   # Rust for the extractor + toolchain shim
```

A non-root user is required for CocoaPods (it refuses to run as root):

```sh
sudo useradd -m builder
su builder -c 'gem install --user-install cocoapods erb'
```

## 2. Build xcbuild and the shim toolchain

```sh
cd ~/src/xcbuild
cmake -Bbuild -G Ninja
cmake --build build
ctest --test-dir build   # expect 55/55

cargo build --release --manifest-path tools/toolchain-shim/Cargo.toml
cargo build --release --manifest-path tools/sdk-extract/Cargo.toml
```

## 3. Swift 6.4.4 Linux toolchain

The Xcode 27.3 SDK is built with Apple Swift 6.4.4; the open-source
frontend rejects other versions ("this SDK is not supported by the
compiler"). Install the matching Linux release into the builder home:

```sh
# https://www.swift.org/download/ — swift-6.4.4-RELEASE-ubuntu24.04
tar xzf swift-6.4.4-RELEASE-ubuntu24.04.tar.gz -C ~/swift-6.4.4-RELEASE-ubuntu24.04 --strip-components=1
```

## 4. Apple SDK (self-downloaded Xcode .xip) and shim developer dir

Download the pinned Xcode release yourself with your Apple ID (see
`docs/MAINTENANCE.md` for the pin) and verify its SHA-256 against the
pin before extracting. Never commit the `.xip` or the extracted tree.

Extract the SDK and assemble the shim `DEVELOPER_DIR` in one step with
the xcbuild built above (the Rust extractor underneath does
xar -> pbzx -> Apple odc cpio with first-carrier hardlink resolution):

```sh
./build/xcbuild extract \
  ~/Downloads/Xcode_27.3_Release_Candidate.xip ~/spike/devdir-rust \
  --devdir ~/spike/devdir-shim
```

`assemble-devdir.sh` (run by `--devdir`) links the extracted SDK into a
shim `DEVELOPER_DIR` whose toolchain `usr/bin` contains only the Linux
multicall shim (`clang`, `ld`, `libtool`, `plutil`, `swiftc`,
`codesign`, `ditto`, ...) — extracted Mach-O tools must never shadow
Linux ones. Re-assemble without extracting again with
`./build/xcbuild extract --assemble-only ~/spike/devdir-rust --devdir ~/spike/devdir-shim`.

Smoke checks:

```sh
DEVELOPER_DIR=~/spike/devdir-shim ./build/xcbuild -version
DEVELOPER_DIR=~/spike/devdir-shim ./build/xcbuild -showsdks
~/spike/devdir-shim/Toolchains/XcodeDefault.xctoolchain/usr/bin/xcrun \
  --show-sdk-path --sdk iphoneos
```

## 5. Fixture workspaces (generated, gitignored)

Each fixture's `generate.sh` recreates its sample on Linux:
`tests/fixtures/HelloObjC`, `HelloSwift` (committed projects, copied
by the acceptance script), `CapacitorHello`, `ReactNativeHello`,
`FlutterHello` (generated: Capacitor needs node + CocoaPods; RN needs
node; Flutter needs the pinned Flutter SDK on PATH —
`flutter precache --ios` fetches the engine). `scripts/acceptance.sh`
generates anything missing under `~/work`.

## 6. Acceptance run

```sh
su builder -c 'export DEVELOPER_DIR=/root/spike/devdir-shim; \
  bash ~/src/xcbuild/scripts/acceptance.sh --clean'
```

`--clean` wipes each sample's DerivedData first (clean-environment
regression). Recorded result of the Phase 9 clean run: all five
samples PASS every stage (unsigned build, archive, signed export,
signature verify, plus per-sample content checks). See
`todos/PHASE-9-HARDENING-DOCS.md`.
