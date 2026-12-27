#!/bin/sh
# Builds the shared mail code (bridge/) as libwaft.so.
#
# Gradle runs it for the variant it is building, with the folder the library goes to. By hand:
#
#   ./scripts/build-core.sh debug|release|measured [folder]
#
# A debug library also holds the fictional mailbox (`demo`); so does a measured one, a release otherwise.
set -eu

fail() {
    echo "error: $1" >&2
    exit 1
}

android=$(cd "$(dirname "$0")/.." && pwd)
bridge=$android/bridge
profile=${1:-debug}
folder=${2:-}
target=aarch64-linux-android
# The first Android version the app runs on (minSdk in gradle/libs.versions.toml).
api=$(sed -n 's/^minSdk = "\(.*\)"$/\1/p' "$android/gradle/libs.versions.toml")
ndk_version=$(sed -n 's/^ndk = "\(.*\)"$/\1/p' "$android/gradle/libs.versions.toml")

case $profile in
    debug) options="--features demo" ;;
    release) options="--release" ;;
    measured) options="--profile measured --features demo" ;;
    *) fail "Use: build-core.sh debug|release|measured [folder]" ;;
esac

# Android Studio opened from the Dock does not know where Rust is.
PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH:/opt/homebrew/bin:/usr/local/bin"
export PATH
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

sdk=${ANDROID_HOME:-$HOME/Library/Android/sdk}
ANDROID_NDK_ROOT=${ANDROID_NDK_ROOT:-$sdk/ndk/$ndk_version}
[ -d "$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt" ] ||
    fail "The NDK is missing. Run: sdkmanager \"ndk;$ndk_version\""
tools=$(echo "$ANDROID_NDK_ROOT"/toolchains/llvm/prebuilt/*/bin)
PATH="$tools:$PATH"
export ANDROID_NDK_ROOT PATH
export CC_aarch64_linux_android="$tools/$target$api-clang"
export CXX_aarch64_linux_android="$tools/$target$api-clang++"
export AR_aarch64_linux_android="$tools/llvm-ar"
export RANLIB_aarch64_linux_android="$tools/llvm-ranlib"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
# Phones with memory pages of 16 KB load it as well. Its own name, else the loader warns. What the loader
# has to fill in is packed, which takes 1.6 MB off.
flags="-z,max-page-size=16384 -soname,libwaft.so --pack-dyn-relocs=android+relr --use-android-relr-tags"
CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS=$(printf -- '-C link-arg=-Wl,%s ' $flags)
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS
export OPENSSL_SRC_PERL="$android/scripts/openssl.sh"

cd "$bridge"
# bridge/target, unless this computer keeps what cargo builds somewhere else.
output=$(cargo metadata --no-deps --format-version 1 | sed 's/.*"target_directory":"\([^"]*\)".*/\1/')
# shellcheck disable=SC2086 # The options are separate words.
cargo build --locked --lib --target "$target" $options
library=$output/$target/$profile/libwaft.so

if [ -n "$folder" ]; then
    mkdir -p "$folder/arm64-v8a"
    cp -p "$library" "$folder/arm64-v8a/libwaft.so"
fi
echo "$library"
