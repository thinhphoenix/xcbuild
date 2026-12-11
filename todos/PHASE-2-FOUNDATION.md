# Phase 2: Foundation

Progress: ██████████████ 100% (7/7)

Goal: `xcbuild` builds cleanly in WSL and finds the extracted Apple SDK. Core stays C++; fix compatibility only, no rewrite.

- [x] Copy/clone repo into WSL filesystem (`~/src/xcbuild`, not `/mnt/c`); run `git submodule update --init`
- [x] Install WSL deps: cmake, ninja, gcc/clang, libpng, libxml2, zlib, pkgconf; install rustup (for Rust components in later phases)
- [x] Fix modern build errors: CMake 4.x policy (`cmake_minimum_required`), `-Werror` vs new GCC/Clang warnings, old googletest submodule vs new compiler
- [x] Verify baseline: `./build/xcbuild -version` / `-usage` run and `ctest` results recorded (pass or known failures listed)
- [x] Implement production SDK extractor in Rust: `.xip` -> pinned `DEVELOPER_DIR` layout (`Platforms/*.platform/Developer/SDKs/*.sdk`, `Toolchains/*.xctoolchain` with `ToolchainInfo.plist`)
- [x] Verify extractor output: `xcbuild -showsdks` lists `iphoneos`; `-showBuildSettings` returns the correct `SDKROOT`
- [x] Harden `.gitignore`: ignore `*.xip`, extracted SDKs, `keychain/`, `*.p12`, `*.mobileprovision`, `password.properties`, build outputs

## Foundation notes

- Build fixes applied (Windows repo is source of truth; sync `Libraries/`,
  `Specifications/`, `CMakeLists.txt` to `~/src/xcbuild` in WSL before building):
  - `CMakeLists.txt`: minimum 3.5 + policy header order; googletest
    `CMAKE_POLICY_VERSION_MINIMUM=3.5` and per-target
    `-Wno-error=maybe-uninitialized` (third-party demotion only).
  - `Libraries/xcdriver/CMakeLists.txt`: explicit `POST_BUILD` (CMP0175).
  - `<cstdint>` shims in `libutil/Base.h` + `plist/Base.h` (global
    fixed-width using-declarations) and in 11 headers that used
    `uint8_t`/`uint32_t` unqualified; `bom_format.h` uses `<stdint.h>`.
  - `Permissions.h`: `std::uint8_t` base type.
  - `libutil/Base.h`: `ptr_fun`/`not1` replaced with lambdas.
  - `plist/Format/Encoding.cpp`: add `<cstdlib>` for `abort`.
  - `DerivedDataHash.cpp`: `<cstdint>` + using-declarations.
  - `DefaultFormatter.cpp`: range-loop variable deduced with `auto`.
  - `strncpy` -> `memcpy` for exact-length magic writes
    (bom.c, bom_tree.c, Rendition.cpp x2, Writer.cpp x2).
  - Packed-member address warnings (Reader.cpp x2, Writer.cpp): copy
    `identifier_list` into an aligned `std::vector<uint32_t>` via `memcpy`.
- Baseline verified in WSL: full build succeeds;
  `./build/xcbuild -version` prints `xcbuild version 0.1`;
  `ctest` 55/55 passed.
- Phase 1 S4 already proved the fabricated-DEVELOPER_DIR layout with the
  spike extractor (Python pbzx+cipo pipeline + canary repair in
  `~/spike`); the Rust extractor task above productizes it.
- Rust extractor (`tools/sdk-extract/`, flate2 + xz2 only): xar TOC parse
  (offsets are heap-relative), pbzx decode (temp payload next to output,
  NOT /tmp — tmpfs is only 3.9G), odc index + two-pass extraction with
  first-carrier hardlink resolution and hardlink preservation. Verified
  end-to-end on Xcode 27.3 RC `.xip`: 167,527 entries indexed;
  87,686 files + 25,399 hardlinks + 9,462 symlinks written; canary scan
  of the output finds 0 canary files among 82,090 unique inodes;
  `xcbuild -showsdks` and `-showBuildSettings` work against the Rust
  output (`SDKROOT` inside it, deployment target 27.3). 236 spec files
  copied via `--with-specs`.
