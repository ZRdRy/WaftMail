#!/usr/bin/env bash
# The download and install are finished. Make an empty, non-routable
# desktop for this single job. Do not pass any of the runner's tokens or
# command files on to the desktop, fixture, or installed applications.
set -euo pipefail
test "${GITHUB_ACTIONS:-}" = true
test "${RUNNER_ENVIRONMENT:-}" = github-hosted
test "${GITHUB_REPOSITORY:-}" = peng2132/WaftMail
test "${GITHUB_REF:-}" = refs/heads/codex/gpui-acceptance-20261214
test "${GITHUB_EVENT_NAME:-}" = push
test "$(git rev-parse HEAD)" = "$GITHUB_SHA"
test -z "${GH_TOKEN:-}${GITHUB_TOKEN:-}${TAURI_SIGNING_PRIVATE_KEY:-}"
test "$(id -u)" -ne 0
umask 077
work=$(mktemp -d "$RUNNER_TEMP/waft-private.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
mkdir -m 700 "$work"/{home,data,runtime,tmp}
# The privileged operation is only a fresh network namespace. Do not run
# repository code or fixture processes as root. No host networking fallback.
sudo -n /usr/bin/unshare --net /bin/sh -ec '
  /usr/sbin/ip link set lo up
  exec /usr/bin/setpriv --reuid="$1" --regid="$2" --clear-groups --no-new-privs \
    /usr/bin/env -i PATH=/usr/bin:/bin LANG=C.UTF-8 LC_ALL=C.UTF-8 \
    GITHUB_ACTIONS=true RUNNER_ENVIRONMENT=github-hosted GITHUB_REPOSITORY=peng2132/WaftMail \
    USER="$3" LOGNAME="$3" HOME="$4/home" RUNNER_TEMP="$4" TMPDIR="$4/tmp" \
    XDG_DATA_HOME="$4/data" XDG_RUNTIME_DIR="$4/runtime" \
    GDK_BACKEND=x11 WEBKIT_DISABLE_DMABUF_RENDERER=1 GTK_A11Y=1 \
    timeout -k 10s 330s native/scripts/ci/x11-session.sh \
    /usr/bin/python3 -IB .github/scripts/upgrade-acceptance/old_linux_ui.py
' waft-offline "$(id -u)" "$(id -g)" "$(id -un)" "$work"
