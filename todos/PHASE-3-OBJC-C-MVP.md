# Phase 3: ObjC/C MVP

Progress: ░░░░░░░░░░░░░░ 0% (0/6)

Goal: unsigned ObjC/C iOS `.app` built end-to-end by `xcbuild` on Linux via a Rust shim toolchain (Mach-O binaries from Xcode cannot run on Linux).

- [ ] Create Rust shim toolchain dir (`Toolchains/<name>.xctoolchain/usr/bin`): `clang`/`clang++` wrappers onto Linux clang with `--target arm64-apple-ios...`, `-isysroot` and filtering of Apple-only flags Linux clang rejects
- [ ] Linker shim: clang driver + `ld64.lld`, including `-filelist` handling; verify on sample objects before wiring into `xcbuild`
- [ ] LLVM tool shims: `libtool` -> `llvm-ar`, `lipo` -> `llvm-lipo`, `dsymutil`/`strip`/`nmedit` -> `llvm-*` equivalents
- [ ] Plist tool shims: `plutil`/`PlistBuddy` equivalents in Rust (binary + XML plist read/write)
- [ ] Stub `actool`/`ibtool` with a loud failure (never silent wrong output) for MVP; document the limitation
- [ ] Build unsigned ObjC/C sample `.app` (`CODE_SIGNING_ALLOWED=NO`); verify Mach-O arm64, `Info.plist`, and correct framework linkage (UIKit/Foundation)
