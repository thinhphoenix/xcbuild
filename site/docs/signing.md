---
title: Signing
---

# Signing and IPA export

The `codesign` shim (Rust) signs thin 64-bit Mach-O binaries on Linux; there
is no Keychain, so signing material comes from files and environment
variables.

## Certificate and identity

```sh
xcbuild ... CODE_SIGN_IDENTITY="Apple Development" \
  OTHER_CODE_SIGN_FLAGS="--keychain certificate.p12"
```

or through the environment:

| Variable | Meaning |
|---|---|
| `XCBUILD_CODESIGN_P12` | `.p12` certificate (with its private key) |
| `XCBUILD_CODESIGN_P12_PASSWORD` | Password of the `.p12` |
| `XCBUILD_CODESIGN_IDENTITY` | Identity to sign with (default `-`, ad-hoc) |
| `XCBUILD_PROVISIONING_PROFILE` | `.mobileprovision` used when exporting |

## Exporting an archive

```sh
xcbuild -workspace Example.xcworkspace -scheme Example \
  -sdk iphoneos -configuration Release archive -archivePath ~/Archives/Example

xcbuild -exportArchive -archivePath ~/Archives/Example \
  -exportPath ~/Export -exportOptionsPlist ExportOptions.plist
```

`ExportOptions.plist` supports the `method` key (`app-store-connect`,
`release-testing`, `enterprise`, `debugging`, and the older names) plus
signing options such as `teamID`, `signingCertificate` and
`provisioningProfiles`. The exported `.ipa` contains the signed app with
entitlements and an embedded provisioning profile.

## Verifying

```sh
codesign --verify --deep --strict Payload/Example.app
codesign -d --entitlements :- Payload/Example.app
```

## Placeholder mode

`XCBUILD_CODESIGN_PLACEHOLDER=1` keeps the old no-op behaviour for flows that
only need the build to finish (for example Flutter's assemble step). Without
it, real signing is the default.
