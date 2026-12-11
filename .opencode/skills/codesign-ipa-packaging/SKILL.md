---
name: Codesign + IPA Packaging
description: Use when implementing or debugging codesign (ad-hoc and .p12/provisioning-profile signing), entitlements, Mach-O CodeSignature blobs, the archive/export flow, or .ipa packaging (Payload structure, embedded frameworks, SwiftSupport) in Rust.
---

# Codesign + IPA Packaging

Rust components that replace Apple's `codesign` and the packaging half
of `xcodebuild archive`/`-exportArchive`. Relevant TODO phase:
`todos/PHASE-8-CODESIGN-IPA.md`. In the C++ core,
`Libraries/xcdriver/Sources/Driver.cpp` currently only warns
"export archive not implemented" — wire the real flow to the Rust tool.

## Order of work

1. **Ad-hoc signing first**: sign Mach-O without a certificate so the
   pipeline works end-to-end before real signing exists.
2. **Real signing**: `.p12` (private key + certificate via OpenSSL.pem
   parsing in Rust) + `.mobileprovision` -> `embedded.mobileprovision`,
   entitlements embedding, CMS signature inside the CodeSignature
   superblob (SHA-1 + SHA-256 code/requirements/data hashes).
3. **Sealing**: generate `_CodeSignature/CodeResources` for the bundle
   resources so verification passes.
4. **Packaging**: `Payload/<App>.app` (+ embedded `Frameworks/`,
   SwiftSupport for Swift builds) zipped as `.ipa`; minimal
   archive/export honoring `ExportOptions.plist` method
   (development / app-store-connect / enterprise / ad-hoc).

## Safety rules

- Never commit certificates, `.p12` files, provisioning profiles, or
  passwords. Signing material lives in a local-only `keychain/` folder
  (project or user level), gitignored.
- The shim must accept the common `codesign` CLI shapes the build specs
  and framework scripts use (`-f -s <identity> --entitlements ...`,
  `--verify`, `--display`), with macOS-compatible exit codes.
- Fail loudly on missing identity/profile; never silently produce an
  ad-hoc-signed binary when a named identity was requested.

## Verification

- Sign the Phase 3/4 sample `.app`, package `.ipa`, check zip structure
  and that `codesign --verify` (the shim itself, from a clean state)
  passes. Installing on a real device is the out-of-band acceptance
  check for Phase 9's matrix, not part of the shim's own tests.
- Tick the phase task and recalculate progress bars (AGENTS.md TODO.md
  section) after each verified step.
