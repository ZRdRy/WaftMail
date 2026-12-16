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
python3 scripts/bench/bench.py run            # the scenario matrix, 3 repetitions (about 2.5 h of runs)
python3 scripts/bench/bench.py run --locked --cooldown 30 \
    --scenarios idle-cpu,read-300,complex,images,accounts,compose,settings,translate,scroll
# only on a quiet machine (an empty queue, no feature work): runs longer than a lane job
python3 scripts/bench/bench.py run --quiet --scenarios stability --reps 1     # 30 minutes each
python3 scripts/bench/bench.py run --quiet --scenarios stability-60 --apps native --reps 1
python3 scripts/bench/bench.py analyze        # tables and charts
python3 scripts/bench/nobrowser.py all        # the no-browser check
python3 scripts/bench/stallwatch.py OUT --cover 6,12,6p   # slow compose openings: stacks, cover test
```

Both clients open windows, so every run is a job in the **build lane** of `scripts/locked.sh`,
the lane for anything with a window (another agent's window test takes the front from a client
as much as the client takes it from the test). The scripts put themselves there: `bench.py` runs
each batch of runs as one job of at most `--stretch` seconds of expected runs (default 540, so a
job stays under about 10 minutes), `stallwatch.py` and each `nobrowser.py` run queue the same
way, and `run.py` refuses to start outside the lane. Runs longer than a job (`stability`,
`stability-60`) need `--quiet`.

Everything the runs write stays under the work directory; `analyze` writes the charts to
`docs/native-rewrite/perf/<series>/` and the tables to `<work>/results/tables.md` and
`docs/native-rewrite/perf/tables.md`. `--apps native` or `--apps desktop` runs one client only;
`--first-rep N` adds repetitions to a series later; `--native-bin PATH --tag NAME` measures
another native build (a frozen build of a later tree) as a series of its own.

To measure both clients as they are in the working tree now, give the series a work directory
of its own (`WAFT_BENCH_WORK`) with the native client built outside the lanes the way
`scripts/prebuilt.sh` builds it, copied to `<work>/bin/waftmail-native`, and the desktop copy
built by `desktop/prepare.sh <work>/desktop` (the sample mailbox and tools can be linked from an
earlier work directory). Then, for example, the memory scenarios with one scenario per job and
each job queued 20 places ahead (the runs only start binaries built beforehand):

```sh
python3 scripts/bench/bench.py run --scenarios idle,read,complex,compose,settings,background \
    --per-scenario --ahead 20 --tag current
```

## Steps

### 1. `bench.py setup`

- Compiles `sampler.c` and `disclaim.c` into `<work>/tools`.
- Builds the native client (`cargo build --release -p waftmail-native`, under
  `scripts/locked.sh`) and copies the binary to `<work>/bin`, so other builds in the shared
  `target` can't swap it during a run. The first launch of a freshly copied unsigned binary
  waits a minute for the system's assessment; launch each binary once before measuring. The
  commit and a hash of the uncommitted changes under `native/` at build time go to
  `<work>/bin/native-commit.txt` (the desktop copy's to `<work>/desktop/desktop-commit.txt`).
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
   timestamps, data-directory sizes and the run's status;
7. writes `frontmost.json` (`frontmost.py`): every change of the frontmost app during the run,
   from WindowServer's log (`log show`, no root needed). The drivers send their keys inside the
   app, so they keep going while another app is in front; then the native client draws its
   (inactive) window at most every 33 ms, and a covered window not at all. `analyze` counts a
   latency only if the client was in front from its input to its frame, for both clients.

### 4. The drivers (`PROTOCOL.md`)

Both clients carry a driver for the same scenarios that acts through the same paths a user's
input takes (keyboard shortcuts for the next mail, compose and settings; the account switcher;
the reader's translate shortcut) and prints one `[bench] <epoch ms> <event> …` line per event
with its latency. The native one is `apps/waftmail/src/app/bench.rs` (`--demo bench:<scenario>`);
the desktop one is in `desktop/bench.patch` (`src/bench/`, `WAFT_BENCH=<scenario>`).

### 5. `bench.py run`

Runs the scenarios old and new back to back, alternating which client goes first in each
repetition (A B, B A, A B), as build-lane jobs of at most `--stretch` seconds of expected runs.
A run that failed is moved to `<work>/discarded` and run again in a later job (`--attempts`,
default 12 per run). Clean runs are kept, so the command can simply be run again after an
interruption.

`--locked` is for CPU and latency figures. Holding the build lane keeps builds from running,
but it doesn't make the machine quiet: type checks take no lock, and `cargo test` has a lane of
its own (for tests without windows). So every run also samples, every 2 s, the load average, the
CPU the compilers and linkers on the machine use, and the test lane's holder
(`target/.test.lock.holder`). With `--locked`, a job starts only while the test lane is free,
and a run during which compilers reached 20 % of a core or the test lane was held is set aside
too and run again. `--tag` names the series (default `lane`, or `locked`); `--cooldown`
shortens the cool-downs. The full-length forms measure memory; `idle-cpu` (3 minutes idle) and
`read-300` are the shorter locked forms. `--per-scenario` keeps each job to one scenario (both
clients' runs of it when they fit in `--stretch`), and `--ahead N` queues each job N places
earlier (`WAFT_QUEUE_AHEAD`, at most 20), for series that only run binaries built beforehand.

### 6. `bench.py analyze` (`analyze.py`)

Per run: start-up (spawn to the first frame with the list), memory after start, peak, steady
(the last 20 % of the activity), fall-back (the last 30 s of the cool-down), trend (MB per
minute, activities of a minute or more), steady memory by process kind, CPU, GPU, energy, disk
and data-directory growth, idle CPU, every latency event, scrolling frame times, the memory
categories `footprint` reported, and the malloc zone use `vmmap` reported. Per series and
scenario: the median and range over repetitions. Charts: memory over time per scenario (every
repetition), memory against mails read, steady memory by process, the open-latency
distribution and start-up times. Latencies count only while the client was the frontmost app
(`frontmost.json`; for runs without one, `analyze` reads it from WindowServer's log, which keeps
a few days); the tables give how many were dropped.

### Auditing a stability run

From `native/`, after the 30-minute or 60-minute run, pass the repetition directory to
`python3 scripts/bench/check_stability.py "$WAFT_BENCH_WORK/results/quiet/native/stability-30/rep1"`
(use the actual tag from `--tag`). The command writes aggregate JSON. It requires a complete
run, a sampled cool-down, the expected operations per round and eight decoded photos in each
picture message. It rejects missing samples, errors reported by the mock translation exercise
and incomplete rounds even if the process stayed up.

The default regression limit is 1 MiB/min over the second half, for both the main process
and the total. Set `--max-growth` to use a different slope limit. This is a screening threshold.
The audit also requires a readable `leaks-main.txt` from the standard stability run and
reports its block and byte counts separately. Inspect allocation stacks, peak, five-minute
medians and the tail after activity before drawing conclusions about retained memory.
Run `python3 -m unittest discover -s scripts/bench -p test_check_stability.py` for synthetic tests.

### 7. `nobrowser.py`

- `static`: `cargo tree` of `waftmail-native` and `waftmail-core` (no tauri, wry, tao, webkit,
  webview, webview2, cef or chromium crates), `otool -L`, `nm -u` and `strings` of the binary;
- `processes`: every process each client was responsible for in every benchmark run;
- `runtime`: each client through `stability:3` and `background`, and the smallest AppKit app
  (`appkit-control.m`: one window, with and without a focused text field) as a control. For
  each:
  - every 20 s (control: 5 s), the processes it is responsible for, and `vmmap -w` of each:
    the web-engine heaps it holds (`WebKit Malloc`, `JS VM` …, which a WebKit view or a
    JavaScript context creates) and the web-engine libraries it has loaded (vmmap's "unused"
    shared-cache entries left out);
  - the XPC services its main process connected to (unified log, no root needed);
  - `DYLD_PRINT_LIBRARIES` (`run.py --print-libraries`): when each web-engine library was
    loaded, and through which links (`dyld_info -dependents`).

  The desktop app is the positive control: it must show WebKit's processes, heaps and services.
  The AppKit control shows what macOS loads into, and starts for, any app. Each run is a
  build-lane job of its own.

### 8. `stallwatch.py`

Catches slow compose openings: runs the native client's compose loop (`compose:300` by
default) as one build-lane job and, when no first frame has come 500 ms after ⌘N, records every
thread's stack with `sample` and the windows on screen front to back (`windows.swift`), into
`stalls.json` and `stall-NN.txt`. `--cover 6,12,6p` reproduces the cause found
(perf-report.md, "Compose windows that took seconds to appear"): after the first opening it
lays a plain window of another, frontmost app (`appkit-control.m --frame`) over the client's
windows for each listed number of seconds (`p`: only their left half) and lists, per cover,
the openings that waited for it and how long after the cover went their frame came.

## Rules the scripts keep

- Synthetic data only, loopback servers only; nothing reads an installed WaftMail's data
  (`~/Library/Application Support/app.waftmail*`), keychain entries or preferences.
- The repository's own `src/` and `src-tauri/` are never edited; the desktop copy lives in the
  work directory and is never bundled, signed or installed.
- Native builds go through `scripts/locked.sh`, and so does every run that opens a window (its
  build lane).
