---
name: xcbuild Install
description: Use when installing or setting up xcbuild on Linux/WSL (or the Windows Scoop launcher) so iOS apps can be built without a Mac - covers the installer, Apple SDK extraction from a self-downloaded Xcode .xip, the shim DEVELOPER_DIR assembly, and the verification commands.
---

# xcbuild Install

Set up **xcbuild**, an Xcode-compatible build system, so iOS projects build on
Linux/WSL2 without a Mac. Docs: https://thinhphoenix.github.io/xcbuild/

## Rules

- Never handle Apple ID credentials and never download the Xcode `.xip`
  yourself: the user must download it from https://developer.apple.com/download/all/
  and hand you the file path.
- Do all work inside the WSL filesystem (e.g. `~/...`), never on `/mnt/c`.
- Never commit or copy SDKs, `.xip` files, certificates (`.p12`) or
  provisioning profiles into a project.

## 1. Install the binaries (Linux/WSL)

```sh
curl -fsSL https://xcbuild.chila.io.vn/install.sh | bash
```

Installs to `~/.local/xcbuild` and links `xcbuild`, `xcodebuild`, `xcrun`
into `~/.local/bin` (ensure it is on `PATH`). Fallback URL if the docs site
is unreachable: `https://raw.githubusercontent.com/thinhphoenix/xcbuild/master/scripts/install.sh`.

Windows: after the WSL install, in PowerShell
`irm https://xcbuild.chila.io.vn/install.ps1 | iex` installs the Scoop
launcher, which forwards into WSL (Arch by default, `XCBUILD_WSL_DISTRO`
overrides).

## 2. Provide the Apple SDK

Ask the user for their downloaded `.xip` (pinned version and SHA-256 are in
https://thinhphoenix.github.io/xcbuild/docs/maintenance/ - verify with
`sha256sum`):

```sh
~/.local/xcbuild/bin/sdk-extract ~/Downloads/Xcode_27.3_Release_Candidate.xip --devdir
export DEVELOPER_DIR=~/.local/xcbuild-devdir   # persist in the shell rc file
```

`sdk-extract` extracts to `~/.local/xcbuild-sdk` and `--devdir` assembles the
shim developer dir (default `~/.local/xcbuild-devdir`) in one step;
`sdk-extract --assemble-only` re-assembles without extracting again.

The Linux Swift toolchain must match the SDK's Swift version (6.4.4 for the
Xcode 27.3 pin); `SWIFT_BIN` can point the shim at it.

## 3. Verify before building anything

```sh
xcbuild -version        # Xcode 27.3 / Build version 27C47 for the pin
xcbuild -showsdks       # lists the extracted SDKs
xcrun --show-sdk-path --sdk iphoneos
```

If these fail, stop and fix the setup first; see the xcbuild Troubleshoot
skill.
