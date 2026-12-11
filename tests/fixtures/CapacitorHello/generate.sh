#!/usr/bin/env bash
# Regenerate the iOS project for this fixture (Linux/WSL friendly):
# npm install (pinned Capacitor 9.1.1) -> cap add ios -> pod install.
# Requires: node/npm, ruby + CocoaPods (`pod` on PATH).
set -euo pipefail
cd "$(dirname "$0")"

export PATH="$HOME/.local/share/gem/ruby/3.4.0/bin:$PATH"

npm install --no-audit --no-fund
npx cap add ios
# Capacitor's template has no shared scheme; xcbuild requires one for
# workspaces. Generate App.xcscheme deterministically (see make_scheme.py).
python3 make_scheme.py
(cd ios/App && pod install)
echo "generated: ios/App/App.xcworkspace"
