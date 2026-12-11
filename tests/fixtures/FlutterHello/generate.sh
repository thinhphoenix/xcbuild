#!/usr/bin/env bash
# Regenerate the pinned Flutter sample (Flutter 3.50.3 stable, Dart
# 3.14.3) and run pod install on Linux. The generated app lands in
# ./FlutterHello (gitignored). Prerequisites: Flutter SDK on PATH
# (pinned version below), ruby + CocoaPods (`pod`), and xcbuild's
# xcodebuild/xcrun shims on PATH (XCBUILD_BIN_DIR) for Podfile
# evaluation, mirroring the React Native fixture.
#
# Non-macOS path (why each step exists):
# - `flutter build ios` is not even registered on Linux hosts (the
#   iOS subcommand is macOS-only), but `flutter create` works and
#   generates ios/Runner.xcworkspace. The workspace is then built
#   directly with xcbuild; the Xcode project's script phases run
#   xcode_backend.sh, whose Dart `assemble` steps run fine on Linux
#   for a Debug build (kernel snapshot via the Dart frontend server;
#   no AOT gen_snapshot needed in Debug).
# - Swift Package Manager is disabled (`--no-enable-swift-package-manager`)
#   because xcbuild has no SPM support; dependencies come from
#   CocoaPods instead.
# - Flutter 3.50's create template no longer emits a Podfile, so the
#   SDK's own CocoaPods template Podfile-ios is copied in.
# - `flutter precache --ios` fetches the engine Flutter.xcframework
#   into the SDK cache; the podhelper post_install hook requires it.
# - The Pods xcconfig includes are appended to Flutter/Debug.xcconfig
#   and Release.xcconfig (pod install cannot set them as base
#   configurations because the project uses custom xcconfigs).
set -euo pipefail
cd "$(dirname "$0")"

PINNED_FLUTTER=3.50.3
APP=FlutterHello

export PATH="$HOME/.local/share/gem/ruby/3.4.0/bin:$PATH"
if [ -n "${XCBUILD_BIN_DIR:-}" ]; then
  mkdir -p .shimbin
  ln -sfn "$XCBUILD_BIN_DIR/xcbuild" .shimbin/xcodebuild
  ln -sfn "$XCBUILD_BIN_DIR/xcrun" .shimbin/xcrun
  export PATH="$PWD/.shimbin:$PATH"
fi

FLUTTER_VERSION=$(flutter --version 2>/dev/null | head -n 1 | awk '{print $2}' || true)
if [ "$FLUTTER_VERSION" != "$PINNED_FLUTTER" ]; then
  echo "warning: expected Flutter $PINNED_FLUTTER, found '${FLUTTER_VERSION:-unknown}'" >&2
fi

# The Flutter tool resolves its SDK root from the FLUTTER_ROOT setting
# in ios/Flutter/Generated.xcconfig; keep it pointing at this SDK.

if [ ! -d "$APP" ]; then
  flutter config --no-enable-swift-package-manager
  flutter create --platforms=ios --project-name flutter_hello --org com.example "$APP"
fi

flutter precache --ios

FLUTTER_SDK=${FLUTTER_ROOT:-$(dirname "$(dirname "$(readlink -f "$(command -v flutter)")")")}
cp "$FLUTTER_SDK/packages/flutter_tools/templates/cocoapods/Podfile-ios" "$APP/ios/Podfile"

(cd "$APP/ios" && pod install)

for cfg in Debug Release; do
  lower=$(echo "$cfg" | tr '[:upper:]' '[:lower:]')
  inc="#include \"Pods/Target Support Files/Pods-Runner/Pods-Runner.${lower}.xcconfig\""
  grep -q "Pods-Runner" "$APP/ios/Flutter/${cfg}.xcconfig" || echo "$inc" >> "$APP/ios/Flutter/${cfg}.xcconfig"
done

echo "generated: $APP/ios/Runner.xcworkspace"
echo "build (unsigned, Debug):"
echo "  xcbuild -workspace $APP/ios/Runner.xcworkspace -scheme Runner -sdk iphoneos \\"
echo "    -configuration Debug CODE_SIGNING_ALLOWED=NO ARCHS=arm64 XCBUILD_CODESIGN_PLACEHOLDER=1"
