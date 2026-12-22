# toolchain-shim

A multicall binary presenting the Apple build tools `xcbuild` expects,
backed by Linux clang/lld/LLVM. Install by symlinking it under tool
names into a shim toolchain's `usr/bin` (see `assemble-devdir.sh`).
Dispatch is by `argv[0]`, busybox-style.

| Shim name | Behaviour |
|---|---|
| `clang`, `clang++`, `cc`, `c++`, `gcc`, `g++` | Compile: drop `-arch`, inject `--target=<arch>-apple-<platform><ver>` derived from `-m<platform>-version-min`, exec system clang. Link: translate args and exec `ld64.lld` directly (`-isysroot`→`-syslibroot`, deployment flag→`-platform_version`, `-filelist` expanded, clang-only flags dropped). |
| `ld` | Same link translation → `ld64.lld`. |
| `libtool` | `-static` → `llvm-ar rcs`; `-dynamiclib`/`-bundle` → `ld64.lld -dylib`. |
| `lipo`, `dsymutil`, `strip`, `nmedit`, `ranlib` | Passthrough to the `llvm-*` equivalents. |
| `plutil` | `plist` crate subset: `-convert xml1/binary1`, `-lint`, `-p`, `-o`. |
| `PlistBuddy` | Subset: `Set`/`Add`/`Delete`/`Print` colon-path commands. |
| `shasum` | SHA-1/224/256/384/512 hashes (`-a <alg>`, files or stdin), matching the Perl `shasum` output build scripts parse (`shasum -a 256`). |
| `swiftc`, `swift` | Execs Linux Swift with `-resource-dir` derived from `-sdk`, adds the SDK's `<swift/bridging>` include, normalizes `-swift-version`, maps Mach-O macro plugins to Linux builds, retries with selective `*-Swift.h` emptying / C++ interop, synthesizes missing module maps, and shadows headers whose ObjC types are only forward-declared (Linux swiftc drops the affected ObjC methods, macOS maps them to `AnyObject`). |
| `codesign` | Real Mach-O signing: ad-hoc or `.p12` CMS, entitlements slot, `-r`/`--deep`/`-v` subsets. Thin binaries only. |
| `actool` | Forwards to the real asset catalog compiler (`libexec/actool`) when installed; env-gated placeholder fallback (`XCBUILD_ACTOOL_PLACEHOLDER=1`), else loud stub. |
| `ibtool` | Forwards to the real NIBArchive storyboard/XIB compiler (`libexec/ibtool`, source: `tools/ibtool`) when installed; env-gated placeholder fallback (`XCBUILD_IBTOOL_PLACEHOLDER=1`), else loud stub. |

## Build & assemble a shim DEVELOPER_DIR

```sh
cargo build --release
tools/toolchain-shim/assemble-devdir.sh \
  <extracted-devdir> <shim-devdir> <repo-root>

export DEVELOPER_DIR=<shim-devdir>
xcbuild -project Hello.xcodeproj -sdk iphoneos CODE_SIGNING_ALLOWED=NO
```

The shim directory must contain **only** these Linux wrappers under
`Toolchains/*/usr/bin` — executable lookup puts toolchain paths before
`PATH`, so a Mach-O clang copied from Xcode would shadow the shim and
fail with "Exec format error".
