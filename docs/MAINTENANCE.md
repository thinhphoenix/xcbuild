# Limitations, pins, and maintenance

## Known limitations

- **iOS Simulator unavailable.** The simulator requires macOS; there
  is no simulator run/test. Simulator SDKs are listed by `-showsdks`
  and `-showdestinations` (generic destinations only), and
  `ARCHS=arm64` overrides are used for device builds because
  `ld64.lld` mishandles arm64e ObjC relocations in some pod objects.
- **`actool` / `ibtool` are placeholders.** Real `.car` and `.nib`
  compilation are proprietary Apple formats and are not implemented.
  With `XCBUILD_ACTOOL_PLACEHOLDER=1` / `XCBUILD_IBTOOL_PLACEHOLDER=1`
  the shim emits empty placeholder outputs (loudly warned at build
  time) so builds complete; storyboard UI and asset catalogs are
  blank in the resulting apps. Without the env vars the tools fail
  loudly, never emitting wrong output silently.
- **`codesign` signs thin 64-bit Mach-O only.** Fat/universal binaries
  are rejected with an explicit error. Ad-hoc and certificate (`.p12`,
  openssl CMS) signing, entitlements, CodeResources generation, and
  `--verify` are implemented; `XCBUILD_CODESIGN_PLACEHOLDER=1`
  retains the old no-op mode for flows that only need a build to
  complete (e.g. the Flutter tool's assemble step).
- **Swift Package Manager is unsupported** (xcbuild has no SPM
  resolver). Flutter's template therefore disables SPM in favor of
  CocoaPods; pure-SPM projects (newer Capacitor/RN majors) are out of
  scope for the pinned fixtures.
- **Flutter is Debug-only.** Profile/Release AOT snapshots need
  `gen_snapshot_arm64`, a Mach-O binary that cannot run on Linux.
  Debug builds (kernel snapshot via the Dart frontend server) work.
- **Hermes bundling needs the Linux hermesc**: pass
  `HERMES_CLI_PATH=<ws>/node_modules/hermes-compiler/hermesc/linux64-bin/hermesc`
  as a build-setting override (RN's script prefers the macOS binary).
- Export signing identity resolution is env-driven on Linux
  (`XCBUILD_CODESIGN_P12`, `XCBUILD_CODESIGN_IDENTITY`,
  `XCBUILD_PROVISIONING_PROFILE`); see `todos/PHASE-8-CODESIGN-IPA.md`.
  There is no Keychain.
- Cosmetic: SDKs may be listed twice by `-showsdks` (duplicate SDK
  alias entries from the extracted tree).

## Pinned versions

| Component | Pin |
|---|---|
| Xcode (SDK source) | 27.3 Release Candidate, `Xcode_27.3_Release_Candidate.xip`, SHA-256 `7307a3ab8971f034b243b66acec488dfa7d783c64338aed7f85bbd4236ee93b0` |
| Swift (Linux) | 6.4.4 (`swift-6.4.4-RELEASE-ubuntu24.04`), matching the SDK's Apple Swift |
| Flutter | 3.50.3 stable (Dart 3.14.3) |
| React Native | 0.89.0 (CLI 21.1.2, react 19.3.0) |
| Capacitor | 7.6.11 (last CocoaPods-based major) |
| CocoaPods | 1.17.0 (system gem, non-root user) |

## Apple SDK license note

Extracted Xcode SDKs/toolchains are under Apple's Xcode license
(personal/research use). Do not redistribute them, and never commit
`.xip` files, extracted SDKs, `.p12` certificates, provisioning
profiles, or passwords to this repository.

## Upgrade procedure (new Xcode pin)

1. Self-download the new `.xip` with your Apple ID; verify its
   SHA-256 against the publisher's hash and record the new pin above.
2. Re-extract with `tools/sdk-extract` into a fresh devdir; do not
   reuse a devdir extracted from a different Xcode.
3. Re-assemble the shim devdir (`tools/toolchain-shim/assemble-devdir.sh`).
   If the SDK's Swift version changed, update the Linux Swift
   toolchain to the matching release — the frontend rejects
   mismatched SDKs, and the `swiftc` shim derives its `-resource-dir`
   from the SDK path, so both must move together.
4. Re-sync `Specifications/` into the extracted devdir's
   `Library/Xcode/Specifications/` if you changed specs.
5. Rebuild xcbuild + shim, run `ctest`, then the full acceptance
   matrix (`scripts/acceptance.sh --clean`) and record results in the
   active phase file before committing.
