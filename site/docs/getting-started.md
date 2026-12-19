---
title: Getting started
---

# Getting started

This page is the short path from a fresh WSL install to a built iOS app.
The long version is [WSL setup](./wsl-setup.md).

## 1. Install xcbuild

Inside WSL/Linux (this is the real toolchain):

```sh
curl -fsSL https://xcbuild.chila.io.vn/install.sh | bash
```

Installs to `~/.local/xcbuild` and links `xcbuild`, `xcodebuild` and `xcrun`
into `~/.local/bin` (make sure it is on `PATH`).

On Windows only the Scoop launcher is added on top (it forwards
`xcbuild`/`xcodebuild` into WSL, Arch by default; set `XCBUILD_WSL_DISTRO`
for another distro). Run it in PowerShell **after** the Linux side above:

```powershell
irm https://xcbuild.chila.io.vn/install.ps1 | iex
```

(If the docs site is unreachable, run
`scoop install https://raw.githubusercontent.com/thinhphoenix/xcbuild/master/scoop/xcbuild.json`
instead.)

The launcher is a one-time install; updating the Linux side is done with the
`curl` command above.

## 2. Provide an Apple SDK

Apple does not allow redistributing Xcode, so download the pinned `.xip`
yourself with your Apple ID (see [the pin](./maintenance.md#pinned-versions))
and extract it:

```sh
~/.local/xcbuild/bin/sdk-extract ~/Downloads/Xcode_27.3_Release_Candidate.xip --devdir
export DEVELOPER_DIR=~/.local/xcbuild-devdir
```

`sdk-extract` extracts to `~/.local/xcbuild-sdk` by default and `--devdir`
assembles the shim developer dir (default `~/.local/xcbuild-devdir`) in the
same step; both directories can be overridden with positional arguments.
`sdk-extract --assemble-only` re-assembles the developer dir without
extracting again.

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
