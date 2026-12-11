#!/usr/bin/env bash
# Regenerate the pinned React Native sample (RN 0.89.0, CLI 21.1.2) and
# run pod install on Linux. The generated app lands in ./ReactNativeHello
# (gitignored). Prerequisites: node/npm, ruby + CocoaPods (`pod`), and
# xcbuild's xcodebuild/xcrun shims on PATH (XCBUILD_BIN_DIR) because
# React Native's Podfile evaluates `xcodebuild -version` and `xcrun`.
set -euo pipefail
cd "$(dirname "$0")"

export PATH="$HOME/.local/share/gem/ruby/3.4.0/bin:$PWD/.shimbin:$PATH"
mkdir -p .shimbin

# Ruby backticks exec `command` directly (no shell) in RN's post_install
# ccache check (`command -v ccache`); provide a minimal `command` shim.
cat > .shimbin/command <<'EOS'
#!/bin/sh
if [ "$1" = "-v" ]; then
  shift
  status=0
  for a in "$@"; do
    p=$(command -v "$a" 2>/dev/null)
    if [ -n "$p" ]; then echo "$p"; else status=1; fi
  done
  exit $status
fi
exec "$@"
EOS
chmod +x .shimbin/command

if [ -n "${XCBUILD_BIN_DIR:-}" ]; then
  ln -sfn "$XCBUILD_BIN_DIR/xcbuild" .shimbin/xcodebuild
  ln -sfn "$XCBUILD_BIN_DIR/xcrun" .shimbin/xcrun
fi

APP=ReactNativeHello
if [ ! -d "$APP" ]; then
  npx -y @react-native-community/cli@21.1.2 init "$APP" --version 0.89.0 --skip-install
fi
cd "$APP"
npm install --no-audit --no-fund
(cd ios && pod install)
echo "generated: $APP/ios/ReactNativeHello.xcworkspace"
