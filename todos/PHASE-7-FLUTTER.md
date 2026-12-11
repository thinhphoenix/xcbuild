# Phase 7: Flutter

Progress: ░░░░░░░░░░░░░░ 0% (0/4)

Goal: a pinned Flutter sample builds (unsigned) on Linux despite the Flutter tool's macOS gate. Hardest framework phase.

- [ ] Pin a Flutter sample (fixed version) as a test fixture
- [ ] Find and document a non-macOS path to produce `ios/Runner.xcworkspace` (bypass the Flutter tool macOS gate)
- [ ] Link the Flutter engine XCFramework and Dart AOT snapshot steps through the shims; document workarounds
- [ ] Build the Flutter sample as an unsigned `.app`; verify Mach-O binary and `flutter_assets` are embedded
