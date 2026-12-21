# Backlog

Deferred ideas, not counted in the phase progress. Pull one into a phase file
when it is picked up.

Out of scope: native Windows builds (without WSL). WSL2 is the supported
Windows path; the Scoop package is only a launcher.

## Device support (deferred 19/12)

- **Install / run / logs on a USB-connected iPhone**, like other
  Xcode-compatible toolchains (`--install`, device install, run with
  logs, on-device test):
  - usbmuxd relay on WSL (iPhone plugged into Windows, no usbipd), or
    usbmuxd directly on Linux.
  - `xcbuild install` action: build, sign and install the product.
  - `xcrun devicectl`-style device listing (paired with `xcrun`).
  - On-device test execution is a later step (needs XCTest runner on device).

## Asset and signing placeholders

- **`actool`**: at least app icons (including iOS 18+ light/dark/tinted
  variants) and launch screens, so apps get real `Assets.car` entries instead
  of the empty placeholder. Full `.car` support is Apple-proprietary.
  Reference for documented behaviour: xtool 2.0.0-beta.5 ships an emulated
  actool - read its docs/behaviour, never copy its code or binaries.
- **`ibtool`**: real `.storyboard`/`.xib` compilation is proprietary; consider
  a minimal valid placeholder instead of the current empty `.nib`.
- **`codesign`**: fat/universal Mach-O support (currently thin 64-bit only).

## Swift Package Manager

- Package plugins and macros, executable products, and package resource
  bundles (the `pbxbuild::SwiftPackage` engine covers the rest).
  Direction to study: xtool 2.0.0-beta.5 links libSwiftPM directly for full
  package resolution (documented behaviour only, no code reuse).

## Performance

- **Ninja incremental builds still rerun ~553 actions** after a successful
  build; find the remaining dirty sources so a no-op build is actually free.

## Utilities

- **`xcbuild doctor`**: check `DEVELOPER_DIR`, SDK/toolchain discovery,
  shim version, `ninja`/`ccache`/Linux `swiftc`, macro plugins, writable
  DerivedData, and fix/update what it can (useful for support and CI).
- **Localization import/export** (`-exportLocalizations`/`-importLocalizations`)
  are stubs in the driver. String catalogs (`.xcstrings`) are the modern
  format; xtool 2.0.0-beta.5 emulates `xcstringstool` - documented behaviour
  as a reference, no code reuse.

## More stacks

Each stack needs a pinned fixture before it counts as supported: Unity,
Godot, Kotlin Multiplatform / Compose, .NET MAUI, Cordova, .NET for iOS.
