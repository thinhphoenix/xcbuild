#!/usr/bin/env bash
# Acceptance matrix (Phase 9): for every pinned sample, build unsigned,
# archive, export a signed .ipa with a generated test certificate +
# provisioning profile, and verify the signature. Prints a PASS/FAIL
# row per sample stage and exits non-zero if anything failed.
#
# Run inside WSL as the non-root `builder` user (CocoaPods refuses to
# run as root). Prerequisites: DEVELOPER_DIR pointing at the shim
# devdir (see docs/WSL-SETUP.md), a built xcbuild, ruby + CocoaPods,
# node (RN/Capacitor fixtures), Flutter SDK (Flutter fixture).
#
# Usage:
#   scripts/acceptance.sh [--clean] [sample ...]
# Samples: helloswift helloobjc capacitorspm capacitor reactnative flutter
#          (default: all)
# --clean  wipe each sample's DerivedData first (clean-environment run)
#
# Environment:
#   DEVELOPER_DIR   shim devdir (required)
#   XCBUILD_BIN     path to built xcbuild (default: ~/src/xcbuild/build/xcbuild)
#   WORK_DIR        generated workspaces root (default: ~/work)
#   OUT_DIR         artifacts root (default: ~/work/acceptance-out)
set -u

CLEAN=0
SAMPLES=()
for arg in "$@"; do
  case "$arg" in
    --clean) CLEAN=1 ;;
    *) SAMPLES+=("$arg") ;;
  esac
done
if [ ${#SAMPLES[@]} -eq 0 ]; then
  SAMPLES=(helloswift helloobjc capacitorspm capacitor reactnative flutter)
fi

REPO_ROOT=$(cd "$(dirname "$0")/.." && pwd)
XCBUILD_BIN=${XCBUILD_BIN:-$HOME/src/xcbuild/build/xcbuild}
if [ ! -x "$XCBUILD_BIN" ] && [ -x /root/src/xcbuild/build/xcbuild ]; then
  XCBUILD_BIN=/root/src/xcbuild/build/xcbuild
fi
WORK_DIR=${WORK_DIR:-$HOME/work}
OUT_DIR=${OUT_DIR:-$HOME/work/acceptance-out}
DERIVED=$HOME/Library/Developer/Xcode/DerivedData
SIGN_DIR=$WORK_DIR/.acceptance-signing

export DEVELOPER_DIR=${DEVELOPER_DIR:?set DEVELOPER_DIR to the shim devdir, see docs/WSL-SETUP.md}
export XCBUILD_IBTOOL_PLACEHOLDER=1
export XCBUILD_ACTOOL_PLACEHOLDER=1
export PATH="/home/builder/work/shimbin:$HOME/.local/share/gem/ruby/3.4.0/bin:$HOME/flutter/bin:/usr/sbin:/usr/bin:/bin:$PATH"

mkdir -p "$OUT_DIR" "$SIGN_DIR"

RESULTS=()
note() { echo "[acceptance] $*"; }
pass() { RESULTS+=("PASS $1 $2"); echo "PASS $1 $2"; }
fail() { RESULTS+=("FAIL $1 $2"); echo "FAIL $1 $2"; }

# --- test signing material (generated once) ---------------------------
ensure_signing_material() {
  if [ ! -f "$SIGN_DIR/id.p12" ]; then
    openssl req -x509 -newkey rsa:2048 -keyout "$SIGN_DIR/key.pem" -out "$SIGN_DIR/cert.pem" \
      -days 3650 -nodes -subj "/CN=Test Signer/OU=ACCEPTTEAM1/O=xcbuild acceptance tests" 2>/dev/null
    openssl pkcs12 -export -in "$SIGN_DIR/cert.pem" -inkey "$SIGN_DIR/key.pem" \
      -out "$SIGN_DIR/id.p12" -passout pass:testpass -name "Test Signer"
  fi
}

# make_profile <bundle-id> <out-file>: CMS-signed provisioning profile
make_profile() {
  local bundle_id=$1 out=$2
  python3 - "$bundle_id" "$SIGN_DIR/profile.plist" <<'PY'
import plistlib, sys
bundle_id, path = sys.argv[1], sys.argv[2]
profile = {
    "UUID": "11111111-2222-3333-4444-555555555555",
    "TeamIdentifier": ["ACCEPTTEAM1"],
    "Entitlements": {
        "application-identifier": f"ACCEPTTEAM1.{bundle_id}",
        "get-task-allow": True,
    },
}
plistlib.dump(profile, open(path, "wb"), fmt=plistlib.FMT_XML)
PY
  openssl cms -sign -binary -in "$SIGN_DIR/profile.plist" -signer "$SIGN_DIR/cert.pem" \
    -inkey "$SIGN_DIR/key.pem" -outform DER -out "$out" -nodetach -nosmimecap
}

# run_sample <name> <workdir> <build-args...> : unsigned build via $XCBUILD_BIN
# Additional build-setting args (e.g. HERMES_CLI_PATH=...) via EXTRA_ARGS env (space separated, eval'ed).
run_build() {
  local name=$1 dir=$2; shift 2
  local log="$OUT_DIR/${name}-build.log"
  (cd "$dir" && eval "\"$XCBUILD_BIN\" $* $EXTRA_ARGS" > "$log" 2>&1)
}

# archive_and_export <name> <dir> <build-args...> : archive + signed export + verify
archive_and_export() {
  local name=$1 dir=$2; shift 2
  local archive="$OUT_DIR/${name}.xcarchive"
  local log="$OUT_DIR/${name}-archive.log"
  rm -rf "$archive"
  (cd "$dir" && eval "\"$XCBUILD_BIN\" $* $EXTRA_ARGS archive -archivePath '$archive'" > "$log" 2>&1) \
    || { fail "$name" "archive"; return 1; }
  pass "$name" "archive"

  local app
  app=$(find "$archive/Products/Applications" -maxdepth 1 -name '*.app' | head -n 1)
  [ -n "$app" ] || { fail "$name" "locate-app"; return 1; }
  local bundle_id
  bundle_id=$(python3 -c "import plistlib,sys; print(plistlib.load(open(sys.argv[1],'rb'))['CFBundleIdentifier'])" "$app/Info.plist")

  local profile="$SIGN_DIR/profile-${name}.mobileprovision"
  make_profile "$bundle_id" "$profile" || { fail "$name" "make-profile"; return 1; }

  python3 - "$bundle_id" "$profile" "$SIGN_DIR/ExportOptions-${name}.plist" <<'PY'
import plistlib, sys
bundle_id, profile, out = sys.argv[1], sys.argv[2], sys.argv[3]
opts = {
    "method": "development",
    "teamID": "ACCEPTTEAM1",
    "signingStyle": "automatic",
    "stripSwiftSymbols": True,
    "provisioningProfiles": {bundle_id: profile},
}
plistlib.dump(opts, open(out, "wb"), fmt=plistlib.FMT_XML)
PY

  local export_dir="$OUT_DIR/${name}-export"
  rm -rf "$export_dir"
  local elog="$OUT_DIR/${name}-export.log"
  XCBUILD_CODESIGN_P12="$SIGN_DIR/id.p12" XCBUILD_CODESIGN_P12_PASSWORD=testpass XCBUILD_CODESIGN_IDENTITY='*' \
    "$XCBUILD_BIN" -exportArchive -archivePath "$archive" \
    -exportOptionsPlist "$SIGN_DIR/ExportOptions-${name}.plist" \
    -exportPath "$export_dir" > "$elog" 2>&1 \
    || { fail "$name" "export"; tail -n 5 "$elog"; return 1; }
  pass "$name" "export"

  local ipa
  ipa=$(find "$export_dir" -maxdepth 1 -name '*.ipa' | head -n 1)
  [ -n "$ipa" ] || { fail "$name" "ipa-missing"; return 1; }

  # Verify structure + signature on the extracted .ipa.
  local check_dir="$OUT_DIR/${name}-check"
  rm -rf "$check_dir"; mkdir -p "$check_dir"
  python3 - "$ipa" "$check_dir" <<'PY'
import zipfile, sys
zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])
PY
  local extracted_app
  extracted_app=$(find "$check_dir/Payload" -maxdepth 1 -name '*.app' | head -n 1)
  [ -n "$extracted_app" ] || { fail "$name" "ipa-structure"; return 1; }
  local codesign="$DEVELOPER_DIR/Toolchains/XcodeDefault.xctoolchain/usr/bin/codesign"
  if "$codesign" --verify --deep "$extracted_app" > "$OUT_DIR/${name}-verify.log" 2>&1; then
    pass "$name" "signed-verify"
  else
    fail "$name" "signed-verify"; tail -n 5 "$OUT_DIR/${name}-verify.log"; return 1
  fi
  echo "$extracted_app" > "$OUT_DIR/${name}.apppath"
  return 0
}

ensure_generated() {
  # Capacitor / ReactNative / Flutter generated workspaces live in
  # WORK_DIR. If missing, copy the fixture there and generate in place
  # (the fixture generate.sh scripts are written to run in their own
  # directory; RN/Flutter fixtures generate an app subdirectory).
  case "$1" in
    capacitor)
      if [ ! -d "$WORK_DIR/CapacitorHello/ios" ]; then
        note "generating CapacitorHello workspace (first run writes node_modules + Pods)"
        rm -rf "$WORK_DIR/CapacitorHello"
        mkdir -p "$WORK_DIR/CapacitorHello"
        cp -a "$REPO_ROOT/tests/fixtures/CapacitorHello/." "$WORK_DIR/CapacitorHello/"
        (cd "$WORK_DIR/CapacitorHello" && XCBUILD_BIN_DIR="$(dirname "$XCBUILD_BIN")" ./generate.sh)
      fi
      ;;
    reactnative)
      if [ ! -d "$WORK_DIR/ReactNativeHello/ios" ]; then
        note "generating ReactNativeHello workspace (first run installs npm + Pods)"
        rm -rf "$WORK_DIR/.rn-fixture" "$WORK_DIR/ReactNativeHello"
        mkdir -p "$WORK_DIR/.rn-fixture"
        cp -a "$REPO_ROOT/tests/fixtures/ReactNativeHello/." "$WORK_DIR/.rn-fixture/"
        (cd "$WORK_DIR/.rn-fixture" && XCBUILD_BIN_DIR="$(dirname "$XCBUILD_BIN")" ./generate.sh)
        mv "$WORK_DIR/.rn-fixture/ReactNativeHello" "$WORK_DIR/ReactNativeHello"
      fi
      ;;
    flutter)
      if [ ! -d "$WORK_DIR/FlutterHello/ios" ]; then
        note "generating FlutterHello workspace (first run precaches the engine)"
        rm -rf "$WORK_DIR/.flutter-fixture" "$WORK_DIR/FlutterHello"
        mkdir -p "$WORK_DIR/.flutter-fixture"
        cp -a "$REPO_ROOT/tests/fixtures/FlutterHello/." "$WORK_DIR/.flutter-fixture/"
        (cd "$WORK_DIR/.flutter-fixture" && XCBUILD_BIN_DIR="$(dirname "$XCBUILD_BIN")" ./generate.sh)
        mv "$WORK_DIR/.flutter-fixture/FlutterHello" "$WORK_DIR/FlutterHello"
      fi
      ;;
  esac
}

ensure_signing_material

for sample in "${SAMPLES[@]}"; do
  note "=== sample: $sample ==="
  EXTRA_ARGS=""
  case "$sample" in
    helloswift|helloobjc)
      src="HelloSwift"; [ "$sample" = helloobjc ] && src="HelloObjC"
      dir="$WORK_DIR/acceptance-src/$src"
      mkdir -p "$(dirname "$dir")"
      rm -rf "$dir"; cp -a "$REPO_ROOT/tests/fixtures/$src" "$dir"
      build_args="-project Hello.xcodeproj -target App -sdk iphoneos -configuration Debug CODE_SIGNING_ALLOWED=NO ARCHS=arm64"
      derived_glob="$DERIVED/Hello-*"
      ;;
    capacitorspm)
      dir="$WORK_DIR/acceptance-src/CapacitorSPM"
      mkdir -p "$(dirname "$dir")"
      rm -rf "$dir"; cp -a "$REPO_ROOT/tests/fixtures/CapacitorSPM" "$dir"
      build_args="-project App.xcodeproj -target App -sdk iphoneos -configuration Debug CODE_SIGNING_ALLOWED=NO ARCHS=arm64"
      derived_glob="$DERIVED/App-*"
      ;;
    capacitor)
      ensure_generated capacitor
      dir="$WORK_DIR/CapacitorHello"
      build_args="-workspace ios/App/App.xcworkspace -scheme App -sdk iphoneos -configuration Debug CODE_SIGNING_ALLOWED=NO ARCHS=arm64"
      derived_glob="$DERIVED/App-*"
      ;;
    reactnative)
      ensure_generated reactnative
      dir="$WORK_DIR/ReactNativeHello"
      hermesc=$(find "$dir/node_modules/hermes-compiler" -path '*linux64-bin/hermesc' | head -n 1)
      EXTRA_ARGS="HERMES_CLI_PATH=$hermesc"
      build_args="-workspace ios/ReactNativeHello.xcworkspace -scheme ReactNativeHello -sdk iphoneos -configuration Debug CODE_SIGNING_ALLOWED=NO ARCHS=arm64"
      derived_glob="$DERIVED/ReactNativeHello-*"
      ;;
    flutter)
      ensure_generated flutter
      dir="$WORK_DIR/FlutterHello"
      EXTRA_ARGS="XCBUILD_CODESIGN_PLACEHOLDER=1"
      build_args="-workspace ios/Runner.xcworkspace -scheme Runner -sdk iphoneos -configuration Debug CODE_SIGNING_ALLOWED=NO ARCHS=arm64"
      derived_glob="$DERIVED/Runner-*"
      ;;
    *)
      note "unknown sample: $sample"; fail "$sample" "unknown-sample"; continue ;;
  esac

  if [ "$CLEAN" = 1 ]; then
    rm -rf $derived_glob
    rm -rf ~/Library/Developer/Xcode/DerivedData/ModuleCache
  fi

  if run_build "$sample" "$dir" "$build_args"; then
    pass "$sample" "unsigned-build"
  else
    fail "$sample" "unsigned-build"; tail -n 8 "$OUT_DIR/${sample}-build.log"; continue
  fi

  archive_and_export "$sample" "$dir" "$build_args" || true

  # Per-sample content spot-checks.
  app_path_file="$OUT_DIR/${sample}.apppath"
  if [ -f "$app_path_file" ]; then
    extracted_app=$(cat "$app_path_file")
    case "$sample" in
      reactnative)
        [ -f "$extracted_app/main.jsbundle" ] && pass "$sample" "jsbundle" || fail "$sample" "jsbundle" ;;
      flutter)
        [ -f "$extracted_app/Frameworks/App.framework/flutter_assets/kernel_blob.bin" ] \
          && pass "$sample" "flutter_assets" || fail "$sample" "flutter_assets" ;;
      capacitor)
        [ -f "$extracted_app/capacitor.config.json" ] && pass "$sample" "capacitor-config" || fail "$sample" "capacitor-config" ;;
      capacitorspm)
        strings "$extracted_app/App" | grep -q "hello from capacitor" \
          && pass "$sample" "spm-linked" || fail "$sample" "spm-linked" ;;
    esac
  fi
done

echo
echo "=== acceptance summary ==="
printf '%s\n' "${RESULTS[@]}"
FAILURES=$(printf '%s\n' "${RESULTS[@]}" | grep -c '^FAIL' || true)
echo "failures: $FAILURES"
[ "$FAILURES" -eq 0 ]
