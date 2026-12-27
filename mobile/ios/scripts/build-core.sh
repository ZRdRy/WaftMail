#!/bin/sh
# Builds the shared mail code (Bridge/) as libwaft_core.a.
#
# Xcode runs it before compiling, for the platform and configuration it is building, and finds
# the library among its build products. By hand:
#
#   ./scripts/build-core.sh sim|device [debug|release]
#
# A debug library also holds the fictional mailbox (`demo`).
set -eu

bridge=$(cd "$(dirname "$0")/../Bridge" && pwd)

# Xcode shows a line that starts with "error:" as a problem of the build.
fail() {
    echo "error: $1" >&2
    exit 1
}

if [ -n "${PLATFORM_NAME:-}" ] && [ $# -eq 0 ]; then
    platform=$PLATFORM_NAME
    case ${CONFIGURATION:-Debug} in
        *[Dd]ebug*) profile=debug ;;
        *) profile=release ;;
    esac
    for arch in ${ARCHS:-arm64}; do
        [ "$arch" = arm64 ] || fail "The mail code is built for arm64 only, not for $arch."
    done
else
    platform=${1:-}
    profile=${2:-debug}
fi
case $platform in
    sim | iphonesimulator) target=aarch64-apple-ios-sim ;;
    device | iphoneos) target=aarch64-apple-ios ;;
    *) fail "Use: build-core.sh sim|device [debug|release]" ;;
esac
case $profile in
    debug) options="--features demo" ;;
    release) options="--release" ;;
    *) fail "Use: build-core.sh sim|device [debug|release]" ;;
esac

# An Xcode opened from the Dock does not know where Rust is, and puts its own compilers first,
# which cannot build the parts that run on this Mac.
PATH="${CARGO_HOME:-$HOME/.cargo}/bin:/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin:/usr/local/bin:$PATH"
export PATH
unset SDKROOT MACOSX_DEPLOYMENT_TARGET LIBRARY_PATH CPATH
IPHONEOS_DEPLOYMENT_TARGET=${IPHONEOS_DEPLOYMENT_TARGET:-26.0}
export IPHONEOS_DEPLOYMENT_TARGET

version=$(sed -n 's/^channel = "\(.*\)"$/\1/p' "$bridge/rust-toolchain.toml")
command -v cargo >/dev/null && command -v rustc >/dev/null ||
    fail "Rust is missing. Install it from https://rustup.rs, then run: rustup toolchain install $version --target $target"
RUSTUP_TOOLCHAIN=$version
RUSTUP_AUTO_INSTALL=0
export RUSTUP_TOOLCHAIN RUSTUP_AUTO_INSTALL
sysroot=$(rustc --print sysroot 2>/dev/null) ||
    fail "Rust $version is missing. Run: rustup toolchain install $version --target $target"
[ -d "$sysroot/lib/rustlib/$target/lib" ] ||
    fail "Rust cannot build for $target yet. Run: rustup target add --toolchain $version $target"

cd "$bridge"
# Bridge/target, unless this computer keeps what cargo builds somewhere else.
output=$(cargo metadata --no-deps --format-version 1 | sed 's/.*"target_directory":"\([^"]*\)".*/\1/')
# shellcheck disable=SC2086 # The options are separate words.
cargo build --locked --lib --target "$target" $options
library=$output/$target/$profile/libwaft_core.a

if [ -n "${BUILT_PRODUCTS_DIR:-}" ] && [ $# -eq 0 ]; then
    placed=$BUILT_PRODUCTS_DIR/libwaft_core.a
    # The copy keeps the time of the original: another time means another library.
    if [ ! -e "$placed" ] || [ "$library" -nt "$placed" ] || [ "$placed" -nt "$library" ]; then
        mkdir -p "$BUILT_PRODUCTS_DIR"
        cp -cp "$library" "$placed.new"
        mv -f "$placed.new" "$placed"
    fi
    library=$placed
fi
echo "$library"
