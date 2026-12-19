---
title: Getting started
---

# Getting started

This page is the short path from a fresh WSL install to a built iOS app.
The long version is [WSL setup](./wsl-setup.md).

## 1. Install xcbuild

```sh
curl -fsSL https://xcbuild.chila.io.vn/install.sh | bash
```

Installs to `~/.local/xcbuild` and links `xcbuild`, `xcodebuild` and `xcrun`
into `~/.local/bin` (make sure it is on `PATH`). On Windows, the Scoop
launcher is installed with:

```powershell
irm https://xcbuild.chila.io.vn/install.ps1 | iex
```

## 2. Provide an Apple SDK

Apple does not allow redistributing Xcode, so download the pinned `.xip`
yourself with your Apple ID (see [the pin](./maintenance.md#pinned-versions))
and extract it:

```sh
~/.local/xcbuild/bin/sdk-extract ~/Downloads/Xcode_27.3_Release_Candidate.xip ~/.local/xcbuild-sdk
bash ~/.local/xcbuild/share/xcbuild/tools/toolchain-shim/assemble-devdir.sh \
  ~/.local/xcbuild-sdk ~/.local/xcbuild-devdir ~/.local/xcbuild/share/xcbuild \
  ~/.local/xcbuild/bin/shim/toolchain-shim
export DEVELOPER_DIR=~/.local/xcbuild-devdir
```

## 3. Check the environment

```sh
xcbuild -version        # Xcode 27.3 / Build version 27C47
xcbuild -showsdks       # lists the extracted SDKs
xcrun --show-sdk-path --sdk iphoneos
```

## 4. Build

Build inside the WSL filesystem, not on `/mnt/c`:

```sh
xcbuild -workspace Example.xcworkspace -scheme Example \
  -sdk iphoneos -configuration Debug CODE_SIGNING_ALLOWED=NO ARCHS=arm64
```

The products go to `~/Library/Developer/Xcode/DerivedData/<Name>-<hash>/Build/Products/`.

## 5. Archive and export a signed IPA

```sh
xcbuild -workspace Example.xcworkspace -scheme Example \
  -sdk iphoneos -configuration Release archive -archivePath ~/Archives/Example
xcbuild -exportArchive -archivePath ~/Archives/Example \
  -exportPath ~/Export -exportOptionsPlist ExportOptions.plist
```

See [Signing](./signing.md) for the certificate and profile options.

## Where to go next

- [CLI reference](./cli.md) — actions, query options, environment variables.
- [Troubleshooting](./troubleshooting.md) — known errors and fixes.
- [Limitations and maintenance](./maintenance.md) — what is not implemented.
