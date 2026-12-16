#!/bin/bash
# Adds to a seeded data directory (`waftmail-native --data-dir <dir> --seed`) what the "thread"
# comparisons show on "Re: Re: Re: Migration window for the EU cluster" (THREAD_EXTRAS in
# ui-reference/main-window.tsx): two attachments on its 3rd message and two people in Cc on its
# 4th. Messages are taken in date order, so the ids the seed gives them don't matter.
#
# Usage: scripts/seed-thread-extras.sh <data-dir>
set -euo pipefail
dir=${1:?usage: scripts/seed-thread-extras.sh <data-dir>}
case "$dir" in *app.waftmail*) echo "refusing to touch the app's own data" >&2; exit 1 ;; esac
db="$dir/waftmail.sqlite"
thread=$(sqlite3 "$db" "select thread_id from messages where subject = 'Re: Re: Re: Migration window for the EU cluster' limit 1")
[ -n "$thread" ] || { echo "no seeded migration conversation in $db" >&2; exit 1; }
nth() { sqlite3 "$db" "select id from messages where thread_id = '$thread' order by date limit 1 offset $(($1 - 1))"; }
third=$(nth 3)
fourth=$(nth 4)
sqlite3 "$db" <<SQL
delete from attachments where message_id = '$third';
insert into attachments (id, message_id, filename, mime_type, size, is_inline)
  values ('$third:att:0', '$third', 'eu-cluster-rollback-plan-final-v3-reviewed.pdf', 'application/pdf', 182340, 0),
         ('$third:att:1', '$third', 'migration-timeline.xlsx', 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet', 48212, 0);
update messages set cc_json = '[{"name":"Jonas Weber","email":"jonas@lumen.example"},{"name":"Mei Tan","email":"mei@lumen.example"}]'
  where id = '$fourth';
SQL
echo "added attachments to $third and Cc to $fourth"
