#!/usr/bin/env bash
# Stage a redistributable Linux install tree for xcbuild and optionally
# pack it as a versioned tarball for GitHub Releases.
#
# Usage:
#   scripts/package-release.sh --stage <dir> [--tarball <file>]
#                              [--build-dir <dir>] [--shim-bin <file>]
#                              [--sdk-extract-bin <file>] [--ibtool-bin <file>]
#                              [--repo <dir>]
#
# Defaults assume an existing build at ~/src/xcbuild/build and cargo
# release binaries under the repo's tools/ directories. The staged
# tree layout:
#   bin/{xcbuild,xcodebuild,xcrun}      launcher wrappers (LD_LIBRARY_PATH)
#   bin/shim/toolchain-shim             multicall shim (+ sdk-extract)
#   lib/*.so                            xcbuild shared libraries
#   libexec/{xcbuild,xcrun,builtin-*}   real binaries
#   share/xcbuild/Specifications/       repo .xcspec files
#   share/xcbuild/tools/...             assemble-devdir.sh
set -euo pipefail

REPO=$(cd "$(dirname "$0")/.." && pwd)
BUILD_DIR=$REPO/build
SHIM_BIN=$REPO/tools/toolchain-shim/target/release/toolchain-shim
SDK_EXTRACT_BIN=$REPO/tools/sdk-extract/target/release/sdk-extract
IBTOOL_BIN=$REPO/tools/ibtool/target/release/ibtool
MACRO_PLUGINS=""
FLUTTER_AOT=""
STAGE=""
TARBALL=""

while [ $# -gt 0 ]; do
  case "$1" in
    --stage) STAGE=$2; shift 2 ;;
    --tarball) TARBALL=$2; shift 2 ;;
    --build-dir) BUILD_DIR=$2; shift 2 ;;
    --shim-bin) SHIM_BIN=$2; shift 2 ;;
    --sdk-extract-bin) SDK_EXTRACT_BIN=$2; shift 2 ;;
    --ibtool-bin) IBTOOL_BIN=$2; shift 2 ;;
    --macro-plugins) MACRO_PLUGINS=$2; shift 2 ;;
    --flutter-aot) FLUTTER_AOT=$2; shift 2 ;;
    --repo) REPO=$2; shift 2 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done

[ -n "$STAGE" ] || { echo "--stage <dir> required" >&2; exit 2; }
for f in "$BUILD_DIR/xcbuild" "$BUILD_DIR/xcrun" "$SHIM_BIN" "$SDK_EXTRACT_BIN" "$IBTOOL_BIN"; do
  [ -x "$f" ] || { echo "missing build artifact: $f (build xcbuild + cargo release binaries first)" >&2; exit 1; }
done

rm -rf "$STAGE"
mkdir -p "$STAGE/bin/shim" "$STAGE/lib" "$STAGE/libexec" "$STAGE/share/xcbuild"

# Real binaries + libraries.
cp "$BUILD_DIR/xcbuild" "$BUILD_DIR/xcrun" "$STAGE/libexec/"
for b in "$BUILD_DIR"/builtin-* "$BUILD_DIR/dependency-info-tool" "$BUILD_DIR/actool"; do
  [ -e "$b" ] && cp "$b" "$STAGE/libexec/"
done
cp "$IBTOOL_BIN" "$STAGE/libexec/ibtool"
chmod +x "$STAGE/libexec/ibtool"
# Keep only xcbuild's own libraries (drop gtest).
for so in "$BUILD_DIR"/lib*.so; do
  case "$(basename "$so")" in
    libgtest*) continue ;;
  esac
  cp "$so" "$STAGE/lib/"
done

# Launcher wrappers: the build-tree RUNPATH points into the build
# directory, so set LD_LIBRARY_PATH explicitly instead of relying on
# patchelf.
for tool in xcbuild xcrun; do
  cat > "$STAGE/bin/$tool" <<EOF
#!/bin/sh
SELF=\$(readlink -f "\$0" 2>/dev/null || echo "\$0")
DIR=\$(CDPATH= cd -- "\$(dirname -- "\$SELF")" && pwd)
PREFIX=\$(dirname -- "\$DIR")
if [ -z "\${DEVELOPER_DIR:-}" ] && [ -d "\$HOME/.local/xcbuild-devdir/Toolchains" ]; then
  DEVELOPER_DIR="\$HOME/.local/xcbuild-devdir"
  export DEVELOPER_DIR
fi
exec env LD_LIBRARY_PATH="\$PREFIX/lib\${LD_LIBRARY_PATH:+:\$LD_LIBRARY_PATH}" "\$PREFIX/libexec/$tool" "\$@"
EOF
  chmod +x "$STAGE/bin/$tool"
done
ln -sfn xcbuild "$STAGE/bin/xcodebuild"

# Shim multicall binary + sdk extractor.
cp "$SHIM_BIN" "$STAGE/bin/shim/toolchain-shim"
cp "$SDK_EXTRACT_BIN" "$STAGE/bin/sdk-extract"
chmod +x "$STAGE/bin/shim/toolchain-shim" "$STAGE/bin/sdk-extract"

# Specs and helper scripts.
cp -a "$REPO/Specifications" "$STAGE/share/xcbuild/Specifications"
mkdir -p "$STAGE/share/xcbuild/tools/toolchain-shim" "$STAGE/share/xcbuild/scripts" "$STAGE/share/xcbuild/docs"
cp "$REPO/tools/toolchain-shim/assemble-devdir.sh" "$STAGE/share/xcbuild/tools/toolchain-shim/"
cp "$REPO/scripts/acceptance.sh" "$STAGE/share/xcbuild/scripts/" 2>/dev/null || true
cp "$REPO/scripts/apply-patches.sh" "$STAGE/share/xcbuild/scripts/" 2>/dev/null || true
cp -a "$REPO/patches" "$STAGE/share/xcbuild/patches" 2>/dev/null || true
cp -a "$REPO/skills" "$STAGE/share/xcbuild/skills" 2>/dev/null || true
cp "$REPO/docs/WSL-SETUP.md" "$REPO/docs/MAINTENANCE.md" "$STAGE/share/xcbuild/docs/" 2>/dev/null || true
cp "$REPO/LICENSE" "$STAGE/share/xcbuild/" 2>/dev/null || true

# Linux Swift macro plugins (built with scripts/build-macro-plugins.sh).
# install.sh preserves an existing macro-plugins/ directory on reinstall.
if [ -n "$MACRO_PLUGINS" ]; then
  [ -d "$MACRO_PLUGINS" ] || { echo "warning: --macro-plugins $MACRO_PLUGINS not a directory" >&2; }
  cp -a "$MACRO_PLUGINS" "$STAGE/macro-plugins" 2>/dev/null || true
fi

# Linux-host gen_snapshot for Flutter AOT (installed with
# scripts/install-flutter-aot.sh). Layout: <dir>/{gen_snapshot-profile,
# gen_snapshot-release}.
if [ -n "$FLUTTER_AOT" ]; then
  [ -d "$FLUTTER_AOT" ] || { echo "warning: --flutter-aot $FLUTTER_AOT not a directory" >&2; }
  mkdir -p "$STAGE/share/xcbuild/flutter-aot/linux-arm64"
  cp -a "$FLUTTER_AOT"/. "$STAGE/share/xcbuild/flutter-aot/linux-arm64/" 2>/dev/null || true
fi

echo "staged install tree at $STAGE"

if [ -n "$TARBALL" ]; then
  parent=$(dirname "$STAGE")
  base=$(basename "$STAGE")
  (cd "$parent" && tar -czf "$TARBALL" "$base")
  echo "tarball: $TARBALL"
  (cd "$(dirname "$TARBALL")" && sha256sum "$(basename "$TARBALL")")
fi
