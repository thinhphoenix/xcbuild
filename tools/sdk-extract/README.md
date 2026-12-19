# sdk-extract

Extracts a usable `DEVELOPER_DIR` tree (Platforms, Toolchains, specs)
from an Apple Xcode `.xip` installer on Linux — no macOS tools involved.

## Usage

```sh
cargo build --release
./target/release/sdk-extract ~/Downloads/Xcode_27.3_Release_Candidate.xip ~/Developer/Xcode27.3
```

Extract and assemble the shim developer dir in one step:

```sh
./target/release/sdk-extract ~/Downloads/Xcode_27.3_Release_Candidate.xip --devdir
```

Then point the build at the result:

```sh
export DEVELOPER_DIR=~/Developer/Xcode27.3
xcbuild -showsdks
```

## How it works

1. Parses the xar container and locates the `Content` entry
   (TOC offsets are relative to the heap after the compressed TOC).
2. Decodes the pbzx stream (16 MiB chunks; chunks whose uncompressed and
   compressed sizes are equal are stored raw) into a temporary cpio file
   placed next to the output directory (not `/tmp`, which may be tmpfs).
3. Indexes Apple's `odc` cpio variant (76-byte headers, octal fields, no
   padding) and extracts the selected subtrees into DEVELOPER_DIR layout:
   `Platforms/*.platform`, `Toolchains/*.xctoolchain`, `version.plist`.

Hardlink semantics: every cpio entry carries a full-size data block, but
only the first occurrence of an inode carries real data; later occurrences
carry a `NULLcanary` + zeros block. This extractor resolves every output
path through the first occurrence (carrier) of its `(dev, ino)` pair, even
when the carrier lives outside the selected subtree. GNU cpio and bsdtar
both mishandle this and produce zero-filled files.

## Options

- `--xip <path>` — Xcode `.xip` downloaded from Apple (required).
- `--output <dir>` — DEVELOPER_DIR to create (required).
- `--platforms a,b,c` — limit platforms by name (default: all found).
- `--with-specs <dir>` — also copy `.xcspec` files (and
  `BuiltInBuildRules.plist`) into `Library/Xcode/Specifications`.

Extracted Apple SDKs remain under Apple's Xcode license (personal /
research use; do not redistribute, do not commit them to git).
