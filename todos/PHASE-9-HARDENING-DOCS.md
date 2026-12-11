# Phase 9: Hardening + Docs

Progress: ░░░░░░░░░░░░░░ 0% (0/4)

Goal: Xcode-compatible equivalence proven by the acceptance matrix, reproducible from a clean WSL setup. Out of scope (locked): VS Code extension, `App Store tooling`, MCP servers, on-device debugging, simulator run/test.

- [ ] Add/verify common `xcodebuild` query surface and exit-code conventions (64 usage / 65 build failure / 66 not found): `-list -json`, `-showBuildSettings`, `-showsdks`, `-showdestinations`, `xcrun --show-sdk-path`, `codesign` verify
- [ ] Acceptance matrix script: builds every pinned sample (ObjC, Swift, Capacitor, React Native, Flutter) unsigned first, then signed `.ipa`; reports pass/fail per row
- [ ] Clean-environment regression: from-scratch WSL setup script/README section reproduces a full build; run it and record results
- [ ] Document limitations + maintenance: simulator unavailable, `actool`/`ibtool` status, pinned Xcode SDK version and upgrade procedure, Apple SDK license note
