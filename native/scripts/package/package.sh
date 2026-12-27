#!/usr/bin/env bash
# Builds the native client's installers, the way the desktop app's are built: the Tauri bundler
# (the repository's own @tauri-apps/cli, the version the desktop's release uses) bundles the
# prebuilt waftmail-native binary with the desktop's icons, DMG artwork, NSIS languages and hooks.
# Nothing here publishes, tags or installs anything.
#
#   scripts/package/package.sh [--flavour test|production] [--target TRIPLE] [--bundles LIST]
#                              [--out DIR] [--inspect-only | --candidate]
#
#   --flavour test (default)  "Waft Native", identifier app.waft.native, binary waftmail-native.
#             An installed copy keeps its mail in <data dir>/app.waft.native (src/identity.rs),
#             its secrets under the keychain service app.waftmail.native-dev, its autostart entry
#             and notification identity under app.waft.native: it can be installed next to the
#             desktop app and never reads or replaces it. No in-app updates (no updater key), so
#             it can never install the desktop's release over itself.
#   --flavour production      "Waft", identifier app.waftmail.desktop, binary Waft, built with
#             the `production-identity` feature: the desktop's bundle, install folder, data
#             directory and keychain service, so it takes over an installed desktop app. Takes
#             WAFT_UPDATER_PUBLIC_KEY from the environment as the desktop's release does. CI only
#             builds and inspects it; never install it on a machine with a real Waft.
#   --inspect-only  unsigned production identity inspection, never for an update or release.
#   --candidate     production identity on a GitHub-hosted candidate run only. Signs the
#                   upgrade inputs before acceptance, without authorizing publication.
#   --target  the Rust target (default: this machine's). The bundler runs on the target's
#             system: macOS bundles on a Mac, and so on.
#   --bundles the Tauri bundle types (default: app,dmg on macOS, nsis on Windows,
#             deb,appimage on Linux).
#   --out     where the installers go (default: <target dir>/package/<flavour>-<target>/out).
#
# The binary is built here with `cargo build --release --locked -p waftmail-native
# --no-default-features` (no e2e drivers, see apps/waftmail/Cargo.toml) and checked with
# scripts/ci/check-release-binary.sh --packaged, then the very file that was checked is bundled.
# CARGO (default `cargo`) and CARGO_TARGET_DIR (default native/target) choose the build; on the
# development Mac use the stock cargo, which honours CARGO_TARGET_DIR:
#   PATH="$PWD/scripts/lane-bin:$PATH" CARGO_TARGET_DIR=~/.cargo/targets/WaftMail-native-pkg \
#     scripts/package/package.sh --bundles app
#
# Output (in --out), as the desktop's release names them:
#   macOS    <Product>_<version>_<arch>.dmg, <Product>.app.tar.gz (Intel: <Product>_x64.app.tar.gz),
#            the updater archive tauri-plugin-updater and waftmail-core's updater unpack
#   Windows  <Product>_<version>_x64-setup.exe, also the updater package (/P /UPDATE /R /ARGS)
#   Linux    <product>_<version>_amd64.deb, <Product>_<version>_amd64.AppImage
#   and SHA256SUMS.txt.
#
# Signing, with the secrets' names release.yml uses. Candidates require all platform inputs.
#   APPLE_CERTIFICATE, APPLE_CERTIFICATE_PASSWORD, APPLE_SIGNING_IDENTITY: the app is signed with
#     the Developer ID by the bundler (otherwise signed ad hoc, so the bundle is sealed);
#   APPLE_PROVISIONING_PROFILE (Base64): the Developer ID profile of this flavour's identifier,
#     which lets a signed app sync through iCloud. Without it the app has no such switch.
#   APPLE_ID, APPLE_PASSWORD, APPLE_TEAM_ID: the app (by the bundler) and the DMG
#     (.github/scripts/notarize-macos-dmg.sh) are notarized, only when the app was signed;
#   TAURI_SIGNING_PRIVATE_KEY (and _PASSWORD): a minisign `.sig` next to each updater package
#     (`tauri signer sign --app-version`), as the release's.
set -euo pipefail
set +x
# Keep the private inputs local to this shell until the operation that needs them.
# Cargo, build scripts and package checks still receive the public updater key.
export -n TAURI_SIGNING_PRIVATE_KEY TAURI_SIGNING_PRIVATE_KEY_PASSWORD
export -n APPLE_CERTIFICATE APPLE_CERTIFICATE_PASSWORD APPLE_SIGNING_IDENTITY APPLE_ID APPLE_PASSWORD APPLE_TEAM_ID

here=$(cd "$(dirname "$0")" && pwd)
native=$(cd "$here/../.." && pwd)
repo=$(cd "$native/.." && pwd)

flavour=test target="" bundles="" out="" inspection=0 candidate=0
while [ $# -gt 0 ]; do
  case "$1" in
    --flavour) flavour=${2:?}; shift 2 ;;
    --target) target=${2:?}; shift 2 ;;
    --bundles) bundles=${2:?}; shift 2 ;;
    --out) out=${2:?}; shift 2 ;;
    --inspect-only) inspection=1; shift ;;
    --candidate) candidate=1; shift ;;
    *) sed -n '2,28p' "$0" >&2; exit 2 ;;
  esac
done

fail() { echo "::error::package.sh: $*" >&2; exit 1; }
# Paths handed to node and the Tauri CLI: Windows paths under Git Bash, as they are elsewhere.
win() { if command -v cygpath > /dev/null; then cygpath -m "$1"; else printf '%s' "$1"; fi; }
note() { echo "[package] $*"; }

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$native/apps/waftmail/Cargo.toml" | head -n 1)
[ -n "$version" ] || fail "no version in apps/waftmail/Cargo.toml"

# The GitHub environments control access to the keys. Also reject accidental use from
# a stable tag, a different workflow, or a checkout other than the candidate commit.
if [[ "$candidate" == 1 ]]; then
  [[ "$flavour" == production && "$inspection" == 0 ]] ||
    fail "--candidate requires --flavour production and excludes --inspect-only"
  [[ "${GITHUB_ACTIONS:-}" == true && "${RUNNER_ENVIRONMENT:-}" == github-hosted &&
     "${GITHUB_REPOSITORY:-}" == peng2132/WaftMail && "${GITHUB_EVENT_NAME:-}" == push &&
     "${GITHUB_REF_TYPE:-}" == tag && "${GITHUB_REF:-}" == "refs/tags/v$version-rc."* &&
     "${GITHUB_REF:-}" =~ ^refs/tags/v[0-9]+\.[0-9]+\.[0-9]+-rc\.[1-9][0-9]*$ &&
     "${GITHUB_WORKFLOW_REF:-}" == "peng2132/WaftMail/.github/workflows/gpui-candidate.yml@$GITHUB_REF" ]] ||
    fail "candidate builds require the matching GitHub candidate tag and workflow"
  [[ "${GITHUB_SHA:-}" =~ ^[0-9a-f]{40}$ && "${GITHUB_WORKFLOW_SHA:-}" == "$GITHUB_SHA" &&
     "$(git -C "$repo" rev-parse HEAD)" == "$GITHUB_SHA" ]] ||
    fail "candidate workflow and checkout must match the pushed commit"
fi

cargo=${CARGO:-cargo}
host=$( (rustc -vV 2> /dev/null || "$cargo" -vV) | sed -n 's/^host: //p')
[ -n "$host" ] || fail "neither rustc nor $cargo says which system this is"
target=${target:-$host}
case "$target" in
  *-apple-darwin) os=macos exe="" ;;
  *-windows-msvc) os=windows exe=.exe ;;
  *-linux-gnu) os=linux exe="" ;;
  *) fail "unsupported target $target" ;;
esac
case "$host" in
  *-apple-darwin) [ "$os" = macos ] ;;
  *-windows-msvc) [ "$os" = windows ] ;;
  *-linux-gnu) [ "$os" = linux ] ;;
esac || fail "$target is bundled on its own system, not on $host"
if [ -z "$bundles" ]; then
  case "$os" in macos) bundles=app,dmg ;; windows) bundles=nsis ;; linux) bundles=deb,appimage ;; esac
fi

case "$flavour" in
  test)
    [[ "$inspection" == 0 ]] || fail "--inspect-only requires --flavour production"
    identifier=app.waft.native product="Waft Native" bin=waftmail-native sync=app.waftmail.sync.test
    features=(--no-default-features)
    identity=development
    # Never the release's key: with one, this build would offer the desktop's release as its
    # update and install it over itself (or, on Windows, run the desktop's installer).
    unset WAFT_UPDATER_PUBLIC_KEY
    ;;
  production)
    # Never infer an inspection build from missing keys (Linux may be unsigned).
    if [[ "$inspection" == 1 ]]; then
      [[ -z "${WAFT_UPDATER_PUBLIC_KEY:-}${TAURI_SIGNING_PRIVATE_KEY:-}${APPLE_SIGNING_IDENTITY:-}${APPLE_CERTIFICATE:-}" &&
         "${GITHUB_REF:-}" != refs/tags/* ]] || fail "inspection builds cannot use release keys or tags"
      note "unsigned identity inspection only. Do not distribute or install over the desktop."
    elif [[ "$candidate" == 1 ]]; then
      case "$target:$bundles" in
        aarch64-apple-darwin:app,dmg|x86_64-apple-darwin:app,dmg)
          required=(APPLE_CERTIFICATE APPLE_CERTIFICATE_PASSWORD APPLE_SIGNING_IDENTITY
                    APPLE_ID APPLE_PASSWORD APPLE_TEAM_ID WAFT_UPDATER_PUBLIC_KEY TAURI_SIGNING_PRIVATE_KEY) ;;
        x86_64-pc-windows-msvc:nsis)
          required=(WAFT_UPDATER_PUBLIC_KEY TAURI_SIGNING_PRIVATE_KEY) ;;
        x86_64-unknown-linux-gnu:deb,appimage) required=() ;;
        *) fail "unsupported candidate target or incomplete package set" ;;
      esac
      for setting in ${required[@]+"${required[@]}"}; do
        value=${!setting:-}
        [[ -n "${value//[[:space:]]/}" ]] || fail "missing candidate input: $setting"
        unset value
      done
      note "candidate for isolated upgrade acceptance only. Publication remains gated."
    else
      python3 -B "$native/scripts/ci/check-upgrade-acceptance.py" ||
        fail "GPUI upgrade evidence is incomplete. Keep the installed desktop unchanged."
    fi
    identifier=app.waftmail.desktop product=Waft bin=Waft sync=app.waftmail.sync
    features=(--no-default-features --features production-identity)
    identity=production
    ;;
  *) fail "--flavour is test or production" ;;
esac

target_dir=${CARGO_TARGET_DIR:-$native/target}
mkdir -p "$target_dir"
target_dir=$(cd "$target_dir" && pwd)
stage="$target_dir/package/$flavour-$target"
out=${out:-$stage/out}

# 1. The binary: a plain release build without the e2e drivers (and, for production, with the
# desktop's identity), in the chosen target directory.
build=(build --release --locked -p waftmail-native "${features[@]}")
built="$target_dir/release"
if [ "$target" != "$host" ]; then
  build+=(--target "$target")
  built="$target_dir/$target/release"
fi
# The lowest macOS each package is built for, as low as the desktop really goes: Apple silicon
# starts at macOS 11; on Intel the desktop's binary says 10.13 but calls SecTrustEvaluateWithError
# (macOS 10.14) to check every TLS certificate, so 10.14 is where it works. The binary, its C and
# Objective-C code and GPUI's Metal shaders (vendor/gpui_platform_apple/build.rs) are built for
# this version, LSMinimumSystemVersion says it, and check-macos-imports.py fails the package if
# it needs anything newer without a weak reference. Built for, not run on: CI's Macs run 26.
case "$target" in
  aarch64-apple-darwin) macos_min=11.0 ;;
  x86_64-apple-darwin) macos_min=10.14 ;;
  *) macos_min= ;;
esac
if [ "$os" = macos ]; then
  export MACOSX_DEPLOYMENT_TARGET=$macos_min
fi
# Stripped, as the desktop's release profile strips it (src-tauri/Cargo.toml `strip = true`):
# the workspace's release profile keeps line tables for the tests' backtraces, which would make
# every package several times larger. What the checks look for is data, not symbols.
export CARGO_PROFILE_RELEASE_STRIP=true
note "$flavour: $cargo ${build[*]}"
# Package the executable this build reports, not whatever is at the usual path: a cargo that
# builds elsewhere (one that ignores CARGO_TARGET_DIR) would leave an older binary there, perhaps
# the other flavour's.
mkdir -p "$stage"
messages="$stage/build-messages.json"
(cd "$native" && "$cargo" "${build[@]}" --message-format=json-render-diagnostics > "$messages")
executable=$(node -e '
  const lines = require("fs").readFileSync(process.argv[1], "utf8").split("\n");
  for (const line of lines) {
    if (!line.startsWith("{")) continue;
    const m = JSON.parse(line);
    if (m.reason === "compiler-artifact" && m.target.name === "waftmail-native" && m.executable) {
      console.log(m.executable);
    }
  }' "$(win "$messages")" | tail -n 1)
[ -n "$executable" ] || fail "$cargo reported no waftmail-native executable"
command -v cygpath > /dev/null && executable=$(cygpath -u "$executable")
[ "$executable" = "$built/waftmail-native$exe" ] \
  || note "$cargo built $executable, not $built/waftmail-native$exe; packaging what it built"

# 2. Staged for the bundler under the name the bundle runs it by, and checked there: this file
# is what goes into every installer below.
rm -rf "$stage"
mkdir -p "$stage/src" "$stage/target/$target/release" "$out"
staged="$stage/target/$target/release/$bin$exe"
cp "$executable" "$staged"
sh "$native/scripts/ci/check-release-binary.sh" --packaged --identity "$identity" "$staged"
note "$staged: $flavour identity, no test features, no e2e drivers"

# 3. A Tauri project around it: a manifest naming the binary (the bundler reads its [[bin]]; no
# code is compiled from it) and the bundle configuration, the desktop's (src-tauri/tauri.conf.json)
# with the native client's names. The icons, DMG artwork and NSIS images and hooks are the
# desktop's own files.
cat > "$stage/Cargo.toml" <<EOF
# Generated by native/scripts/package/package.sh for the Tauri bundler; never built.
[package]
name = "waftmail-native-package"
version = "$version"
edition = "2021"
publish = false

[[bin]]
name = "$bin"
path = "src/main.rs"

[workspace]
EOF
echo 'fn main() {}' > "$stage/src/main.rs"
[ "$os" = macos ] && cp "$here/Info.plist" "$stage/Info.plist"
sed "s/__WAFT_IDENTIFIER__/$identifier/" "$here/main.desktop" > "$stage/main.desktop"

mac_identity="" icloud=0
if [ "$os" = macos ]; then
  apple_cert=0
  for v in APPLE_CERTIFICATE APPLE_CERTIFICATE_PASSWORD APPLE_SIGNING_IDENTITY; do
    if [ -n "${!v:-}" ]; then apple_cert=$((apple_cert + 1)); else unset "$v"; fi
  done
  case "$apple_cert" in
    0) mac_identity="-"; note "no Apple signing secrets: the app is signed ad hoc and not notarized" ;;
    3) note "signing with the Developer ID in APPLE_SIGNING_IDENTITY" ;;
    *) fail "APPLE_CERTIFICATE, APPLE_CERTIFICATE_PASSWORD and APPLE_SIGNING_IDENTITY go together" ;;
  esac
  # macOS opens an app with these entitlements only if it carries a profile that allows them.
  if [ "$apple_cert" = 3 ] && [ -n "${APPLE_PROVISIONING_PROFILE:-}" ]; then
    profile="$stage/embedded.provisionprofile"
    printf '%s' "$APPLE_PROVISIONING_PROFILE" | base64 --decode > "$profile" || fail "APPLE_PROVISIONING_PROFILE is not Base64"
    python3 -I "$here/icloud-entitlements.py" "$profile" "$identifier" "$sync" > "$stage/Entitlements.plist" ||
      fail "APPLE_PROVISIONING_PROFILE cannot be used"
    icloud=1
    note "signed for iCloud, sync through $sync"
  elif [ "$apple_cert" = 3 ]; then
    echo "::warning::No APPLE_PROVISIONING_PROFILE: this app cannot sync through iCloud."
  fi
  notarize=0
  for v in APPLE_ID APPLE_PASSWORD APPLE_TEAM_ID; do
    if [ -n "${!v:-}" ]; then notarize=$((notarize + 1)); else unset "$v"; fi
  done
  if [ "$notarize" = 3 ] && [ "$apple_cert" = 0 ]; then
    note "Apple ID secrets without the signing secrets: not notarized"
    unset APPLE_ID APPLE_PASSWORD APPLE_TEAM_ID
    notarize=0
  elif [ "$notarize" != 0 ] && [ "$notarize" != 3 ]; then
    fail "APPLE_ID, APPLE_PASSWORD and APPLE_TEAM_ID go together"
  fi
fi

PRODUCT="$product" BIN="$bin" VERSION="$version" MACOS_MIN="$macos_min" IDENTIFIER="$identifier" REPO="$(win "$repo")" \
  MAC_IDENTITY="$mac_identity" ICLOUD="$icloud" STAGE="$(win "$stage")" node - <<'JS'
const { join } = require("node:path");
const { readFileSync, writeFileSync } = require("node:fs");
const env = process.env;
const desktop = JSON.parse(readFileSync(join(env.REPO, "src-tauri/tauri.conf.json"), "utf8"));
const src = (p) => join(env.REPO, "src-tauri", p);
const bundle = desktop.bundle;
// A previous silent install may not have saved its MUI language. The GPUI
// template handles this before the first installer page, when install hooks
// cannot yet run. Keep the desktop's six-language selector on interactive installs.
const desktopHook = readFileSync(src(bundle.windows.nsis.installerHooks), "utf8");
const postInstall = "!macro NSIS_HOOK_POSTINSTALL";
if (desktopHook.split(postInstall).length !== 2) throw new Error("Expected one NSIS post-install hook");
// The automatic MUI save runs on the InstFiles page, which /S can skip.
// Use the template's own key. This is separate from the app's initial language.
const nativeHook = desktopHook
  .replace(/^[ \t]*!define[ \t]+MUI_LANGDLL_ALWAYSSHOW[ \t]*\r?$/gm, "")
  .replace(postInstall, () => [
    postInstall,
    '  WriteRegStr "${MUI_LANGDLL_REGISTRY_ROOT}" "${MUI_LANGDLL_REGISTRY_KEY}" "${MUI_LANGDLL_REGISTRY_VALUENAME}" $LANGUAGE',
  ].join("\n"));
if (/^[ \t]*!define[ \t]+MUI_LANGDLL_ALWAYSSHOW\b/m.test(nativeHook)) {
  throw new Error("The NSIS installer must not force a language dialog during updates");
}
const installerHooks = join(env.STAGE, "language-selector.nsh");
writeFileSync(installerHooks, nativeHook);
const config = {
  productName: env.PRODUCT,
  mainBinaryName: env.BIN,
  version: env.VERSION,
  identifier: env.IDENTIFIER,
  build: {},
  app: { windows: [], security: { csp: null } },
  bundle: {
    active: true,
    targets: "all",
    createUpdaterArtifacts: false,
    icon: bundle.icon.map(src),
    macOS: {
      ...(env.MAC_IDENTITY ? { signingIdentity: env.MAC_IDENTITY } : {}),
      ...(env.ICLOUD === "1" ? {
        entitlements: join(env.STAGE, "Entitlements.plist"),
        files: { "embedded.provisionprofile": join(env.STAGE, "embedded.provisionprofile") },
      } : {}),
      minimumSystemVersion: env.MACOS_MIN,
      dmg: { ...bundle.macOS.dmg, background: src(bundle.macOS.dmg.background) },
    },
    linux: {
      // The bundler adds libwebkit2gtk and libgtk-3 to Depends; package.sh rewrites Depends
      // from the binary's own libraries after bundling (the native client has no WebView).
      deb: { ...bundle.linux.deb, desktopTemplate: join(env.STAGE, "main.desktop") },
      appimage: {},
    },
    windows: {
      // No WebView, so no WebView2 bootstrapper.
      webviewInstallMode: { type: "skip" },
      nsis: {
        ...bundle.windows.nsis,
        template: join(env.REPO, "native/scripts/package/nsis/installer.nsi"),
        installerHooks,
        installerIcon: src(bundle.windows.nsis.installerIcon),
        uninstallerIcon: src(bundle.windows.nsis.uninstallerIcon),
        headerImage: src(bundle.windows.nsis.headerImage),
        sidebarImage: src(bundle.windows.nsis.sidebarImage),
      },
    },
  },
};
writeFileSync(join(env.STAGE, "tauri.conf.json"), JSON.stringify(config, null, 2) + "\n");
JS

tauri_cli="$repo/node_modules/@tauri-apps/cli/tauri.js"
[ -f "$tauri_cli" ] || fail "no Tauri CLI at $tauri_cli: run pnpm install --frozen-lockfile in $repo"
ci=()
[ -n "${CI:-}" ] && ci=(--ci)
note "bundling $bundles for $target"
(
  cd "$stage"
  if [[ "$os" == macos && "${apple_cert:-0}" == 3 ]]; then
    export APPLE_CERTIFICATE APPLE_CERTIFICATE_PASSWORD APPLE_SIGNING_IDENTITY
    if [[ "$notarize" == 3 ]]; then export APPLE_ID APPLE_PASSWORD APPLE_TEAM_ID; fi
  fi
  CARGO_TARGET_DIR="$(win "$stage/target")" TAURI_APP_PATH="$(win "$stage")" TAURI_FRONTEND_PATH="$(win "$stage")" \
    node "$(win "$tauri_cli")" bundle --target "$target" --bundles "$bundles" ${ci[@]+"${ci[@]}"}
)
bundle_dir="$stage/target/$target/release/bundle"

# 4. Checked, collected and, where the secrets are there, signed.
sign_update() {
  if [ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]; then
    note "no TAURI_SIGNING_PRIVATE_KEY: $(basename "$1") has no updater signature"
    return
  fi
  (
    cd "$repo" || exit 1
    export TAURI_SIGNING_PRIVATE_KEY TAURI_SIGNING_PRIVATE_KEY_PASSWORD
    node "$(win "$tauri_cli")" signer sign --app-version "$version" "$(win "$1")" >/dev/null 2>&1
  ) || fail "updater signing failed for $1"
  [ -s "$1.sig" ] || fail "no signature made for $1"
}

shopt -s nullglob
case "$os" in
  macos)
    arch=x86_64
    case "$target" in aarch64-*) arch=arm64 ;; esac
    if [[ ",$bundles," == *,app,* ]]; then
      app="$bundle_dir/macos/$product.app"
      [ -d "$app" ] || fail "no $app"
      plist="$app/Contents/Info.plist"
      want() { [ "$(/usr/libexec/PlistBuddy -c "Print $1" "$plist")" = "$2" ] || fail "Info.plist $1 is not $2"; }
      want CFBundleIdentifier "$identifier"
      want CFBundleExecutable "$bin"
      want CFBundleName "$product"
      want CFBundleShortVersionString "$version"
      want CFBundleIconFile icon.icns
      want CFBundleIconName Icon
      /usr/libexec/PlistBuddy -c 'Print NSLocalNetworkUsageDescription' "$plist" > /dev/null
      test -s "$app/Contents/Resources/Assets.car" || fail "no Assets.car (the system app icon)"
      test -s "$app/Contents/Resources/icon.icns" || fail "no icon.icns"
      [ "$(lipo -archs "$app/Contents/MacOS/$bin")" = "$arch" ] || fail "$bin is not $arch"
      want LSMinimumSystemVersion "$macos_min"
      # LC_BUILD_VERSION's minos, or LC_VERSION_MIN_MACOSX's version on older targets.
      minos=$(otool -l "$app/Contents/MacOS/$bin" | awk '/cmd LC_BUILD_VERSION/ { b = 1 } /cmd LC_VERSION_MIN_MACOSX/ { v = 1 }
        b && $1 == "minos" { print $2; exit } v && $1 == "version" { print $2; exit }')
      [ "$minos" = "$macos_min" ] || fail "$bin is built for macOS $minos, not $macos_min"
      python3 -I "$native/scripts/package/check-macos-imports.py" "$app/Contents/MacOS/$bin"
      # Signing rewrote the binary's signature; what it runs is still the checked build.
      sh "$native/scripts/ci/check-release-binary.sh" --packaged --identity "$identity" "$app/Contents/MacOS/$bin"
      codesign --verify --deep --strict "$app"
      if [ "$icloud" = 1 ]; then
        cmp -s "$stage/embedded.provisionprofile" "$app/Contents/embedded.provisionprofile" || fail "no provisioning profile in the app"
        codesign --display --entitlements - --xml "$app" 2> /dev/null | grep -Fq "$sync" || fail "the app is not signed for iCloud"
        # A renewed certificate needs a new profile; with the old one macOS would not open the app.
        codesign --display --extract-certificates="$stage/signed-by-" "$app" 2> /dev/null
        python3 -I "$here/icloud-entitlements.py" --signed-by "$stage/signed-by-0" "$stage/embedded.provisionprofile" ||
          fail "APPLE_PROVISIONING_PROFILE cannot be used"
      fi
      # The updater archive, as the release names it: `<Product>.app/…` inside.
      archive="$out/$product.app.tar.gz"
      [ "$arch" = x86_64 ] && archive="$out/${product}_x64.app.tar.gz"
      COPYFILE_DISABLE=1 tar --no-mac-metadata -czf "$archive" -C "$bundle_dir/macos" "$product.app"
      tar -tzf "$archive" | grep -qxF "$product.app/Contents/MacOS/$bin" || fail "$archive does not hold $product.app"
      sign_update "$archive"
    fi
    if [[ ",$bundles," == *,dmg,* ]]; then
      dmgs=("$bundle_dir"/dmg/*.dmg)
      [ "${#dmgs[@]}" = 1 ] || fail "expected one DMG in $bundle_dir/dmg"
      if [ "${notarize:-0}" = 3 ]; then
        (export APPLE_ID APPLE_PASSWORD APPLE_TEAM_ID
         bash "$repo/.github/scripts/notarize-macos-dmg.sh" "${dmgs[0]}")
      fi
      cp "${dmgs[0]}" "$out/"
    fi
    ;;
  windows)
    setups=("$bundle_dir"/nsis/*-setup.exe)
    [ "${#setups[@]}" = 1 ] || fail "expected one NSIS installer in $bundle_dir/nsis"
    cp "${setups[0]}" "$out/"
    sign_update "$out/$(basename "${setups[0]}")"
    ;;
  linux)
    for deb in "$bundle_dir"/deb/*.deb; do
      # Depends from what the binary links (dpkg-shlibdeps), plus what it opens at run time:
      # Vulkan for wgpu, GTK 3 for the notification-area icon, the AppIndicator library the
      # tray-icon crate loads, and the fonts and drivers the desktop's package recommends.
      work="$stage/deb-rewrite"
      rm -rf "$work"
      # dpkg-deb -R makes only the last directory of its target.
      mkdir -p "$work/debian"
      dpkg-deb -R "$deb" "$work/root"
      printf 'Source: waftmail-native\n\nPackage: waftmail-native\nArchitecture: any\n' > "$work/debian/control"
      linked=$(cd "$work" && dpkg-shlibdeps -O "root/usr/bin/$bin" 2>/dev/null | sed -n 's/^shlibs:Depends=//p')
      [ -n "$linked" ] || fail "dpkg-shlibdeps found nothing for $bin"
      depends="$linked, libvulkan1, libgtk-3-0, libxkbcommon-x11-0"
      control="$work/root/DEBIAN/control"
      grep -v '^Depends:\|^Recommends:' "$control" > "$control.new"
      { cat "$control.new"; echo "Depends: $depends"; echo "Recommends: libayatana-appindicator3-1, mesa-vulkan-drivers, fonts-noto-cjk"; } > "$control"
      rm "$control.new"
      grep -q 'libwebkit2gtk' "$control" && fail "the package still depends on WebKitGTK"
      dpkg-deb --root-owner-group --build "$work/root" "$deb" > /dev/null
      dpkg-deb -f "$deb" Package Version Depends Recommends
      [ "$(dpkg-deb -f "$deb" Package)" = "$(echo "$product" | tr 'A-Z ' 'a-z-')" ] || fail "unexpected package name"
      # Read the entire rebuilt archive once. With pipefail, grep -q closing
      # the pipe on a match can make dpkg-deb's tar report a write error.
      dpkg-deb -c "$deb" > "$work/contents" || fail "cannot list the contents of $deb"
      grep -Fq "/usr/share/applications/$product.desktop" "$work/contents" || fail "no desktop entry in $deb"
      grep -q '/usr/share/icons/hicolor/.*/apps/.*\.png$' "$work/contents" || fail "no icons in $deb"
      rm -rf "$work"
      cp "$deb" "$out/"
    done
    for appimage in "$bundle_dir"/appimage/*.AppImage; do cp "$appimage" "$out/"; done
    ;;
esac

sum() { if command -v sha256sum > /dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }
(cd "$out" && rm -f SHA256SUMS.txt && files=(*) && sum "${files[@]}" > SHA256SUMS.txt)
note "installers in $out:"
ls -l "$out"
