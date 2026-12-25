#!/bin/sh
# Type-checks the app and the core, with their tests, for Linux and Windows from this Mac, so a
# macOS-only call (a `#[cfg(target_os = "macos")]` item used everywhere, say) shows up before CI.
# No C code is compiled: scripts/cross/ has stand-ins for the C compiler, archiver, pkg-config
# and resource compiler, which a `cargo check` never links. Writes target/cross-status.txt
# ("compiles" or the failing files per target).
#   scripts/check-cross.sh
#   scripts/check-cross.sh -p waftmail-native --no-default-features --features production-identity
#     (what goes into an installer: without the test drivers)
set -eu
what="${*:--p waftmail-native -p waftmail-core --tests}"
cd "$(dirname "$0")/.."
cross="$(pwd)/scripts/cross"
dir="$HOME/.cargo/targets/WaftMail-native-crosscheck"
stock_cargo="$HOME/.cargo/bin/cargo.rustup"
[ -x "$stock_cargo" ] || stock_cargo=cargo
# Empty OpenSSL stand-ins for crates that look for it (never linked by a check).
ssl="$dir/fakessl"
mkdir -p "$ssl/include/openssl" "$ssl/lib" target
: > "$ssl/lib/libssl.so"; : > "$ssl/lib/libcrypto.so"

# $1: the target; $2: the profile flag. Windows is checked in the dev profile: a release build
# of gpui_renderer_d3d11 compiles its shaders with fxc.exe, which only runs on Windows.
check() {
  CARGO_TARGET_DIR="$dir" lockf -k target/.cross.lock nice -n 19 "$stock_cargo" check --locked $2 \
    --target "$1" $what --message-format short 2>&1
}

linux_status=0
linux=$(
  export PKG_CONFIG_x86_64_unknown_linux_gnu="$cross/fakepkgconfig" PKG_CONFIG_ALLOW_CROSS=1
  export CC_x86_64_unknown_linux_gnu="$cross/fakecc" CXX_x86_64_unknown_linux_gnu="$cross/fakecc"
  export AR_x86_64_unknown_linux_gnu="$cross/fakear"
  export X86_64_UNKNOWN_LINUX_GNU_OPENSSL_LIB_DIR="$ssl/lib" X86_64_UNKNOWN_LINUX_GNU_OPENSSL_INCLUDE_DIR="$ssl/include"
  check x86_64-unknown-linux-gnu --release
) || linux_status=$?
windows_status=0
windows=$(
  export CC_x86_64_pc_windows_msvc="$cross/fakecc" CXX_x86_64_pc_windows_msvc="$cross/fakecc"
  export AR_x86_64_pc_windows_msvc="$cross/fakear" RC_x86_64_pc_windows_msvc="$cross/fakerc"
  export X86_64_PC_WINDOWS_MSVC_OPENSSL_LIB_DIR="$ssl/lib" X86_64_PC_WINDOWS_MSVC_OPENSSL_INCLUDE_DIR="$ssl/include"
  check x86_64-pc-windows-msvc ""
) || windows_status=$?

status=0
report=""
for t in linux windows; do
  case "$t" in
    linux) out=$linux; result=$linux_status ;;
    windows) out=$windows; result=$windows_status ;;
  esac
  if [ "$result" -eq 0 ]; then
    report="$report$t compiles
"
  else
    status=1
    errors=$(printf '%s\n' "$out" | grep -E ':[0-9]+:[0-9]+: error|^error' || true)
    # A missing toolchain, a signal or a lock failure need not emit a Rust diagnostic.
    [ -n "$errors" ] || errors=$(printf '%s\n' "$out" | tail -20)
    report="$report$t errors (exit $result):
$(printf '%s\n' "$errors" | head -20)
"
  fi
done
{ echo "$(date +%H:%M:%S)"; printf '%s' "$report"; } > target/cross-status.txt
printf '%s' "$report"
exit $status
