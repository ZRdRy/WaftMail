#!/bin/bash
# Check the installed GPUI client's own welcome state without advancing it.
# The visible Get started button and the actual click are checked separately.
set -euo pipefail

database=${1:?expected the fresh installation database}
phase=${2:?expected the welcome phase}
case "$phase" in
  before-click) expected='1|0|0' ;;
  after-click|after-restart) expected='1|1|1' ;;
  *) echo 'Unknown welcome phase' >&2; exit 2 ;;
esac

# A pre-existing mailbox also contains mail. Only a freshly seeded profile is
# marked as new. An intro entry of any kind before interaction is a regression.
state=$(/usr/bin/sqlite3 -readonly -batch -bail -noheader -list -separator '|' "$database" <<'SQL'
SELECT
  EXISTS(SELECT 1 FROM kv_settings WHERE key='ui.firstRun.freshDesktop' AND json_extract(value_json,'$')='1'),
  EXISTS(SELECT 1 FROM kv_settings WHERE key='ui.firstRun.intro'),
  EXISTS(SELECT 1 FROM kv_settings WHERE key='ui.firstRun.intro' AND json_extract(value_json,'$')='1');
SQL
)
if [[ "$state" != "$expected" ]]; then
  echo "::error::Unexpected welcome state ($phase). Fresh profile, intro present, intro complete: $state" >&2
  exit 1
fi
echo "Verified GPUI welcome state ($phase)."
