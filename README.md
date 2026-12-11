<p align="center"><img src="assets/xcbuild-icon.png" alt="xcbuild icon" width="160"></p>

# xcbuild for Linux (iOS builds without a Mac)

An Xcode-compatible build system for **building iOS projects on Linux/WSL2** —
`.xcodeproj`/`.xcworkspace` builds to unsigned `.app`, then signed `.ipa`,
covering ObjC, Swift, Capacitor, React Native, and Flutter (Debug).

This is a fork of Facebook's [xcbuild](https://github.com/facebook/xcbuild)
(2019 C++ snapshot), extended with a Rust toolchain shim and SDK extractor so
the whole flow runs on Linux: Mach-O SDK binaries never execute here — Linux
clang/lld/Swift consume the extracted Apple SDK headers, `.tbd` stubs, and
specs through a shim `DEVELOPER_DIR`.

**Status: all planned phases complete (44/44 tasks).** The acceptance matrix
(`scripts/acceptance.sh --clean`) builds every pinned sample — HelloObjC,
HelloSwift, Capacitor, React Native, Flutter — unsigned, archives, exports a
signed `.ipa`, and verifies signatures. Details: [`TODO.md`](TODO.md).

## Quick install

Linux / WSL2 (Arch recommended), one line:

```sh
curl -fsSL https://raw.githubusercontent.com/thinhphoenix/xcbuild/master/scripts/install.sh | bash
```

Downloads the release tarball when available, otherwise clones and builds
from source. Installs to `~/.local/xcbuild` and links `xcbuild`,
`xcodebuild`, and `xcrun` into `~/.local/bin`.

Windows (PowerShell, via [Scoop](https://scoop.sh)):

```powershell
scoop install https://raw.githubusercontent.com/thinhphoenix/xcbuild/master/scoop/xcbuild.json
```

The Scoop package is a launcher that forwards to the Linux install inside
WSL (Arch). Set `DEVELOPER_DIR` to your shim devdir (below); signing-related
`XCBUILD_*` variables are forwarded automatically.

You still need your own copy of Xcode: download the pinned `.xip` with your
Apple ID (pin + SHA-256 in [`docs/MAINTENANCE.md`](docs/MAINTENANCE.md)),
extract it on Linux, and point `DEVELOPER_DIR` at the assembled shim devdir:

```sh
~/.local/xcbuild/bin/sdk-extract ~/Downloads/Xcode_27.3_Release_Candidate.xip ~/.local/xcbuild-sdk
bash ~/.local/xcbuild/share/xcbuild/tools/toolchain-shim/assemble-devdir.sh \
  ~/.local/xcbuild-sdk ~/.local/xcbuild-devdir ~/.local/xcbuild/share/xcbuild \
  ~/.local/xcbuild/bin/shim/toolchain-shim
export DEVELOPER_DIR=~/.local/xcbuild-devdir
```

Or set `XCBUILD_XIP=<path>` before running the installer and it does both
steps for you. Full from-scratch setup: [`docs/WSL-SETUP.md`](docs/WSL-SETUP.md).

> Extracted Apple SDKs are under Apple's Xcode license (personal/research
> use). Never redistribute SDKs, `.xip` files, certificates, provisioning
> profiles, or passwords.

## Usage

```sh
# Build a workspace (unsigned)
xcbuild -workspace Example.xcworkspace -scheme Example \
  -sdk iphoneos -configuration Debug CODE_SIGNING_ALLOWED=NO ARCHS=arm64

# Archive, then export a signed .ipa
xcbuild -workspace Example.xcworkspace -scheme Example \
  -sdk iphoneos -configuration Release archive \
  -archivePath ~/Archives/Example
xcbuild -exportArchive -archivePath ~/Archives/Example \
  -exportPath ~/Export -exportOptionsPlist ExportOptions.plist

# Query surface (xcodebuild-compatible, exit codes 64/65/66)
xcbuild -showsdks
xcbuild -list -json
xcbuild -showBuildSettings -json
xcbuild -showdestinations
xcrun --show-sdk-path --sdk iphoneos
codesign --verify --deep Example.app
```

Signing material is provided via a `.p12` (`--keychain` or
`XCBUILD_CODESIGN_P12` + `XCBUILD_CODESIGN_P12_PASSWORD`), identity `-` for
ad-hoc, or `XCBUILD_CODESIGN_IDENTITY`; provisioning profiles via
`XCBUILD_PROVISIONING_PROFILE` or ExportOptions. See
`todos/PHASE-8-CODESIGN-IPA.md`.

## Supported / limitations

Supported: ObjC/C, Swift (Linux Swift 6.4.4 matched to the pinned SDK),
Capacitor 7.6.11, React Native 0.89.0, Flutter 3.50.3 — unsigned `.app`
builds, `archive`, signed `.ipa` export with entitlements/CMS signatures.

Limitations (details in [`docs/MAINTENANCE.md`](docs/MAINTENANCE.md)):

- No iOS Simulator (requires macOS); no device debugging.
- `actool`/`ibtool` are env-gated placeholders — storyboards and asset
  catalogs are blank until real implementations exist.
- Swift Package Manager unsupported; `codesign` handles thin Mach-O only.
- Flutter is Debug-only (AOT `gen_snapshot` is a Mach-O binary).

## Building from source

```sh
git clone https://github.com/thinhphoenix/xcbuild ~/src/xcbuild
cd ~/src/xcbuild
git submodule update --init
cmake -Bbuild -G Ninja
cmake --build build
ctest --test-dir build   # 55/55
cargo build --release --manifest-path tools/toolchain-shim/Cargo.toml
cargo build --release --manifest-path tools/sdk-extract/Cargo.toml
```

Requirements: CMake + Ninja, clang/lld, libpng/libxml2/zlib, Rust (rustup),
Ruby + CocoaPods (non-root user) for fixture generation. See
[`docs/WSL-SETUP.md`](docs/WSL-SETUP.md) for the complete walkthrough.

Keep the C++ core (compatibility fixes only); new long-lived components —
SDK extractor, toolchain shim, `codesign` — are Rust in `tools/`.

## Repository layout

| Path | Contents |
|---|---|
| `Libraries/` | xcbuild C++ core (driver, pbxproj/xcworkspace/xcscheme parsing, executors, specs) |
| `tools/sdk-extract/` | Rust `.xip` → devdir extractor (xar/pbzx/odc cpio) |
| `tools/toolchain-shim/` | Rust multicall shim (clang/ld64.lld translation, swiftc, codesign, ditto, plutil…) + devdir assembly |
| `tests/fixtures/` | Pinned samples: HelloObjC, HelloSwift, CapacitorHello, ReactNativeHello, FlutterHello |
| `scripts/` | `acceptance.sh` (matrix), `install.sh`, `package-release.sh` |
| `docs/` | `WSL-SETUP.md`, `MAINTENANCE.md` |
| `todos/` | Per-phase plans and progress (Phases 1–9, all complete) |

## Credits

Based on Facebook's [xcbuild](https://github.com/facebook/xcbuild) — an
Xcode-compatible build tool documenting and reimplementing the Xcode build
process, licensed under BSD (see [`LICENSE`](LICENSE)). This fork's goal is
Xcode-compatible-style iOS building on Linux; it is a clean-room effort and does
not use reference toolchain code or binaries.
