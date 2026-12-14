# Old vs new: the performance benchmark

Compares the desktop app (Tauri + React in WebKit, `src/` and `src-tauri/`) with the native
client (Rust + GPUI, `native/apps/waftmail`) on the same machine, the same data and release
builds of both, and checks that the native client never brings up a web engine. The results and
what they mean are in `docs/native-rewrite/perf-report.md`.

macOS only (Apple silicon). Needs the Xcode command line tools (`clang`, `footprint`, `vmmap`,
`leaks`), the repository's `node_modules` (`pnpm install`), the Rust toolchain the desktop app
pins, and Python 3.

## One command

```sh
cd native
export WAFT_BENCH_WORK=/some/scratch/dir      # optional; default $TMPDIR/waft-bench
python3 scripts/bench/bench.py setup          # once: tools, both builds, the sample mailbox
python3 scripts/bench/bench.py run            # the scenario matrix, 3 repetitions (about 2.5 h)
python3 scripts/bench/bench.py run --scenarios stability --reps 1     # 30 minutes each
python3 scripts/bench/bench.py run --locked --cooldown 30 \
    --scenarios idle-cpu,read-300,complex,images,accounts,compose,settings,translate,scroll
python3 scripts/bench/bench.py analyze        # tables and charts
python3 scripts/bench/nobrowser.py all        # the no-browser check
```

Everything the runs write stays under the work directory; `analyze` writes the charts to
`docs/native-rewrite/perf/<series>/` and the tables to `<work>/results/tables.md`.

## Steps

### 1. `bench.py setup`

- Compiles `sampler.c` and `disclaim.c` into `<work>/tools`.
- Builds the native client (`cargo build --release -p waftmail-native`, under
  `scripts/locked.sh`) and copies the binary to `<work>/bin`, so other builds in the shared
  `target` can't swap it during a run. The first launch of a freshly copied unsigned binary
  waits a minute for the system's assessment; launch each binary once before measuring.
- Builds the benchmark copy of the desktop app with `desktop/prepare.sh`: the working tree's
  `src/` and `src-tauri/` are copied out of the repository, `desktop/bench.patch` is applied to
  the copy, and the copy is built with `tauri build --no-bundle` (the shipped release profile, no
  bundle, no signing). The patch gives the copy its own identity so it can't touch an installed
  WaftMail: identifier and binary `dev.waftbench.desktop` / `WaftBench`, its own keychain
  service, a data directory taken from `WAFT_BENCH_DATA_DIR` (a path under `app.waftmail*` is
  refused), no updater check, no mail sync, to-do scan, WebDAV or website icons, no intro or
  tour, and the benchmark driver (below).
- Seeds the sample mailbox with `seed.py` (below) into `<work>/golden`.

### 2. The sample mailbox (`seed.py`)

The native client's own `--seed-large 3000` writes a synthetic mailbox (three accounts on
`.test`/`.example` domains, about 3,000 conversations) in the desktop app's SQLite schema
(`waftmail-core` compiles the desktop's `db` module), so both clients open the same file.
`seed.py` then:

- gives the newest message of every generated conversation one of the 24 synthetic HTML mails
  in `native/fixtures/mail` (statements, bills, receipts, newsletters, notifications, wide
  tables, broken HTML …) in turn, so reading walks through realistic mail HTML;
- picks the mails the scenarios use from the unified inbox: a complex one (several fixtures in
  one body, about 77 KB of HTML), a simple one, 30 picture mails (eight JPEGs each, inline
  `data:` URIs, about 290 KB of HTML), and 30 English mails to translate, each different so the
  translation cache never answers;
- writes one settings row both clients read (remote pictures blocked, close to the background,
  system theme, Chinese UI);
- writes `plan.json` (the ids the drivers open) and `READY`.

Every run gets a fresh copy of this directory. No account points at a real server, and both
clients run without mail sync.

### 3. A run (`run.py`)

`run.py <native|desktop> <scenario> <rep>` runs one scenario once:

1. copies the golden data; for the desktop copy, removes its WebKit state
   (`~/Library/{WebKit,Caches,HTTPStorages}/WaftBench`);
2. for `translate` and `stability`, starts the loopback stand-in model
   (`scripts/mock-llm-translate.py`, port chosen by the system); the drivers save it as the
   translation engine through each client's own settings path;
3. launches the client through `disclaim`, so the client is its own *responsible process* and
   WebKit's WebContent, Networking and GPU processes are attributed to it rather than to the
   terminal that started it;
4. starts `sampler` on the client's pid: every 0.5 s (1 s for `stability`) it lists every
   process whose responsible pid is the client (plus its children) and records each one's
   `phys_footprint`, lifetime peak, CPU time, disk bytes, energy and GPU time
   (`proc_pid_rusage`, IORegistry `AppUsage`);
5. waits for the driver's `done`, records `footprint -t` (all those processes, by memory
   category) when the activity ends, waits the cool-down, records `footprint -t` and
   `vmmap --summary` again (and `leaks` on the main process with `--leaks`), then quits the
   client;
6. writes `meta.json`: the machine state before and after (load average, the busiest processes,
   the number of compiler and linker processes running), whether the build lock was held,
   timestamps, data-directory sizes and the run's status.

### 4. The drivers (`PROTOCOL.md`)

Both clients carry a driver for the same scenarios that acts through the same paths a user's
input takes (keyboard shortcuts for the next mail, compose and settings; the account switcher;
the reader's translate shortcut) and prints one `[bench] <epoch ms> <event> …` line per event
with its latency. The native one is `apps/waftmail/src/app/bench.rs` (`--demo bench:<scenario>`);
the desktop one is in `desktop/bench.patch` (`src/bench/`, `WAFT_BENCH=<scenario>`).

### 5. `bench.py run`

Runs the scenarios old and new back to back, alternating which client goes first in each
repetition (A B, B A, A B). `--locked` runs the pairs under the build lane of
`scripts/locked.sh`, so no build runs during them, as many pairs per turn as fit in 14
minutes; use it for CPU and latency figures. Holding the build lane doesn't make the machine
quiet: type checks take no lock, and `cargo test` has a lane of its own. So every run also
samples, every 2 s, the load average, the CPU the compilers and linkers on the machine use, and
the test lane's holder (`target/.test.lock.holder`). A turn starts only while the test lane is
free; a pair during which compilers reached 20 % of a core, the test lane was held, or a run
failed is moved to `<work>/discarded` and run again later (`--attempts`, default 12 per
pair). Clean pairs are kept, so the command can simply be run again after an interruption.
`--tag` names the series; `--cooldown` shortens the cool-downs. The full-length forms measure
memory; `idle-cpu` (3 minutes idle) and `read-300` are the shorter locked forms.

### 6. `bench.py analyze` (`analyze.py`)

Per run: start-up (spawn to the first frame with the list), memory after start, peak, steady
(the last 20 % of the activity), fall-back (the last 30 s of the cool-down), trend (MB per
minute, activities of a minute or more), steady memory by process kind, CPU, GPU, energy, disk
and data-directory growth, idle CPU, every latency event, scrolling frame times, the memory
categories `footprint` reported, and the malloc zone use `vmmap` reported. Per series and
scenario: the median and range over repetitions. Charts: memory over time per scenario (every
repetition), memory against mails read, steady memory by process, the open-latency
distribution and start-up times.

### 7. `nobrowser.py`

- `static`: `cargo tree` of `waftmail-native` and `waftmail-core` (no tauri, wry, tao, webkit,
  webview, webview2, cef or chromium crates), `otool -L`, `nm -u` and `strings` of the binary;
- `processes`: every process each client was responsible for in every benchmark run;
- `runtime`: each client through `stability:3` and `background` while `vmmap` lists the
  libraries loaded into each of its processes every 20 s; the desktop app is the positive
  control (it must show WebKit's processes and libraries).

## Rules the scripts keep

- Synthetic data only, loopback servers only; nothing reads an installed WaftMail's data
  (`~/Library/Application Support/app.waftmail*`), keychain entries or preferences.
- The repository's own `src/` and `src-tauri/` are never edited; the desktop copy lives in the
  work directory and is never bundled, signed or installed.
- Native builds go through `scripts/locked.sh`.
