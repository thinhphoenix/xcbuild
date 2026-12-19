---
title: Build an iOS app without a Mac
description: Build iOS apps on Windows, Linux or WSL without a Mac using xcbuild - an Xcode-compatible xcodebuild replacement with a Linux toolchain shim.
---

# Build an iOS app without a Mac

You can build iOS apps on **Windows, Linux or WSL** without a Mac:
[xcbuild](https://github.com/thinhphoenix/xcbuild) is an Xcode-compatible
build system that reads normal `.xcodeproj`/`.xcworkspace` projects and runs
`xcodebuild`-style commands with a Linux clang/lld/Swift toolchain.

What still needs macOS: running the iOS Simulator, and on-device debugging.
Installing the built app works by sideloading the signed `.ipa`
(for example with LiveContainer or Sideloadly).

## Quick start

On Linux or WSL2 (Arch Linux recommended):

```sh
# 1. install xcbuild
curl -fsSL https://xcbuild.chila.io.vn/install.sh | bash

# 2. provide an Apple SDK (download the pinned Xcode .xip yourself with
#    your Apple ID, then extract it - see the WSL setup page)
~/.local/xcbuild/bin/sdk-extract ~/Downloads/Xcode_27.3_Release_Candidate.xip ~/.local/xcbuild-sdk
bash ~/.local/xcbuild/share/xcbuild/tools/toolchain-shim/assemble-devdir.sh \
  ~/.local/xcbuild-sdk ~/.local/xcbuild-devdir ~/.local/xcbuild/share/xcbuild \
  ~/.local/xcbuild/bin/shim/toolchain-shim
export DEVELOPER_DIR=~/.local/xcbuild-devdir

# 3. build
xcbuild -workspace Example.xcworkspace -scheme Example \
  -sdk iphoneos -configuration Debug CODE_SIGNING_ALLOWED=NO ARCHS=arm64
```

On Windows the same runs inside WSL; the Scoop launcher forwards
`xcbuild`/`xcodebuild` into it:

```powershell
irm https://xcbuild.chila.io.vn/install.ps1 | iex
```

## What is supported

| Stack | Status |
|---|---|
| Objective-C / C / C++ | supported |
| Swift / SwiftUI / UIKit | supported (Linux Swift 6.4.4 matched to the pinned SDK) |
| React Native / Expo | supported (Expo SDK 58 / RN 0.88 app verified end-to-end) |
| Capacitor | supported |
| Flutter | Debug only (release AOT snapshot is a Mach-O binary) |
| Swift Package Manager | limited (no full SPM resolver) |
| iOS Simulator | not available (needs macOS) |
| On-device debugging | not available (sideload the IPA instead) |

## Why not just use Xcode?

Xcode requires macOS. xcbuild reimplements the build half of `xcodebuild`
(project parsing, build settings, build phases, tool invocation) and pairs
it with a Linux toolchain shim that presents Apple's tool names backed by
clang/lld/Swift, so an existing Xcode project builds unchanged.

## Next steps

- [Getting started](./getting-started.md)
- [FAQ](./faq.md)
- [WSL setup](./wsl-setup.md)
- [Supported / limitations](./maintenance.md)
- [Troubleshooting](./troubleshooting.md)
