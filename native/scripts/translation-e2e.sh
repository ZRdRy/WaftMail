#!/bin/bash
# Mail translation end to end in the native client, on a seeded database and through the mail
# core, without any real service: a local stand-in model (scripts/mock-llm-translate.py) is set
# as the custom OpenAI-compatible engine, then the conversation "Re: Re: Re: Migration window for
# the EU cluster" (seven messages) is translated, a folded message opened while it is, and the
# original shown again (`--demo reader-translate-e2e:<url>`). Prints the client's report and
# what the stand-in model was asked. Keys stay in the in-memory credential store.
#
# With MOCK_LLM_FAIL=1 the stand-in refuses every request: the client reports the error (its
# toast) and shows the original again.
#
# Usage: scripts/translation-e2e.sh [out-dir, default target/translation-e2e]
# Needs a release build of the client.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:-target/translation-e2e}
case "$out" in *app.waftmail*) echo "refusing a path under the app's own data" >&2; exit 1 ;; esac
rm -rf "$out"
mkdir -p "$out"
data="$out/data"

python3 scripts/mock-llm-translate.py "$out/requests.log" > "$out/mock-port.txt" &
mock=$!
trap 'kill $mock 2>/dev/null || true; kill $app 2>/dev/null || true' EXIT
app=
for _ in $(seq 50); do [ -s "$out/mock-port.txt" ] && break; sleep 0.1; done
port=$(head -1 "$out/mock-port.txt")

# Seed the database, then find the conversation.
./target/release/waftmail-native --data-dir "$data" --seed >"$out/seed.txt" 2>&1 &
app=$!
for _ in $(seq 100); do [ -f "$data/waftmail.sqlite" ] && break; sleep 0.1; done
sleep 4
kill $app 2>/dev/null || true
wait $app 2>/dev/null || true
thread=$(sqlite3 -readonly "$data/waftmail.sqlite" "select thread_id from messages where subject = 'Re: Re: Re: Migration window for the EU cluster' limit 1")
[ -n "$thread" ] || { echo "no seeded migration conversation" >&2; exit 1; }

NO_PROXY=127.0.0.1,localhost no_proxy=127.0.0.1,localhost \
  ./target/release/waftmail-native --data-dir "$data" --select "$thread" \
  --demo "reader-translate-e2e:http://127.0.0.1:$port/v1" >"$out/client.txt" 2>&1 &
app=$!
sleep "${WAFT_E2E_WAIT:-9}"
kill $app 2>/dev/null || true
wait $app 2>/dev/null || true
grep "reader-translate-e2e" "$out/client.txt" || { echo "no report from the client" >&2; cat "$out/client.txt" >&2; exit 1; }
echo "== stand-in model requests"
cat "$out/requests.log" 2>/dev/null || echo "(none)"

# Settings › 翻译 on the same database: the custom engine's fields and a key (checked against
# the stand-in model first), 测试翻译, 清除缓存 (the translations cached above) and 清除密钥.
: > "$out/requests.log"
NO_PROXY=127.0.0.1,localhost no_proxy=127.0.0.1,localhost \
  ./target/release/waftmail-native --data-dir "$data" \
  --demo "settings-translation-e2e:http://127.0.0.1:$port/v1" >"$out/settings.txt" 2>&1 &
app=$!
sleep "${WAFT_E2E_SETTINGS_WAIT:-8}"
kill $app 2>/dev/null || true
wait $app 2>/dev/null || true
grep "settings-translation-e2e" "$out/settings.txt" || { echo "no settings report from the client" >&2; cat "$out/settings.txt" >&2; exit 1; }
echo "== stand-in model requests from the settings page"
cat "$out/requests.log" 2>/dev/null || echo "(none)"

# A plain-text mail (its text in one <pre>, as Gmail and Outlook mail without an HTML part is
# shown) with quoted lines and a signature, synced from a loopback IMAP server and translated
# against a loopback model: tests/plain_text_translation_e2e.rs.
echo "== plain-text mail"
cargo test --release -p waftmail-native --test plain_text_translation_e2e -- --nocapture 2>&1 \
  | grep -E '^\[plain-e2e\]|^test result' | cut -c1-300
