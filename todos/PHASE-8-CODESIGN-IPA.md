# Phase 8: Codesign + IPA

Progress: ░░░░░░░░░░░░░░ 0% (0/4)

Goal: signed, installable `.ipa` output (Rust components). Replaces the current `export archive not implemented` stub path.

- [ ] Implement Rust `codesign` shim: ad-hoc signing of Mach-O (`.app`, frameworks, dylibs)
- [ ] Implement `.p12` + provisioning profile signing: entitlements, CMS signature, `embedded.mobileprovision`
- [ ] Implement minimal archive/export flow (replace `Driver.cpp` stubs) for the pinned `ExportOptions.plist` methods
- [ ] Package signed `.ipa` (`Payload/<App>.app`, Frameworks, SwiftSupport); verify structure and `codesign verify` passes
