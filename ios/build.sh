#!/usr/bin/env bash
# Build the Rust library, then the app with xtool.
#   ./ios/build.sh          build the .app
#   ./ios/build.sh install  build, sign and install on a plugged-in iPhone
# On Linux the tools come from Nix shells; XTOOL_FLAKE points at the one
# providing Swift and xtool. On macOS, Xcode, rustup and xtool must be installed.
set -euo pipefail

ios=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$ios")
xtool_flake=${XTOOL_FLAKE:-$root/../test-ios-linux}
jobs=${JOBS:-3}

case ${1:-build} in
    build) xtool=(xtool dev build) ;;
    install) xtool=(xtool dev) ;;
    *) echo "usage: $0 [build|install]" >&2; exit 2 ;;
esac

if [ "$(uname)" = Darwin ]; then
    rust_shell=()
    xtool_shell=()
else
    rust_shell=(nix develop "path:$ios/toolchain" -c)
    xtool_shell=(nix develop "path:$(realpath "$xtool_flake")" -c)
fi

# The "${a[@]+...}" form lets the old bash of macOS accept an empty array.
${rust_shell[@]+"${rust_shell[@]}"} env IPHONEOS_DEPLOYMENT_TARGET=15.0 \
    cargo build --manifest-path "$root/Cargo.toml" --release -j "$jobs" \
    -p affut-ffi --target aarch64-apple-ios --target-dir "$root/target/ios"

mkdir -p "$ios/Affut/lib"
cp "$root/target/ios/aarch64-apple-ios/release/libaffut_ffi.a" "$ios/Affut/lib/"

cd "$ios/Affut"
${xtool_shell[@]+"${xtool_shell[@]}"} "${xtool[@]}"
