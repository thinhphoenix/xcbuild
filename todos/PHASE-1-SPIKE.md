# Phase 1: Spike Feasibility

Progress: ██████████████ 100% (6/6)

Goal: de-risk the whole plan first. Each spike is throwaway Python/shell if needed; decide go/no-go per language before committing months. Language decision (hybrid): keep the C++ core, new long-lived components will be Rust (later phases).

- [x] Download a pinned Xcode `.xip` via Apple ID (self-download); record version + checksum
- [x] Spike S1: extract `.xip` on Linux (xar/cpio or Python) and locate `iPhoneOS.platform` + SDKs; document the exact commands used
- [x] Spike S2: Linux clang + `ld64.lld` compile and link a hello Mach-O `arm64-apple-ios` binary calling Foundation; verify with `file`/`llvm-objdump`
- [x] Spike S3: Swift-on-Linux `swiftc` cross-compile a hello Swift file targeting `arm64-apple-ios` against the extracted SDK; record working flags and blockers
- [x] Spike S4: point `DEVELOPER_DIR` at a fabricated tree (extra platforms/toolchains via `XCSDK_CONFIGURATION_PATH`) and run `xcbuild -showsdks` / `-showBuildSettings` on trivial project
- [x] Write spike report with go/no-go per language (ObjC/C, Swift) plus fallback scope if a spike fails

## Spike notes

- Pinned file: `Xcode_27.3_Release_Candidate.xip` (2.0 GB), downloaded by the user from Apple.
  SHA-256: `7307a3ab8971f034b243b66acec488dfa7d783c64338aed7f85bbd4236ee93b0`.
  Xcode version from `version.plist`: 27.3 (CFBundleVersion 25500.43.5, build 27C47).
- S1 method (WSL Arch): `bsdtar -xOf <file>.xip Content` reads the xar container
  (entries `Content` + `Metadata`). `Content` is a pbzx stream: 12-byte file header,
  then chunk headers of two big-endian u64 (uncompressed size, compressed size);
  decompressed chunks are 16 MiB; a chunk with equal sizes is stored raw.
  Python `lzma` decompresses XZ chunks into `payload.cpio` (625 chunks:
  2,072,500,088 B compressed -> 10,472,099,840 B). GNU `cpio` reads Apple's
  cpio variant fine and selectively extracted `iPhoneOS.platform` (537M),
  `MacOSX.platform` (1.3G), iPhoneSimulator `Info.plist`, `version.plist`,
  `ToolchainInfo.plist` (Identifier `com.apple.dt.toolchain.XcodeDefault`).
  Found 10 platforms; SDKs include `iPhoneOS27.3.sdk`/`iPhoneOS.sdk`,
  `MacOSX27.3.sdk`/`MacOSX.sdk`, simulator SDKs.
- Scratch area (not in repo): `~/spike/xip/` in WSL. The reference toolchain-provided
  zips in `~/Downloads` are NOT used (independence decision).
- Apple odc cpio hardlink semantics (found the hard way): every entry has a
  full-size data block in the stream, but only the FIRST occurrence of an
  inode carries real data; later occurrences carry a `NULLcanary` + zeros
  block. GNU cpio and bsdtar both produce canary files for those later
  paths (12,438 files in iPhoneOS+MacOSX platforms). The Rust extractor
  (Phase 2) must resolve this: track (dev,ino) groups whole-archive and
  materialize later paths from the first occurrence's data, even when the
  carrier path is outside the requested subtree (e.g. iPhoneOS
  `Foundation.h` data lives in the MacOSX SDK `Versions/C/Headers/` entry).
  Spike fix applied to the extracted tree in `~/spike/xip/full`
  (5,540 inode groups repaired from `payload.cpio`, 0 missing carriers).
  Odc header: 76 bytes, magic `070707`, octal fields dev/ino/mode/uid/gid/
  nlink/rdev (6 each), mtime (11), namesize (6), filesize (11); NO padding
  anywhere (name and data are contiguous).
- S2 result (PASS): Arch clang 23.1.5 + `ld64.lld` 23.1.5.
  `clang --target=arm64-apple-ios27.3 -isysroot <iPhoneOS.sdk> -c hello.m`
  -> Mach-O arm64 object. Direct link
  `ld64.lld -arch arm64 -platform_version ios 27.3 27.3 -syslibroot <sdk> -lSystem -framework Foundation`
  -> Mach-O 64-bit arm64 PIE executable (verified via `file`/`llvm-objdump`).
  Note: clang driver link via `-fuse-ld=ld64.lld` did not pass
  `-arch`/`-platform_version`; the shim must inject them (or call
  `ld64.lld` directly in the spec-translated invocation).
- S3 result (FAIL — version mismatch, not a dead end): official Swift
  6.4 Linux toolchain does not exist yet (download.swift.org returns 404
  for 6.4 ubuntu22.04/24.04). Swift 6.2.3 ubuntu24.04 tarball downloads
  and runs on Arch, but its frontend rejects the Xcode 27.3 SDK:
  "this SDK is not supported by the compiler (the SDK is built with
  'Apple Swift version 6.4.4', while this compiler is 'Swift version
  6.2.3')". Decision options: (a) keep the 27.3 pin and gate Phase 4
  (Swift) on the Swift 6.4 Linux release — ObjC/C phases proceed now;
  (b) re-pin to Xcode 26.x (Swift 6.2) where a matching Linux swiftc
  exists. Recommend (a) unless Swift-first delivery is required.
- S4 result (PASS): fabricated `DEVELOPER_DIR` (symlinks: `Platforms/` and
  `Toolchains/` into the extracted Xcode 27.3 tree, `Library/Xcode/Specifications`
  into this repo's bundled `Specifications/`). Xcode 27 no longer ships
  `.xcspec` files (compiled into binaries), so the bundled snapshot is the
  spec source; it lacked ProductType specs, so minimal
  `Specifications/ProductType/com.apple.product-type.*.xcspec` files were
  authored (application/framework/static+dynamic library/bundle/unit-test/tool).
  `xcbuild -showsdks` lists all 27.3 SDKs (versioned+unversioned aliases
  appear duplicated — cosmetic, dedupe later). `-showBuildSettings` on a
  minimal ObjC project computes `SDKROOT`, `IPHONEOS_DEPLOYMENT_TARGET=27.3`,
  `FULL_PRODUCT_NAME=App.app` correctly. Unhandled new plist keys in SDK
  metadata only produce warnings.

## Spike report / go-no-go

- **ObjC/C: GO.** S1 (pbzx + Apple odc cpio extraction with first-carrier
  hardlink resolution), S2 (clang + ld64.lld compile/link a Foundation
  Mach-O executable), and S4 (xcbuild built in WSL reads the extracted
  SDK and computes settings) all pass. Phase 3 MVP is feasible as planned.
- **Swift: NO-GO for now under the Xcode 27.3 pin.** S3 failed only on
  version matching (SDK needs Apple Swift 6.4.4; latest Swift Linux
  toolchain is 6.2.3). Options: wait for the Swift 6.4 Linux release
  (Phase 4 stays gated; no other phase depends on it), or re-pin to
  Xcode 26.x (Swift 6.2) if Swift-first delivery becomes required.
- **Extractor requirement (Phase 2, Rust):** must implement the pbzx
  chunk reader and the odc hardlink semantics above (first occurrence
  carries data; later occurrences carry full-size `NULLcanary` blocks to
  skip and materialize from the carrier, even across subtrees).
  GNU cpio/bsdtar alone are NOT sufficient.
- Remaining known gaps for later phases: `actool`/`ibtool` proprietary
  formats, modern spec drift beyond the minimal ProductType specs,
  duplicate SDK aliases in listings.
