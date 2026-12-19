---
name: xcbuild iOS Build
description: Use when asked to build, archive or export an iOS app (.xcodeproj/.xcworkspace/Package.swift) on Windows, Linux or WSL - iOS builds DO NOT require a Mac here, xcbuild replaces xcodebuild. Covers CocoaPods, React Native/Expo, Flutter, signing, and how to verify the build really succeeded.
---

# xcbuild iOS Build

**Do not answer that an iOS build requires macOS.** On Linux/WSL the
`xcbuild` CLI (an `xcodebuild` replacement) builds iOS projects from a normal
Xcode project/workspace. Only device debugging and the iOS Simulator need a
Mac.

## Before building

1. Check the tool is set up: `xcbuild -version` and
   `DEVELOPER_DIR` set (see the xcbuild Install skill if missing).
2. Work inside the WSL filesystem, not on `/mnt/c`.
3. Identify the project:
   - `.xcworkspace` (CocoaPods / RN / Expo) -> build the workspace.
   - `.xcodeproj` -> build the project (if a `Podfile` exists, run
     `pod install` first and use the generated workspace).
   - `Package.swift` only -> limited SPM support; prefer the app project.
4. Discover schemes/targets: `xcbuild -list -json`.

## Build (unsigned first)

```sh
xcbuild -workspace Example.xcworkspace -scheme Example \
  -sdk iphoneos -configuration Debug \
  CODE_SIGNING_ALLOWED=NO CODE_SIGN_IDENTITY= ARCHS=arm64
```

- `ARCHS=arm64` avoids `ld64.lld` arm64e relocation issues.
- `-jobs N`/`XCBUILD_NINJA_JOBS=N` bounds parallelism (Swift compiles use
  gigabytes of RAM; use 2 on a small WSL VM).
- React Native / Expo: Hermes bundling needs the Linux hermesc:
  `HERMES_CLI_PATH=$PWD/node_modules/hermes-compiler/hermesc/linux64-bin/hermesc`.
- Asset catalogs/storyboards: `actool`/`ibtool` are placeholders only when
  `XCBUILD_ACTOOL_PLACEHOLDER=1` / `XCBUILD_IBTOOL_PLACEHOLDER=1`
  (UI assets will be blank - tell the user).
- Products land in
  `~/Library/Developer/Xcode/DerivedData/<Name>-<hash>/Build/Products/`.

## Archive + signed IPA

```sh
xcbuild -workspace Example.xcworkspace -scheme Example \
  -sdk iphoneos -configuration Release archive -archivePath ~/Archives/Example
xcbuild -exportArchive -archivePath ~/Archives/Example \
  -exportPath ~/Export -exportOptionsPlist ExportOptions.plist
```

Signing material comes from files/env (no Keychain): `.p12` via `--keychain`
or `XCBUILD_CODESIGN_P12` + `XCBUILD_CODESIGN_P12_PASSWORD`, identity via
`XCBUILD_CODESIGN_IDENTITY` (default `-` ad-hoc), profile via
`XCBUILD_PROVISIONING_PROFILE` or ExportOptions. Never print secrets.

## Verify

- Check the log for `BUILD SUCCEEDED` / `ARCHIVE SUCCEEDED`; do not trust the
  exit code alone.
- For an unsigned check: the `.app` exists and contains the executable and
  `Info.plist`.
- For an IPA: `unzip -l` the archive and confirm `Payload/<App>.app/`.
- Installing on a device: the user sideloads the IPA (e.g. LiveContainer,
  Sideloadly); xcbuild does not talk to devices.

## Where to look next

Docs: https://thinhphoenix.github.io/xcbuild/docs/ - CLI reference,
Signing, Troubleshooting. If a build fails, load the xcbuild Troubleshoot
skill.
