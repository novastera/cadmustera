#!/usr/bin/env bash
# Builds libcadmustera_ffi.so into android/src/main/jniLibs/<abi>/.
#   build-android.sh [--profile dist|release] [--abi <abi>]...
# `dist` (the default) is what gets published: smaller, but takes many minutes.
# Needs cargo-ndk and the Rust Android targets.
set -euo pipefail

PKG="$(cd "$(dirname "$0")/.." && pwd)"
REPO="$(cd "$PKG/../.." && pwd)"
PROFILE=dist
ABIS=()
while [ $# -gt 0 ]; do
  case "$1" in
    --profile) PROFILE="$2"; shift 2 ;;
    --abi) ABIS+=("$2"); shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
[ ${#ABIS[@]} -gt 0 ] || ABIS=(arm64-v8a armeabi-v7a x86_64 x86)

# The NDK of the React Native version we build against.
SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$SDK/ndk/27.1.12297006}"
[ -d "$ANDROID_NDK_HOME" ] || { echo "NDK not found: $ANDROID_NDK_HOME" >&2; exit 1; }

OUT="$PKG/android/src/main/jniLibs"
rm -rf "$OUT"
TARGETS=()
for abi in "${ABIS[@]}"; do TARGETS+=(-t "$abi"); done

cd "$REPO"
# Android 15 devices can have 16 KB pages; NDK 27 still links for 4 KB by default.
RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-Wl,-z,max-page-size=16384" \
  cargo ndk "${TARGETS[@]}" -P 24 -o "$OUT" build -p cadmustera-ffi --lib --profile "$PROFILE"

# cargo-ndk also copies the parsers' own cdylibs, which are already linked in.
find "$OUT" -name '*.so' ! -name libcadmustera_ffi.so -delete

mkdir -p "$PKG/android/src/main/cpp/include"
cp crates/cadmustera-ffi/include/cadmustera.h "$PKG/android/src/main/cpp/include/"
ls -l "$OUT"/*/
