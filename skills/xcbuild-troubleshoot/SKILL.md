---
name: xcbuild Troubleshoot
description: Use when an xcbuild iOS build fails or hangs on Linux/WSL - maps the common errors (missing *-Swift.h, hermesc Mach-O, WSL out-of-memory, /mnt/c slowness, multiple rules, ccache, Swift actor aborts) to their fixes.
---

# xcbuild Troubleshoot

Docs: https://thinhphoenix.github.io/xcbuild/docs/troubleshooting/

## First checks

- `xcbuild -version`, `xcbuild -showsdks`, `xcrun --show-sdk-path --sdk iphoneos`
  (setup broken? -> xcbuild Install skill).
- Read the log around `FAILED:` (usually the first error, not the last line);
  `BUILD FAILED` can hide behind later warnings.
- Building on `/mnt/c`? Move the project into the WSL filesystem.

## WSL hangs / commands time out (WsaTimeout)

The 8 GB WSL VM + compilers run out of memory.

- Run with `XCBUILD_NINJA_JOBS=2` (or 1).
- Add swap to `%USERPROFILE%\.wslconfig` (`[wsl2]` `memory=8GB`, `swap=8GB`),
  then `wsl --shutdown`.
- Recover a hung VM by killing stuck `wsl.exe` processes and `wsl --shutdown`.

## `'...-Swift.h' file not found` / `could not build Objective-C module`

A CocoaPods compatibility-header script did not run after the Swift header
changed. Delete derived data and rebuild:

```sh
rm -rf ~/Library/Developer/Xcode/DerivedData/<App>-<hash>
```

## `cannot execute binary file` (Hermes step)

RN picked the macOS `hermesc`. Set:
`HERMES_CLI_PATH=$PWD/node_modules/hermes-compiler/hermesc/linux64-bin/hermesc`.

## `multiple rules generate ...`

Old xcbuild build-graph bug; update xcbuild.

## Swift runtime abort on device: "data race detected: actor-isolated function"

Linux Swift runtime enables dynamic actor checks Apple's does not. Update
xcbuild/shim, then delete the affected target's objects so they recompile
with the current flags (`XCBUILD_INCREMENTAL=0` for one build also works).

## ccache never hits

Clang modules need `CCACHE_DEPEND=1` + `CCACHE_SLOPPINESS=modules` (the shim
sets both). Swift compiles are never cached. Check `ccache -s`, compare with
`XCBUILD_CCACHE=0`.

## Patches no longer apply

`xcbuild` applies `patches/` automatically at build time; if it reports a
failure, dependencies changed layout. Run it manually for the reason:

```sh
bash ~/.local/xcbuild/share/xcbuild/scripts/apply-patches.sh <project-root>
```

`XCBUILD_AUTO_PATCH=0` skips the step for one build.

## Expected limitations (not bugs)

- No iOS Simulator, no device debugging (sideload the IPA instead).
- `actool`/`ibtool` placeholders unless implemented: blank UI assets.
- Flutter only in Debug; SPM support is narrow.
