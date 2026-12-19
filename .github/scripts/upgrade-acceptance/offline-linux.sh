#!/usr/bin/env bash
# The download and install are finished. Make an empty, non-routable
# desktop for this single job. Do not pass any of the runner's tokens or
# command files on to the desktop, fixture, or installed applications.
set -euo pipefail
test "${GITHUB_ACTIONS:-}" = true
test "${RUNNER_ENVIRONMENT:-}" = github-hosted
test "${GITHUB_REPOSITORY:-}" = peng2132/WaftMail
# The version taking over: a signed candidate's own, or the pinned 0.5.0 inspection packages.
incoming=0.5.0
if [[ "${WAFT_CANDIDATE_UI:-0}" == 1 ]]; then
  incoming=$VERSION
  [[ "$incoming" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ && "$incoming" != 0.[0-4].* ]]
  [[ "$GITHUB_REF" == "refs/tags/v$incoming-rc."* && "${GITHUB_REF#"refs/tags/v$incoming-rc."}" =~ ^[1-9][0-9]*$ ]]
  test "$GITHUB_WORKFLOW_REF" = "peng2132/WaftMail/.github/workflows/gpui-candidate.yml@$GITHUB_REF"
  test "$GITHUB_WORKFLOW_SHA" = "$GITHUB_SHA"
  test "$GITHUB_RUN_ATTEMPT" = 1
  test "${RUNNER_TEMP##*/}" = "saved-by-ui-$DELIVERY"
  test "$FAULTS" = 1
else
  test "${GITHUB_REF:-}" = refs/heads/codex/gpui-acceptance-20261214
fi
test "${GITHUB_EVENT_NAME:-}" = push
test "$(git rev-parse HEAD)" = "$GITHUB_SHA"
test -z "${GH_TOKEN:-}${GITHUB_TOKEN:-}${TAURI_SIGNING_PRIVATE_KEY:-}"
test "$(id -u)" -ne 0
[[ "${FAULTS:-}" == 0 || "$FAULTS" == 1 || "$FAULTS" == 2 || "$FAULTS" == 4 ]]
[[ "$INBOX_ONLY" == 0 || ( "$INBOX_ONLY" == 1 && "$FAULTS" == 2 ) ]]
umask 077
work=$(mktemp -d "$RUNNER_TEMP/waft-private.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
mkdir -m 700 "$work"/{home,data,runtime,tmp}
case "${DELIVERY:-}" in
  AppImage)
    cp -- "$RUNNER_TEMP/Waft_0.4.8_amd64.AppImage" "$work/original.AppImage"
    cp -- "$RUNNER_TEMP/inspected/Waft_${incoming}_amd64.AppImage" "$work/incoming.AppImage"
    ;;
  deb)
    # Pin both installers before any application runs; recheck at installation.
    current="$RUNNER_TEMP/inspected/Waft_${incoming}_amd64.deb"
    previous="$RUNNER_TEMP/Waft_0.4.8_amd64.deb"
    current_hash=$(sha256sum "$current" | cut -d ' ' -f1)
    prior_hash=b8c157687b444b92b03f634c983fa82735f80537fd028e0b1f4447ae8b28c027
    ;;
  *) exit 1 ;;
esac
# The desktop gets only a fresh network namespace. Do not run
# repository code or fixture processes as root. No host networking fallback.
sudo -n /usr/bin/unshare --net --mount --propagation private /bin/sh -ec '
  /usr/sbin/ip link set lo up
  if [ "$6" = 1 ]; then
    # Only this namespace sees the bounded volume. Never fill the host disk.
    /usr/bin/mount -t tmpfs -o "size=192m,nosuid,nodev,mode=0700,uid=$1,gid=$2" tmpfs "$4/data"
  fi
  # The normal AppImage runtime uses the distro fusermount helper as a
  # non-root user. Debian packages need no such helper.
  flag=--no-new-privs
  if [ "$5" = AppImage ]; then flag=; fi
  exec /usr/bin/setpriv --reuid="$1" --regid="$2" --clear-groups $flag \
    /usr/bin/env -i PATH=/usr/bin:/bin LANG=C.UTF-8 LC_ALL=C.UTF-8 \
    GITHUB_ACTIONS=true RUNNER_ENVIRONMENT=github-hosted GITHUB_REPOSITORY=peng2132/WaftMail \
    USER="$3" LOGNAME="$3" HOME="$4/home" RUNNER_TEMP="$4" TMPDIR="$4/tmp" \
    XDG_DATA_HOME="$4/data" XDG_RUNTIME_DIR="$4/runtime" \
    GDK_BACKEND=x11 WEBKIT_DISABLE_DMABUF_RENDERER=1 GTK_A11Y=1 WAFT_DELIVERY="$5" WAFT_FAULTS="$6" \
    WAFT_INBOX_ONLY="$7" WAFT_CANDIDATE_UI="$8" \
    timeout -k 10s 470s native/scripts/ci/x11-session.sh \
    /usr/bin/python3 -IB .github/scripts/upgrade-acceptance/old_linux_ui.py
' waft-offline "$(id -u)" "$(id -g)" "$(id -un)" "$work" "$DELIVERY" "$FAULTS" "$INBOX_ONLY" "${WAFT_CANDIDATE_UI:-0}" &
desktop=$!
finish() {
  if kill -0 "$desktop" 2>/dev/null; then
    kill "$desktop" 2>/dev/null || :
    wait "$desktop" || :
  fi
  rm -rf -- "$work"
}
trap finish EXIT

# Serve exactly two pre-defined switches. A request carries no command,
# arguments, path, package or other data from the desktop. No sudo inside it.
switch_package() {
  local phase=$1 asset=$2 digest=$3 version=$4
  until test -f "$work/$phase-request"; do
    if ! jobs -pr | grep -qx "$desktop"; then
      wait "$desktop" || :
      echo "Desktop stopped before $phase"
      exit 1
    fi
    sleep 0.25
  done
  test ! -L "$asset"
  test "$(sha256sum "$asset" | cut -d ' ' -f1)" = "$digest"
  sudo -n /usr/bin/apt-get -q --no-remove --no-install-recommends --allow-downgrades install -y "$asset"
  test "$(dpkg-query -W -f='${Version}' waft)" = "$version"
  echo "deb phase=$phase version=$version"
  mkdir -- "$work/$phase-done"
}
if [[ "$DELIVERY" == deb ]]; then
  switch_package upgrade "$current" "$current_hash" "$incoming"
  switch_package rollback "$previous" "$prior_hash" 0.4.8
fi
wait "$desktop"
trap - EXIT
rm -rf -- "$work"
