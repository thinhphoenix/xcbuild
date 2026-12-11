# Phase 8: Codesign + IPA

Progress: ██████████████ 100% (4/4)

Goal: signed, installable `.ipa` output (Rust components). Replaces the current `export archive not implemented` stub path.

- [x] Implement Rust `codesign` shim: ad-hoc signing of Mach-O (`.app`, frameworks, dylibs)
- [x] Implement `.p12` + provisioning profile signing: entitlements, CMS signature, `embedded.mobileprovision`
- [x] Implement minimal archive/export flow (replace `Driver.cpp` stubs) for the pinned `ExportOptions.plist` methods
- [x] Package signed `.ipa` (`Payload/<App>.app`, Frameworks, SwiftSupport); verify structure and `codesign verify` passes

## Notes

- `codesign` shim (Rust, real implementation; the env-gated placeholder
  mode remains for the Flutter tool flow): thin 64-bit Mach-O signing
  with CodeDirectory v0x20400 (SHA-256 page hashes, special slots for
  info/entitlements/resource-directory), optional entitlements blob,
  and a detached CMS signature over the CodeDirectory produced with
  the system `openssl cms`. Identity material comes from a `.p12`
  (`--keychain <file>.p12` or `XCBUILD_CODESIGN_P12`, password via
  `XCBUILD_CODESIGN_P12_PASSWORD`); identity `-` is ad-hoc, `*` accepts
  the sole certificate. Team id from the certificate OU, overridden by
  the provisioning profile's `TeamIdentifier` (CMS-extracted via
  openssl). Bundle signing recurses into Frameworks/PlugIns, generates
  `_CodeSignature/CodeResources` (files/files2 SHA-1/SHA-256 hashes),
  and reuses/grows the existing `LC_CODE_SIGNATURE` allocation.
  `--verify` (hashes + CMS via openssl) and `-d` display are
  implemented; fat binaries are rejected loudly (our links are thin).
- Export flow in xcbuild: `archive` action builds then packages
  Products/Applications/<App>.app into `<name>.xcarchive` with an
  archive Info.plist; `-exportArchive` reads ExportOptions.plist
  (method/teamID/signingStyle/provisioningProfiles/signingCertificate),
  stages Payload/<App>.app, embeds the selected provisioning profile,
  extracts its Entitlements for signing, signs via the toolchain
  codesign, verifies `--deep`, and zips with `ditto -c -k` (new zip
  mode in the shim). Identity resolution: signingCertificate ->
  `XCBUILD_CODESIGN_IDENTITY` -> `*` when a .p12 is configured -> `-`
  (ad-hoc, with a loud warning). The pinned method used for
  verification is `development`; other method strings take the same
  path (signing material determines the actual signature).
- Verified end-to-end on the HelloSwift fixture: archive -> export
  (cert + profile) -> `App.ipa` contains Payload/App.app with
  embedded.mobileprovision, entitlements slot in the superblob
  (0x5), CMS signature slot (0x10000); `codesign --verify --deep`
  passes on the extracted bundle, and tampering with a signed page
  is detected. Exit codes adopted here: 64 usage, 65 build/export
  failure, 66 archive/plist/profile not found.
- `ditto -c -k` zip writer in the shim (deflate via flate2, symlink
  entries, unix modes, CRC-32) — also generally useful for packaging.
