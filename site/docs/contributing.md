---
title: Contributing
description: "How to build and test xcbuild (CMake/Ninja C++ core, Rust shim) and the library overview for contributors."
---

This is a fork of Facebook's xcbuild, maintained at
[thinhphoenix/xcbuild](https://github.com/thinhphoenix/xcbuild), focused on
building iOS projects on Linux (and WSL). Contributions are welcome: open an
issue if you run into problems, and pull requests are great too.

## Getting Started

To learn about xcbuild, start with the technical overview below. Each library
is documented in its `Headers` directory, with both module and API
documentation.

## Building and testing

The C++ core builds with CMake + Ninja (any C++11 compiler):

```sh
cmake -B build -G Ninja
cmake --build build
ctest --test-dir build
```

The Rust components under `tools/` build with cargo:

```sh
cargo build --release --manifest-path tools/toolchain-shim/Cargo.toml
cargo build --release --manifest-path tools/sdk-extract/Cargo.toml
```

To actually build iOS projects on Linux you also need an extracted Xcode SDK
and the shim toolchain assembled into a `DEVELOPER_DIR`; see
[`docs/WSL-SETUP.md`](https://github.com/thinhphoenix/xcbuild/blob/master/docs/WSL-SETUP.md) and
[`docs/MAINTENANCE.md`](https://github.com/thinhphoenix/xcbuild/blob/master/docs/MAINTENANCE.md).

`scripts/acceptance.sh` builds every pinned sample project (ObjC, Swift,
Capacitor, React Native, Flutter) unsigned and then archives + exports a
signed `.ipa`; `scripts/install.sh` installs a release tarball or builds from
source.

## Overview

To make xcbuild useful as more than just a build tool, it's built as a
collection of libraries. Each of these libraries has its headers under
`Headers` and `PrivateHeaders`, source code under `Sources`, and unit tests
under `Tests`. Under `Tools` (now `tools/`) are the executables that use the
xcbuild libraries, including `xcbuild` itself.

Shared components:

 - `ext`: Standard library extensions from the future.
 - `plist`: Reader, writer, and model for ASCII, binary, and XML property lists.
 - `libutil`: Common utilities and platform abstractions.
 - `process`: Process launching and parameter abstraction.
 - `graphics`: Image loading, color conversion, and serialization.

Build components:

 - `ninja`: Generator for Ninja build files.
 - `dependency`: Parse dependency info from various tools.
 - `pbxsetting`: Build setting parsing, levels, and resolution.
 - `xcsdk`: Loads the available platforms, SDKs, and toolchains in a developer root.
 - `pbxspec`: Parses available build settings, tools, and file types into strongly-typed structures.
 - `pbxproj`: Parses project files into strongly-typed structures.
 - `xcworkspace`: Parses workspaces into strongly-typed structures.
 - `xcscheme`: Parses schemes into strongly-typed structures.
 - `builtin`: Built-in tools used for building, like file copying and validation.
 - `pbxbuild`: Performs the build. Made up of a number of subcomponents:
   - `Build`: Top-level context for the scheme, targets, and action for a build.
   - `Target`: Creates the build environment and settings for each target.
   - `Phase`: Implementations for the various build phases (compile, link, copy, etc).
   - `Tool`: Tool implementations for generating command line invocations.
 - `xcformatter`: Build log formatting styles.
 - `xcexecution`: Build execution engines.
 - `xcdriver`: Parses command line options and drives the build.

Asset components:

 - `xcassets`: Parses asset catalogs into strongly-typed structures.
 - `libbom`: Reads and writes standard BOM archives.
 - `libcar`: Reads and writes asset archives within a BOM.
 - `acdriver`: Parses command line options and compiles asset catalogs.

Linux tooling (not part of the original xcbuild):

 - `tools/toolchain-shim`: Presents Apple build tools (clang, ld, libtool,
   plutil, codesign, ...) backed by Linux clang/lld/LLVM and the Swift
   toolchain, so unmodified Xcode projects can build on Linux.
 - `tools/sdk-extract`: Extracts an Xcode `.xip` into a usable SDK tree.
 - `Specifications/`: The `.xcspec` tool descriptions the driver reads.
 - `patches/`: Minimal compatibility patches for third-party pods, applied
   automatically by xcbuild at build time (or by
   `scripts/apply-patches.sh <project-root>`).

## Style

C++ can be complex, so xcbuild tries to stick with a reasonable subset modeled
after Swift, Rust, and other modern languages. Prefer immutable structures and
classes. Prefer passing by const reference, and avoid non-const references.
Templates are avoided when possible. Exceptions and RTTI are not used.

## Code of Conduct

See [`CODE_OF_CONDUCT.md`](https://github.com/thinhphoenix/xcbuild/blob/master/CODE_OF_CONDUCT.md). By participating, you are
expected to honor it.

## License

By contributing to xcbuild you agree that your contributions will be licensed
under its BSD license (see [`LICENSE`](https://github.com/thinhphoenix/xcbuild/blob/master/LICENSE)).
