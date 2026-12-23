#!/usr/bin/env bash
# Builds ios/libs/Cadmustera.xcframework for devices and simulators.
#   build-ios.sh [--profile dist|release]
# `dist` (the default) is what gets published: smaller, but takes many minutes.
set -euo pipefail

PKG="$(cd "$(dirname "$0")/.." && pwd)"
REPO="$(cd "$PKG/../.." && pwd)"
PROFILE=dist
while [ $# -gt 0 ]; do
  case "$1" in
    --profile) PROFILE="$2"; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

export IPHONEOS_DEPLOYMENT_TARGET=15.1 # React Native's minimum
cd "$REPO"
cargo build -p cadmustera-ffi --lib --profile "$PROFILE" \
  --target aarch64-apple-ios --target aarch64-apple-ios-sim --target x86_64-apple-ios

TARGET="${CARGO_TARGET_DIR:-$REPO/target}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
LIB=libcadmustera_ffi.a
mkdir -p "$TMP/headers" "$TMP/sim"
cp crates/cadmustera-ffi/include/cadmustera.h "$TMP/headers/"
lipo -create "$TARGET/aarch64-apple-ios-sim/$PROFILE/$LIB" "$TARGET/x86_64-apple-ios/$PROFILE/$LIB" \
  -output "$TMP/sim/$LIB"
cp "$TARGET/aarch64-apple-ios/$PROFILE/$LIB" "$TMP/$LIB"
# The debug info of the standard library
xcrun strip -S "$TMP/$LIB" "$TMP/sim/$LIB"

OUT="$PKG/ios/libs/Cadmustera.xcframework"
rm -rf "$OUT"
xcodebuild -create-xcframework \
  -library "$TMP/$LIB" -headers "$TMP/headers" \
  -library "$TMP/sim/$LIB" -headers "$TMP/headers" \
  -output "$OUT"
du -sh "$OUT"/*/
