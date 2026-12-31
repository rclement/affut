#!/usr/bin/env bash
# Build the Rust library, then the app with xtool.
#   ./ios/build.sh          build the .app
#   ./ios/build.sh install  build, sign and install on a plugged-in iPhone
# XTOOL_FLAKE points at the dev shell providing Swift and xtool.
set -euo pipefail

ios=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$ios")
xtool_flake=${XTOOL_FLAKE:-$root/../test-ios-linux}
jobs=${JOBS:-3}

nix develop "path:$ios/toolchain" -c env IPHONEOS_DEPLOYMENT_TARGET=15.0 \
    cargo build --manifest-path "$root/Cargo.toml" --release -j "$jobs" \
    -p affut-ffi --target aarch64-apple-ios --target-dir "$root/target/ios"

mkdir -p "$ios/Affut/lib"
cp "$root/target/ios/aarch64-apple-ios/release/libaffut_ffi.a" "$ios/Affut/lib/"

cd "$ios/Affut"
case ${1:-build} in
    build) nix develop "path:$(realpath "$xtool_flake")" -c xtool dev build ;;
    install) nix develop "path:$(realpath "$xtool_flake")" -c xtool dev ;;
    *) echo "usage: $0 [build|install]" >&2; exit 2 ;;
esac
