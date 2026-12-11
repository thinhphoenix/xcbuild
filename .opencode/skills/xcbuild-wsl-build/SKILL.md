---
name: xcbuild WSL Build
description: Use when building, testing, or fixing compilation of the C++ xcbuild core inside WSL/Linux (CMake/Ninja configuration, git submodules, modern GCC/Clang/CMake compatibility fixes, ctest runs, and smoke commands like -version/-showsdks).
---

# xcbuild WSL Build

Build and verify the C++ core (`facebook/xcbuild`, 2019 snapshot) inside
the WSL2 Arch environment. Relevant TODO phase: `todos/PHASE-2-FOUNDATION.md`.

## Workflow

1. Work inside the WSL filesystem (`~/src/xcbuild`), not `/mnt/c` —
   slow I/O and broken symlinks otherwise. `git submodule update --init`
   first (googletest/linenoise may be uninitialized).
2. Ensure deps: cmake, ninja, gcc/clang, libpng, libxml2, zlib, pkgconf.
   Arch: `clang`/`lld` are in `extra` but may not be installed yet.
3. Configure and build:
   `cmake -Bbuild -G Ninja && cmake --build build`
4. Fix compatibility in this order, recording each failure:
   - CMake 4.x policy minimums (`cmake_minimum_required(VERSION 3.0)`).
   - `-Werror` failures under new GCC/Clang: fix the warning when it is a
     real bug; only relax `-Werror` per-warning with a comment.
   - Old googletest submodule vs new compiler: patch or bump the
     submodule pin deliberately, note it in the phase file.
5. Smoke test: `./build/xcbuild -version`, `./build/xcbuild -usage`,
   then `ctest --test-dir build`. Record baseline failures honestly —
   do not delete or skip tests to make the run green.
6. SDK smoke test (after Phase 1/2 SDK layout exists):
   `DEVELOPER_DIR=<dir> ./build/xcbuild -showsdks` and `-showBuildSettings`.

## Pitfalls

- The binary also installs as `xcodebuild` (symlink/copy alias); do not
  confuse which binary a smoke test exercised.
- Codebase is C++11 with `-fno-rtti -fno-exceptions`; new C++ must
  compile under those flags.
- When a task finishes, tick it in `todos/PHASE-2-FOUNDATION.md` and
  recalculate progress bars (see the TODO.md section in AGENTS.md).
