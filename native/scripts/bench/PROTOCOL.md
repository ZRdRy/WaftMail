# Benchmark driver protocol

Both clients carry a small benchmark-only driver. The desktop app gets it from the scratch
copy's patch (`desktop/`), the native client from `--demo bench:<scenario>`
(`apps/waftmail/src/app/bench.rs`). Both drivers do the same things through the same paths a
user's input takes, and print the same lines, so `run.py` can treat them alike.

## Inputs

- Scenario: native `--demo bench:<scenario>`; desktop `WAFT_BENCH=<scenario>`.
- `WAFT_BENCH_PLAN=<plan.json>`: the thread ids the scenarios use (written by `seed.py`):

  ```json
  {
    "complex": "<thread id>",
    "simple": "<thread id>",
    "images": ["<thread id>", "..."],
    "translate": ["<thread id>", "..."],
    "accounts": ["acct-personal", "acct-work", "acct-team"]
  }
  ```

- `WAFT_BENCH_MOCK_LLM=http://127.0.0.1:<port>/v1`: the loopback stand-in model
  (`scripts/mock-llm-translate.py`); the database already names it as the custom
  OpenAI-compatible engine with no key.

## Output

One line per event on stderr, nothing else on the same line:

```
[bench] <epoch ms, 1 decimal> <event> key=value key=value ...
```

The timestamp is wall-clock (Unix epoch) milliseconds, so it lines up with the launcher's and
the sampler's clocks.

## Shared definitions

- **Frame after X**: the first frame callback after the app's state shows X (WebKit:
  `requestAnimationFrame`; GPUI: the next frame the window draws, `on_next_frame`). Its
  timestamp is the event's time.
- **Shown** (a conversation): the reader shows that conversation and its newest message's body
  is laid out (desktop: the body frame has loaded and has a height; native: the body view has
  its layout).
- `t0` is taken immediately before the input is dispatched.

## Events

| Event | Fields | Meaning |
|---|---|---|
| `first-list-frame` | `rows` | Frame after the message list first shows at least one row. |
| `scenario-start` | `name` | The driver starts the scenario (3 s after `first-list-frame`). |
| `open` | `id`, `ms`, `kind` | A conversation opened: `ms` = frame after shown − t0. `kind` = `read`, `complex`, `simple`, `image`, `translate`. |
| `images` | `id`, `ms`, `count` | Image mails only: frame after every picture of the body has decoded − t0 (omitted if the app cannot tell). |
| `translate` | `id`, `ms`, `dir` | `dir=on`: T pressed → frame after the translation is shown; `dir=off`: T pressed → frame after the original is shown. |
| `account` | `id`, `ms` | Account (or `all`) chosen in the sidebar → frame after the list shows that scope's rows. |
| `compose-open` | `ms` | ⌘N → first frame of the compose window with its editor. |
| `compose-close` | `ms` | The compose window's close button (empty draft, nothing asked) → window gone. |
| `settings-open` / `settings-close` | `ms` | ⌘, → frame after Settings shows / ⌘, again (or Esc) → frame after it has gone. |
| `scroll` | `frames`, `seconds`, `p50`, `p95`, `p99`, `max`, `over2x`, `stalls50` | List scrolled at a fixed speed; frame-to-frame intervals in ms. `over2x` = intervals longer than twice the median, `stalls50` = intervals over 50 ms. |
| `minimize` / `restore` | `ms` (restore only) | Window miniaturized / restored → frame after the list shows. |
| `hide` / `show` | `ms` (show only) | Window closed to the background (its close button, 关闭窗口后继续在后台收信 on) / brought back as the Dock icon does → frame after the list shows. |
| `mark` | `label` | Phase boundaries (`read-100`, `read-500`, `read-1000`, `loop-<n>`, …). |
| `done` | | The scenario finished; the app stays open for the cool-down. |

## Scenarios

All scenarios start in the unified Inbox 3 s after `first-list-frame`, with its first
conversation open: both clients open it by themselves at start (the native driver logs
`mark label=selected-at-start`), so the first J goes to the second row in both.

| Scenario | What the driver does |
|---|---|
| `idle` | Nothing. |
| `read:<n>` | Presses J `n` times (the hotkey path). After each press waits until the next conversation is shown, logs `open kind=read`, waits 150 ms. Marks `read-100`, `read-500`, `read-1000` when reached. The list loads its next page as J nears the end, as it does for a user. |
| `complex:<n>` | `n` times: open `plan.complex` (as a click on its row does), wait 300 ms, open `plan.simple`, wait 300 ms. |
| `images` | Opens each of `plan.images` in turn (as a click does), logs `open kind=image` and `images`, waits 300 ms. |
| `accounts:<n>` | `n` rounds over `plan.accounts` then `all`, each chosen as a sidebar click does; logs `account`; waits 300 ms. |
| `compose:<n>` | `n` times: ⌘N, logs `compose-open`, waits 500 ms, closes it with its close button, logs `compose-close`, waits 500 ms. |
| `settings:<n>` | `n` times: ⌘, → `settings-open`, wait 300 ms, ⌘, → `settings-close`, wait 300 ms. |
| `translate:<n>` | `n` times over `plan.translate` (one new mail each time while there are any): open it, press T → `translate dir=on`, wait 300 ms, press T → `translate dir=off`, wait 300 ms. |
| `scroll:<s>` | Scrolls the message list down at 2000 px/s for `s` seconds, its offset set from the elapsed time each frame, then logs `scroll`. |
| `background` | Minimize, 60 s, restore (`restore ms`), 30 s; close to the background, 180 s (past the desktop's 120 s page release), show (`show ms`), 30 s; `done`. |
| `stability:<minutes>` | Repeats one loop until the time is up: read 40 (J), complex ×3, one accounts round, compose ×2, settings ×2, translate ×2 (new mails while there are any), images ×5 (cycling), scroll 3 s. `mark label=loop-<n>` at each loop start. |
