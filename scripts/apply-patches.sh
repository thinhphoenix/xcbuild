#!/usr/bin/env bash
# Apply xcbuild's Linux compatibility patches to a project checkout.
#
# Usage: scripts/apply-patches.sh <project-root>
#
# Patches live in patches/ and are applied with `patch -p1` relative to the
# project root (so paths start with a/node_modules/... or a/ios/...). Applying
# is idempotent: a patch that is already present is reported and skipped, and a
# patch that no longer applies is an error so the build fails loudly.
#
# A few projects also need small *tree* repairs after dependencies were
# reinstalled below a stale CocoaPods project (see patches/README.md).
set -euo pipefail

ROOT=${1:?usage: apply-patches.sh <project-root>}
HERE=$(cd "$(dirname "$0")/.." && pwd)

shopt -s nullglob
patches=("$HERE"/patches/*.patch)
shopt -u nullglob

if [ ${#patches[@]} -eq 0 ]; then
  echo "[patches] no patches to apply"
else
  status=0
  for patch_file in "${patches[@]}"; do
    name=$(basename "$patch_file")
    if patch -p1 -d "$ROOT" --dry-run --force --silent < "$patch_file" >/dev/null 2>&1; then
      patch -p1 -d "$ROOT" --forward --silent < "$patch_file"
      echo "[patches] applied $name"
    elif patch -p1 -R -d "$ROOT" --dry-run --force --silent < "$patch_file" >/dev/null 2>&1; then
      echo "[patches] already applied $name"
    else
      echo "[patches] cannot apply $name (project layout changed?)" >&2
      status=1
    fi
  done
  if [ $status -ne 0 ]; then
    exit $status
  fi
fi

# expo-updates' podspec declares `EXUpdates/BSPatch/*.{c}` (i.e.
# `ios/EXUpdates/BSPatch/bspatch.c`), but newer npm packages keep the file in
# `vendor/bspatch`. A Pods project generated before a dependency reinstall keeps
# referencing the missing path, so restore the layout the podspec expects.
EXPO_UPDATES="$ROOT/node_modules/expo-updates"
if [ -f "$EXPO_UPDATES/vendor/bspatch/bspatch.c" ] && [ ! -e "$EXPO_UPDATES/ios/EXUpdates/BSPatch" ]; then
  ln -sfn ../../vendor/bspatch "$EXPO_UPDATES/ios/EXUpdates/BSPatch"
  echo "[patches] repaired expo-updates BSPatch layout"
fi

# CocoaPods writes HERMES_CLI_PATH to the macOS hermesc in the Pods xcconfigs.
# The npm hermes-compiler package ships a Linux binary alongside it, so point
# the xcconfigs at that instead (the Mach-O binary cannot execute on Linux).
LINUX_HERMESC="$ROOT/node_modules/hermes-compiler/hermesc/linux64-bin/hermesc"
if [ -x "$LINUX_HERMESC" ]; then
  for xcconfig in "$ROOT"/ios/Pods/Target\ Support\ Files/*/*.xcconfig; do
    [ -f "$xcconfig" ] || continue
    if grep -q "hermesc/osx-bin/hermesc" "$xcconfig"; then
      sed -i 's|hermesc/osx-bin/hermesc|hermesc/linux64-bin/hermesc|g' "$xcconfig"
      echo "[patches] repaired HERMES_CLI_PATH in $(basename "$xcconfig")"
    fi
  done
fi

exit 0
