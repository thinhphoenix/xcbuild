#!/usr/bin/env bash
# Enable Flutter Profile/Release (AOT) builds on Linux with xcbuild.
#
# The Flutter SDK ships iOS `gen_snapshot_arm64` as a Mach-O binary that
# cannot run on Linux. xcbuild's release can carry a Linux-host arm64 build
# of it (run through qemu); this script replaces the SDK artifacts with
# wrappers around those binaries (originals kept as `<name>.orig`).
#
# Usage:
#   scripts/install-flutter-aot.sh [--flutter-root <dir>] [--prefix <dir>]
#                                  [--restore] [--check]
#
# Defaults: the `flutter` found on PATH, and ~/.local/xcbuild.
set -euo pipefail

FLUTTER_ROOT=""
PREFIX="$HOME/.local/xcbuild"
RESTORE=0
CHECK=0

while [ $# -gt 0 ]; do
  case "$1" in
    --flutter-root) FLUTTER_ROOT=$2; shift 2 ;;
    --prefix) PREFIX=$2; shift 2 ;;
    --restore) RESTORE=1; shift ;;
    --check) CHECK=1; shift ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done

if [ -z "$FLUTTER_ROOT" ]; then
  FLUTTER_BIN=$(command -v flutter || true)
  [ -n "$FLUTTER_BIN" ] || { echo "error: flutter not found on PATH (use --flutter-root)" >&2; exit 1; }
  FLUTTER_ROOT=$(cd "$(dirname "$FLUTTER_BIN")/.." && pwd)
fi

QEMU=${XCBUILD_QEMU_AARCH64:-qemu-aarch64-static}
QEMU_LIB=${XCBUILD_QEMU_LIB:-/usr/aarch64-linux-gnu}
AOT_DIR="$PREFIX/share/xcbuild/flutter-aot/linux-arm64"

declare -A ARTIFACTS=(
  [ios-profile]="gen_snapshot-profile"
  [ios-release]="gen_snapshot-release"
)

if [ "$CHECK" = "1" ]; then
  command -v "$QEMU" > /dev/null && echo "qemu: $QEMU" || echo "qemu: MISSING"
  for sdk in "${!ARTIFACTS[@]}"; do
    binary="$AOT_DIR/${ARTIFACTS[$sdk]}"
    [ -x "$binary" ] && echo "$sdk: $binary" || echo "$sdk: MISSING $binary"
  done
  exit 0
fi

if [ "$RESTORE" = "1" ]; then
  for sdk in "${!ARTIFACTS[@]}"; do
    artifact="$FLUTTER_ROOT/bin/cache/artifacts/engine/$sdk/gen_snapshot_arm64"
    if [ -e "$artifact.orig" ]; then
      mv -f "$artifact.orig" "$artifact"
      echo "restored $artifact"
    fi
  done
  exit 0
fi

command -v "$QEMU" > /dev/null || { echo "error: $QEMU not found (pacman -S qemu-user-static or set XCBUILD_QEMU_AARCH64)" >&2; exit 1; }

for sdk in "${!ARTIFACTS[@]}"; do
  binary="$AOT_DIR/${ARTIFACTS[$sdk]}"
  if [ ! -x "$binary" ]; then
    echo "warning: $binary missing; skipping $sdk (install a release with Flutter AOT support)" >&2
    continue
  fi
  artifact="$FLUTTER_ROOT/bin/cache/artifacts/engine/$sdk/gen_snapshot_arm64"
  if [ -e "$artifact" ] && [ ! -e "$artifact.orig" ]; then
    cp -a "$artifact" "$artifact.orig"
  fi
  cat > "$artifact" <<EOF
#!/bin/bash
exec $QEMU -L $QEMU_LIB $binary "\$@"
EOF
  chmod +x "$artifact"
  echo "wrapped $artifact -> $binary"
done
