#!/usr/bin/env bash
# Install xcbuild (Linux/WSL) — one-liner:
#
#   curl -fsSL https://raw.githubusercontent.com/thinhphoenix/xcbuild/master/scripts/install.sh | bash
#
# Downloads the latest release tarball when available; otherwise falls
# back to cloning and building from source (needs git, cmake, ninja,
# clang, cargo/rustup — see docs/WSL-SETUP.md).
#
# Environment:
#   XCBUILD_PREFIX   install prefix (default: ~/.local/xcbuild)
#   XCBUILD_TARBALL_URL  override release tarball URL (file:// works)
#   XCBUILD_REF      git ref for source builds (default: master)
#   XCBUILD_XIP      path to a user-downloaded Xcode .xip; when set,
#                    extracts the SDK and assembles the shim devdir
set -euo pipefail

PREFIX=${XCBUILD_PREFIX:-$HOME/.local/xcbuild}
REPO_URL=https://github.com/thinhphoenix/xcbuild
TARBALL_URL=${XCBUILD_TARBALL_URL:-$REPO_URL/releases/latest/download/xcbuild-linux-x86_64.tar.gz}
REF=${XCBUILD_REF:-master}

log() { echo "[xcbuild-install] $*"; }
die() { echo "[xcbuild-install] error: $*" >&2; exit 1; }

command -v curl >/dev/null || die "curl is required"
command -v tar >/dev/null || die "tar is required"

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

# The prefix is wiped on reinstall, but macro-plugins/ holds locally
# built Linux Swift macro plugins (not shipped in the tarball) that the
# toolchain shim rewrites Mach-O plugin references to. Preserve it.
preserve_macro_plugins() {
  if [ -d "$PREFIX/macro-plugins" ]; then
    rm -rf "$TMP/macro-plugins-backup"
    cp -a "$PREFIX/macro-plugins" "$TMP/macro-plugins-backup"
  fi
}

restore_macro_plugins() {
  if [ -d "$TMP/macro-plugins-backup" ]; then
    mkdir -p "$PREFIX/macro-plugins"
    cp -a "$TMP/macro-plugins-backup/." "$PREFIX/macro-plugins/"
    log "preserved macro plugins in $PREFIX/macro-plugins"
  fi
}

install_tarball() {
  local url=$1
  log "downloading $url"
  curl -fsSL --retry 3 -o "$TMP/pkg.tar.gz" "$url" || return 1
  preserve_macro_plugins
  rm -rf "$PREFIX"
  mkdir -p "$PREFIX"
  tar -xzf "$TMP/pkg.tar.gz" -C "$PREFIX" --strip-components=1
  restore_macro_plugins
  log "installed release tarball to $PREFIX"
}

install_from_source() {
  log "no release tarball reachable; building from source ($REF)"
  for tool in git cmake ninja clang cargo; do
    command -v "$tool" >/dev/null || die "missing build tool: $tool (Arch: pacman -S base-devel cmake ninja clang; Rust: rustup default stable)"
  done
  local src=$TMP/src
  git clone --depth 1 --branch "$REF" "$REPO_URL" "$src"
  # No submodules: unit tests use the system Google Test and are not built for
  # installs (nothing links Google Test at runtime).
  cmake -S "$src" -B "$src/build" -G Ninja -DBUILD_TESTING=OFF > "$TMP/cmake.log" 2>&1 \
    || { tail -n 20 "$TMP/cmake.log"; die "cmake configure failed"; }
  cmake --build "$src/build" -j"$(nproc)" > "$TMP/build.log" 2>&1 \
    || { tail -n 20 "$TMP/build.log"; die "xcbuild build failed"; }
  if ! cargo --version >/dev/null 2>&1; then
    log "no default Rust toolchain configured; running rustup default stable"
    rustup default stable || die "rustup default stable failed (install Rust via https://rustup.rs)"
  fi
  cargo build --release --manifest-path "$src/tools/toolchain-shim/Cargo.toml" \
    > "$TMP/cargo-shim.log" 2>&1 || { tail -n 20 "$TMP/cargo-shim.log"; die "toolchain-shim build failed"; }
  cargo build --release --manifest-path "$src/tools/sdk-extract/Cargo.toml" \
    > "$TMP/cargo-extract.log" 2>&1 || { tail -n 20 "$TMP/cargo-extract.log"; die "sdk-extract build failed"; }
  cargo build --release --manifest-path "$src/tools/ibtool/Cargo.toml" \
    > "$TMP/cargo-ibtool.log" 2>&1 || { tail -n 20 "$TMP/cargo-ibtool.log"; die "ibtool build failed"; }
  preserve_macro_plugins
  rm -rf "$PREFIX"
  bash "$src/scripts/package-release.sh" \
    --repo "$src" \
    --build-dir "$src/build" \
    --shim-bin "$src/tools/toolchain-shim/target/release/toolchain-shim" \
    --sdk-extract-bin "$src/tools/sdk-extract/target/release/sdk-extract" \
    --ibtool-bin "$src/tools/ibtool/target/release/ibtool" \
    --stage "$PREFIX"
  restore_macro_plugins
  log "built and installed to $PREFIX"
}

if ! install_tarball "$TARBALL_URL"; then
  install_from_source
fi

# Link launchers into ~/.local/bin when present.
mkdir -p "$HOME/.local/bin"
for tool in xcbuild xcodebuild xcrun; do
  ln -sfn "$PREFIX/bin/$tool" "$HOME/.local/bin/$tool"
done
case ":$PATH:" in
  *":$HOME/.local/bin:"*) ;;
  *) log "note: add ~/.local/bin to PATH if xcbuild is not found" ;;
esac

DEVDIR=""
if [ -n "${XCBUILD_XIP:-}" ]; then
  [ -f "$XCBUILD_XIP" ] || die "XCBUILD_XIP not found: $XCBUILD_XIP"
  EXTRACTED=$HOME/.local/xcbuild-sdk
  DEVDIR=$HOME/.local/xcbuild-devdir
  log "extracting SDK from $XCBUILD_XIP (this takes a few minutes)"
  "$PREFIX/bin/sdk-extract" "$XCBUILD_XIP" "$EXTRACTED"
  bash "$PREFIX/share/xcbuild/tools/toolchain-shim/assemble-devdir.sh" \
    "$EXTRACTED" "$DEVDIR" "$PREFIX/share/xcbuild" "$PREFIX/bin/shim/toolchain-shim"
  log "shim DEVELOPER_DIR assembled at $DEVDIR"
else
  DEVDIR=$HOME/.local/xcbuild-devdir
fi

# Smoke check (skip gracefully if no SDK devdir exists yet).
if [ -d "$DEVDIR/Toolchains" ]; then
  DEVELOPER_DIR="$DEVDIR" "$PREFIX/bin/xcbuild" -version || true
fi

cat <<EOF

xcbuild installed to $PREFIX
Launchers linked in ~/.local/bin (xcbuild, xcodebuild, xcrun).

Next steps:
  1. Download the pinned Xcode .xip with your Apple ID
     (pin + SHA-256: docs/MAINTENANCE.md in the repo).
  2. Extract + assemble the shim devdir:
       $PREFIX/bin/sdk-extract ~/Downloads/Xcode_27.3_Release_Candidate.xip ~/.local/xcbuild-sdk
       bash $PREFIX/share/xcbuild/tools/toolchain-shim/assemble-devdir.sh \\
         ~/.local/xcbuild-sdk ~/.local/xcbuild-devdir $PREFIX/share/xcbuild $PREFIX/bin/shim/toolchain-shim
  3. export DEVELOPER_DIR=$DEVDIR
  4. Smoke test: xcbuild -version && xcbuild -showsdks
EOF
log "done"
