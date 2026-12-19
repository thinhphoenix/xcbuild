---
title: Troubleshooting
---

# Troubleshooting

## WSL freezes or stops responding during a build

Large Swift/C++ compiles can exhaust the WSL VM (default: 50% of the
machine's RAM, capped at 8 GB, plus 25% swap). Symptoms: commands hang with
`Wsl/Service/WSAETIMEOUT` and `vmmemWSL` commits the full VM size.

- Limit parallelism: `XCBUILD_NINJA_JOBS=2` (or `1`).
- Give the VM swap headroom in `%USERPROFILE%\.wslconfig`:

  ```ini
  [wsl2]
  memory=8GB
  swap=8GB
  ```

  then `wsl --shutdown`.
- Recover a hung VM: kill the stuck `wsl.exe` processes and run
  `wsl --shutdown`.

## Builds are very slow or behave strangely

Build inside the WSL filesystem (`~/src/...`, `~/ppsm`), never on `/mnt/c`:
the 9p filesystem is slow and changes symlink/permission behaviour. A stale
path baked into a generated script (for example `expo-configure-project.sh`
containing `/mnt/c/...`) is repaired automatically by
`scripts/apply-patches.sh`.

## `'...-Swift.h' file not found` / `could not build Objective-C module`

A CocoaPods script phase (`Copy generated compatibility header`) copies
`DerivedSources/<Module>-Swift.h` into the products `Swift Compatibility Header`
directory. xcbuild declares that header as a real input of the script, but a
partially built derived-data tree can still leave empty headers:

```sh
rm -rf ~/Library/Developer/Xcode/DerivedData/<App>-<hash>
```

and rebuild.

## `cannot execute binary file` at the Hermes step

React Native's bundling script picks the macOS `hermesc` (Mach-O). Point it at
the Linux binary shipped by the npm package:

```sh
xcbuild ... HERMES_CLI_PATH=$PWD/node_modules/hermes-compiler/hermesc/linux64-bin/hermesc
```

## `photo/notification` Swift errors after importing an Expo module

The Swift 6 `ExpoModulesCore` module changes how the Clang importer types
some handlers when imported from a Swift 5 target; `patches/` contains the
bridging fixes and xcbuild applies them automatically. If they no longer
apply, the script fails loudly: run it manually to see the reason:

```sh
bash ~/.local/xcbuild/share/xcbuild/scripts/apply-patches.sh <project-root>
```

Set `XCBUILD_AUTO_PATCH=0` to skip the step for a build.

## ccache never hits

Clang modules require ccache's depend mode and `modules` sloppiness; the shim
sets `CCACHE_DEPEND=1` and `CCACHE_SLOPPINESS=modules` automatically. Swift
compiles are never ccached. Check with `ccache -s` (hits/misses) and
`XCBUILD_CCACHE=0` to compare without it.

## Ninja reports `multiple rules generate ...`

That is a build-graph inconsistency (two targets or script phases writing one
output). Current xcbuild deduplicates these; if it reappears on an old install,
update xcbuild.

## Swift runtime aborts on the device with an actor-isolation message

The Linux Swift runtime enables dynamic actor-isolation checks that Apple's
toolchain does not; the shim disables them for Swift 6 language mode. After
changing the shim, delete the affected target's objects so they recompile
(see [Maintenance](./maintenance.md#incremental-builds)).
