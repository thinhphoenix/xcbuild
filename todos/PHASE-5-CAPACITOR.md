# Phase 5: Capacitor

Progress: ░░░░░░░░░░░░░░ 0% (0/4)

Goal: a pinned Capacitor sample builds (unsigned) through the drop-in `xcodebuild`/`xcrun` shims on Linux.

- [ ] Pin a Capacitor sample app (fixed version) as a test fixture in the repo
- [ ] Make `pod install` work on Linux for the generated `ios/` project (CocoaPods/Ruby), or document the exact workaround/shim required
- [ ] Ensure the Rust drop-in `xcodebuild`/`xcrun` shims on `PATH` satisfy Capacitor scripts (`cap sync` / build)
- [ ] Build the Capacitor sample as an unsigned `.app` via the `xcbuild` workspace; verify bundle contents
