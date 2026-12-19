#!/usr/bin/env bash
# Assemble a shim DEVELOPER_DIR for xcbuild on Linux:
#   Platforms/ + specs + toolchain metadata come from an extracted Xcode
#   tree (see tools/sdk-extract), while Toolchains/*/usr/bin contains
#   only Linux shim wrappers (symlinks to the toolchain-shim binary).
#
# Usage: assemble-devdir.sh <extracted-devdir> <output-devdir> <repo-root> [shim-binary] [xcbuild-bin-dir]
set -euo pipefail

EXTRACTED=${1:?usage: assemble-devdir.sh <extracted-devdir> <output-devdir> <repo-root> [shim-binary]}
OUT=${2:?output devdir required}
REPO=${3:?repo root required}
SHIM_BIN=${4:-"$REPO/tools/toolchain-shim/target/release/toolchain-shim"}
TC="$OUT/Toolchains/XcodeDefault.xctoolchain"

mkdir -p "$TC/usr/bin" "$TC/usr/libexec" "$OUT/usr/bin" "$OUT/usr/local/bin" "$OUT/Tools" "$OUT/Library/Xcode"

ln -sfn "$EXTRACTED/Platforms" "$OUT/Platforms"
if [ -e "$EXTRACTED/version.plist" ]; then
  ln -sfn "$EXTRACTED/version.plist" "$OUT/version.plist"
fi
if [ -e "$EXTRACTED/Library/Xcode/Specifications" ]; then
  ln -sfn "$EXTRACTED/Library/Xcode/Specifications" "$OUT/Library/Xcode/Specifications"
else
  ln -sfn "$REPO/Specifications" "$OUT/Library/Xcode/Specifications"
fi

# The driver reads BuiltInBuildRules.plist flat from the specifications
# directory (<devdir>/Library/Xcode/Specifications/BuiltInBuildRules.plist),
# while the SDK keeps it under BuildRules/. Without it there are no C/C++/
# ObjC compiler build rules at all. sdk-extract also flattens it; this
# covers devdirs assembled from older extracted trees.
SPECS="$OUT/Library/Xcode/Specifications"
if [ ! -e "$SPECS/BuiltInBuildRules.plist" ] && [ -e "$SPECS/BuildRules/BuiltInBuildRules.plist" ]; then
  cp "$SPECS/BuildRules/BuiltInBuildRules.plist" "$SPECS/BuiltInBuildRules.plist"
fi

# Toolchain metadata + resource libs from the extracted tree.
SRC_TC="$EXTRACTED/Toolchains/XcodeDefault.xctoolchain"
if [ -e "$SRC_TC/ToolchainInfo.plist" ]; then
  cp "$SRC_TC/ToolchainInfo.plist" "$TC/ToolchainInfo.plist"
else
  printf '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>Identifier</key><string>com.apple.dt.toolchain.XcodeDefault</string></dict></plist>' > "$TC/ToolchainInfo.plist"
fi
if [ -e "$SRC_TC/usr/lib" ]; then
  ln -sfn "$SRC_TC/usr/lib" "$TC/usr/lib"
fi

for tool in clang clang++ cc c++ gcc g++ ld libtool lipo dsymutil strip nmedit ranlib plutil ditto swift-stdlib-tool actool ibtool codesign swiftc swift shasum; do
  ln -sfn "$SHIM_BIN" "$TC/usr/bin/$tool"
done
ln -sfn "$SHIM_BIN" "$TC/usr/libexec/PlistBuddy"

# xcbuild's own launchers, so script phases that shell out to `xcodebuild`
# or `xcrun` (nested builds: ExpoModulesJSI's build-xcframework.sh) find this
# xcbuild instead of a binary further down PATH — under WSL interop a Windows
# xcodebuild may be reachable through the inherited Windows PATH.
XB_BIN_DIR=${5:-}
if [ -z "$XB_BIN_DIR" ]; then
  case "$SHIM_BIN" in
    */bin/shim/*) XB_BIN_DIR="${SHIM_BIN%/shim/*}" ;;
  esac
fi
if [ -n "$XB_BIN_DIR" ] && [ -d "$XB_BIN_DIR" ]; then
  for tool in xcodebuild xcrun; do
    if [ -x "$XB_BIN_DIR/$tool" ]; then
      ln -sfn "$XB_BIN_DIR/$tool" "$OUT/usr/bin/$tool"
    fi
  done
fi

echo "shim DEVELOPER_DIR assembled at $OUT (shim binary: $SHIM_BIN)"
