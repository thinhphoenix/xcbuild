---
title: Third-party patches
description: "Minimal compatibility patches for third-party pods that the Linux Swift toolchain cannot compile unmodified, applied automatically by xcbuild at build time."
---

Small source patches for third-party pods that the Linux Swift toolchain and
SDK combination cannot build unmodified. They are applied to a project checkout
by `scripts/apply-patches.sh <project-root>` (idempotent), which is a required
step before building a project that uses the affected pods. Project build
scripts (e.g. ppsm's `test_build_unsigned.sh`) invoke it automatically when an
xcbuild install/checkout is present, and the release tarball ships `patches/`
plus the script under `share/xcbuild/` for that purpose. The patches change
only the shimmed build's inputs; the iOS ABI and behaviour are unchanged.

| Patch | Applies to | Why |
|---|---|---|
| `expo-notifications-unsendable-handler.patch` | `node_modules/expo-notifications` (`NotificationCenterManager.swift`) | `ExpoModulesCore` sets `swift_version = '6.0'`, so its `.swiftmodule` is a Swift 6 module. On Linux, importing it from the Swift 5 `ExpoNotifications` target makes the Clang importer type `UNUserNotificationCenterDelegate`'s completion handler as `@Sendable (Int) -> Void` instead of `@Sendable (UNNotificationPresentationOptions) -> Void`, which fails the two delegate-chaining calls. The patch bridges the raw value back into the option set. Verified with Swift 6.4.3 and 6.4.4 (both reproduce the importer behaviour) and with Swift 6.3 (cannot parse the Xcode 27.3 SDK's `Swift.swiftinterface`). |
| `expo-file-system-ambiguous-permission-flags.patch` | `node_modules/expo-file-system` (`Legacy/FileSystemHelpers.swift`) | Swift's ClangImporter sees `EXFileSystemPermissionFlags` from two module contexts (the ExpoModulesCore module map that CocoaPods installs and the pod's own import), so the plain name is `ambiguous for type lookup`. The patch refers to it through the module-qualified alias. |
| `expo-modules-autolinking-linux-scan.patch` | `node_modules/expo-modules-autolinking` (`build/platforms/apple/apple.js`) | `scanNativeModulesAsync` returned `null` on every non-macOS platform ("The scanner is a macOS binary"), even though `expo-modules-macros` ships per-platform scanner binaries including a Linux ELF. Packages that rely on `@ExpoModule` scanning instead of declaring modules in `expo-module.config.json` were then reported missing and autolinking exited 1. The patch removes the platform guard; the scanner load failure path (warning + declared modules only) is unchanged. |
| `expo-updates-bspatch-extern-c.patch` | `node_modules/expo-updates` (`ios/EXUpdates/EXUpdatesBSPatch.h`) | The header declares a C function without `extern "C"` guards. When Swift imports it in C++-interop mode (which the shim's retry ladder enables for targets that pull in C++ headers), the reference is mangled as C++ (`__Z25EXUpdatesApplyBSDiffPatch...`) and no longer matches the C definition, failing the app link with an undefined symbol. The patch adds the standard `extern "C"` guards. |

## Tree repairs

`scripts/apply-patches.sh` also restores layouts that a stale `Pods.xcodeproj`
still references after dependencies were reinstalled:

| Repair | Why |
|---|---|
| `node_modules/expo-updates/ios/EXUpdates/BSPatch` → `../../vendor/bspatch` | The podspec declares `EXUpdates/BSPatch/*.{c}`, but newer npm packages keep `bspatch.c` under `vendor/bspatch`. A Pods project generated before the reinstall keeps compiling the missing `ios/EXUpdates/BSPatch/bspatch.c`, which fails with "no such file or directory". Re-running `pod install` also fixes it; the symlink restores the layout without regenerating the project. |
| `HERMES_CLI_PATH` in `ios/Pods/Target Support Files/*/*.xcconfig` | CocoaPods writes the macOS `hermesc` path (`hermesc/osx-bin/hermesc`, Mach-O) into the Pods xcconfigs, overriding any `HERMES_CLI_PATH` from the process environment (build settings win). The `hermes-compiler` npm package ships a statically linked Linux binary next to it, so the repair rewrites the xcconfig value to `linux64-bin/hermesc` when that binary exists. Verified: the Linux `hermesc` compiles the Metro bundle to a 16 MB `.hbc`. |
