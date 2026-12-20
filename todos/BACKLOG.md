# Backlog

Deferred ideas, not counted in the phase progress. Pull one into a phase file
when it is picked up.

## Flutter AOT (deferred 20/12)

- **Ship a Linux-host arm64 `gen_snapshot`** so Flutter Profile/Release
  builds work out of the box: build it from the Flutter engine source
  (host Linux, target iOS defines, `--runtime-mode=profile`), run it under
  qemu-aarch64, and install it as `ios-profile/gen_snapshot_arm64` (and the
  release variant) via a wrapper. The approach is proven (a Profile Flutter
  app ran on an iPhone) but the engine checkout was cleaned up; it needs a
  fresh `gclient sync` + build (hours) and adds a large binary to the
  tarball. Alternative: document the macOS/CI AOT path.

## Device support (deferred 19/12)

- **Install / run / logs on a USB-connected iPhone**, like other
  Xcode-compatible toolchains (`--install`, device install, run with
  logs, on-device test):
  - usbmuxd relay on WSL (iPhone plugged into Windows, no usbipd), or
    usbmuxd directly on Linux.
  - `xcbuild install` action: build, sign and install the product.
  - `xcrun devicectl`-style device listing (paired with `xcrun`).
  - On-device test execution is a later step (needs XCTest runner on device).
  This is out of the current locked scope (core build only); revisit after
  the Ninja-default build path is stable.

## Diagnostics (deferred 19/12)

- **`xcbuild doctor`**: check `DEVELOPER_DIR`, SDK/toolchain discovery,
  shim version, `ninja`/`ccache`/Linux `swiftc`, macro plugins, writable
  DerivedData, and fix/update what it can (useful for support and CI).
