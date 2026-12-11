# Phase 3: ObjC/C MVP

Progress: ██████████████ 100% (6/6)

Goal: unsigned ObjC/C iOS `.app` built end-to-end by `xcbuild` on Linux via a Rust shim toolchain (Mach-O binaries from Xcode cannot run on Linux).

- [x] Create Rust shim toolchain dir (`Toolchains/<name>.xctoolchain/usr/bin`): `clang`/`clang++` wrappers onto Linux clang with `--target arm64-apple-ios...`, `-isysroot` and filtering of Apple-only flags Linux clang rejects
- [x] Linker shim: clang driver + `ld64.lld`, including `-filelist` handling; verify on sample objects before wiring into `xcbuild`
- [x] LLVM tool shims: `libtool` -> `llvm-ar`, `lipo` -> `llvm-lipo`, `dsymutil`/`strip`/`nmedit` -> `llvm-*` equivalents
- [x] Plist tool shims: `plutil`/`PlistBuddy` equivalents in Rust (binary + XML plist read/write)
- [x] Stub `actool`/`ibtool` with a loud failure (never silent wrong output) for MVP; document the limitation
- [x] Build unsigned ObjC/C sample `.app` (`CODE_SIGNING_ALLOWED=NO`); verify Mach-O arm64, `Info.plist`, and correct framework linkage (UIKit/Foundation)

## MVP notes

- Shim implementation: `tools/toolchain-shim/` (Rust multicall binary,
  dispatch on argv0) + `assemble-devdir.sh` builds a shim DEVELOPER_DIR
  (Platforms/specs/toolchain metadata from the extracted tree, only
  Linux wrappers in `Toolchains/*/usr/bin`).
- clang compile translation: drop `-arch`, inject
  `--target=<arch>-apple-<platform><ver>` from `-m<platform>-version-min`;
  drop `-ivfsstatcache`. Link translation: direct `ld64.lld` with
  `-syslibroot`, `-platform_version` synthesized, `-filelist` expanded,
  `-fobjc-link-runtime` expanded to `-lobjc -framework Foundation
  -framework CoreFoundation`, implicit `-lSystem` appended for
  non-relocatable Apple links, clang-only flags dropped.
- Host tool resolution searches `/usr/sbin` then `/usr/bin` and candidate
  names (Arch ships `dsymutil`, not `llvm-dsymutil`; no `llvm-nmedit`
  exists in Arch's llvm package — `nmedit` shim will fail loudly there).
- Fixture: `tests/fixtures/HelloObjC/` (explicit `ARCHS=arm64` —
  modern Xcode supplies this from platform specs that no longer exist
  as files; authoring platform specs is future work).
- ProductType specs gained standard defaults (`EXECUTABLE_PATH`,
  `WRAPPER_NAME`, `INFOPLIST_PATH`, `FRAMEWORKS_FOLDER_PATH`) without
  which link/info-plist output paths resolve empty.
- Verified end-to-end: `xcbuild -project Hello.xcodeproj -target App
  -sdk iphoneos -configuration Debug CODE_SIGNING_ALLOWED=NO` with the
  shim DEVELOPER_DIR -> **BUILD SUCCEEDED**. Output `App.app/App` is a
  Mach-O arm64 PIE executable linked to libobjc, Foundation,
  CoreFoundation, libSystem; `App.app/Info.plist` is a binary plist with
  build settings expanded (`com.example.hello`). Also unit-checked via
  symlinks: clang compile, clang link, libtool static, plutil
  lint/convert binary1, PlistBuddy Set, actool stub exit 1.
- Known cosmetic issue: Resources phase also copies `Info.plist` to the
  products dir root (`<Products>/Info.plist`) in addition to the
  processed copy inside the bundle.
