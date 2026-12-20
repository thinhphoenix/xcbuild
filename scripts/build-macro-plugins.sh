#!/usr/bin/env bash
# Build the Linux Swift macro plugins the toolchain shim loads instead of
# the Mach-O plugins in the Xcode toolchain:
#   SwiftUIMacros     from tools/swiftui-macro-stub (this repository)
#   ExpoModulesMacros from a Swift package that vends it (e.g. a project's
#                     expo-modules-core checkout), when a path is given
#
# Usage:
#   scripts/build-macro-plugins.sh [--output <dir>] [--expo-package <dir>]
#                                  [--swift <swift binary>]
#
# Default output: ~/.local/xcbuild/macro-plugins (where the shim looks).
# The result can be shipped in a release tarball with
#   scripts/package-release.sh ... --macro-plugins <dir>
set -euo pipefail

REPO=$(cd "$(dirname "$0")/.." && pwd)
OUTPUT="$HOME/.local/xcbuild/macro-plugins"
EXPO_PACKAGE=""
SWIFT=swift

while [ $# -gt 0 ]; do
  case "$1" in
    --output) OUTPUT=$2; shift 2 ;;
    --expo-package) EXPO_PACKAGE=$2; shift 2 ;;
    --swift) SWIFT=$2; shift 2 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done

command -v "$SWIFT" >/dev/null || { echo "error: $SWIFT not found (install the Linux Swift toolchain)" >&2; exit 1; }
mkdir -p "$OUTPUT"

echo "[macros] building SwiftUIMacros (stub) from tools/swiftui-macro-stub"
(cd "$REPO/tools/swiftui-macro-stub" && "$SWIFT" build -c release --product SwiftUIMacros)
cp "$REPO/tools/swiftui-macro-stub/.build/release/SwiftUIMacros" "$OUTPUT/SwiftUIMacros"

if [ -n "$EXPO_PACKAGE" ]; then
  echo "[macros] building ExpoModulesMacros from $EXPO_PACKAGE"
  "$SWIFT" build -c release --package-path "$EXPO_PACKAGE" --product ExpoModulesMacros
  EXPO_BIN=$(find "$EXPO_PACKAGE/.build" -type f -name ExpoModulesMacros -perm -u+x | head -n 1)
  [ -n "$EXPO_BIN" ] || { echo "error: ExpoModulesMacros binary not found after build" >&2; exit 1; }
  cp "$EXPO_BIN" "$OUTPUT/ExpoModulesMacros"
else
  echo "[macros] no --expo-package given; skipping ExpoModulesMacros"
fi

echo "[macros] installed:"
ls -l "$OUTPUT"
