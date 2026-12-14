# Native client vs desktop app: performance and memory on macOS

The desktop app (Tauri + React in WebKit) and the native client (Rust + GPUI) were run on the
same Mac with the same synthetic mailbox through the same eleven scenarios. The short scenarios
ran three times each; the 30-minute stability run is noted where it appears. Memory counts
every process each client is responsible for: for the desktop, its main process plus WebKit's
WebContent, Networking and GPU processes. Every figure below was measured; the method and its
limits are further down. The generated tables, with every scenario, repetition and
machine-state record, are in [`perf/tables.md`](perf/tables.md).

> **Interim results, measured on a shared machine.** About 15 other agents were building and
> testing on the same Mac throughout (load average 2–40, compilers using up to 15 cores during
> some runs; see "Machine state").
>
> - **Memory** comes from the *unlocked* series. Memory depends little on other load, but
>   these are not quiet-machine figures.
> - **CPU, start-up and latency** are also from the unlocked series here. They are
>   **indicative only** and will be replaced:
>   - by the *locked* series, which runs inside the build lane and discards and reruns any run
>     during which a compiler ran or the test lane was held (no clean run yet; none is
>     reported);
>   - by a final run with every other helper paused, planned for when the native feature work
>     is done.
> - **Latencies count only while the client was the frontmost app**, from its input to its
>   frame, by WindowServer's log; this applies to both clients, and the tables say how many
>   were dropped. In these series other agents' test windows often took the front: 39–45 % of
>   the reading presses came while another app was in front. Then the native client draws an
>   inactive window at 30 frames a second and a covered window not at all (see "Compose
>   windows that took seconds to appear").
> - **The unlocked series ran outside the build lane.** Its windows and other agents' window
>   tests took the front from each other. From this version of the scripts, every run that
>   opens a window is a job of under 10 minutes in the build lane (`native/scripts/locked.sh`),
>   the lane for anything with a window. Runs longer than that (stability) wait for the quiet
>   machine.
>
> **What was measured.** Both clients were built from commit `b59361f` plus the working
> tree's uncommitted changes at build time: desktop sources copied at 06:50, native client
> built at 08:47 on 14 December 2026. The branch has moved on since (the 0.4.8 merge `c166337`
> and later native work); these figures describe that earlier build. The compose-stall
> reproduction and the section "Current tree" used a frozen build of a later tree, named
> where it appears. "Memory on the current tree" is a one-run check of both clients built
> from commit `8b7ba00` and the working tree at 17:12 the same day.

## Summary (interim)

| | Desktop app (old) | Native client (new) | Native vs desktop |
|---|---|---|---|
| Memory, idle (10–60 s after start) | 159 MB (159–166) | 80 MB (79–83) | 50 % lower |
| Memory, reading 1,000 mails (steady / peak) | 622 / 685 MB | 231 / 244 MB | 63 % / 64 % lower |
| Memory, 2 min after reading stops | 382 MB (378–384) | 138 MB (137–141) | 64 % lower |
| Memory, complex HTML mail ×20 (steady / after) | 336 / 220 MB | 194 / 95 MB | 42 % / 57 % lower |
| Memory, 30-minute mixed run (last 5 min / peak) | 1,089 / 1,203 MB, growing 20.4 MB/min | 238 / 336 MB, flat (+0.1 MB/min) | 78 % / 72 % lower |
| Idle CPU (minutes 1–5, % of one core)¹ | 0.16 % (0.15–0.25) | 0.08 % (0.02–0.14) | – |
| CPU while reading 1,000 mails¹³ | 81 % (77–82) | 19 % (19–20) | – |
| Start-up, spawn → first frame with the list¹ (n = 32 / 31) | 826 ms (667–1,104) | 459 ms (331–832) | – |
| Open the next mail (J), median / p95¹² (n = 1,651 / 1,840) | 30 / 47 ms | 29 / 39 ms | – |
| Open the complex HTML mail, median / p95¹² (n = 26 / 45) | 28 / 91 ms | 46 / 75 ms | native slower |
| Picture mail, all 8 pictures shown, median / p95¹² (n = 78 / 73) | 49 / 58 ms | 40 / 48 ms | – |
| Open compose, ⌘N → first frame, median / max¹² (n = 44 / 38) | 479 / 579 ms | 34 / 65 ms | – |
| Show the window from the background¹ (n = 3 each) | 608 ms (453–628) | 11 ms (10–15) | – |

Memory: all processes, median and range over three runs, except the 30-minute run (desktop two
runs, native one so far). ¹ Unlocked series on the busy machine: indicative, to be replaced by
the locked and quiet runs. ² Only events during which the client was the frontmost app; *n* is
desktop / native after dropping the others (see "Start-up and latency"). ³ The client was in
front for 42–71 % of these runs (desktop 34–87 %). Behind another app, the native client draws
at most every 33 ms, so its CPU here may be low (see "CPU, GPU and disk").

## Memory on the current tree (one run each, a trimmed check)

How much memory the native client saves, measured again on the current tree.

**Builds.** Both clients come from the same tree state, built outside the lanes on 14 December
2026:

- **Native client:** commit `8b7ba00` plus the working tree's uncommitted changes. That is 86
  files, diff hash `6b5a12fc684b2490` (the tracked diff plus untracked files under `native/`,
  `src/`, `src-tauri/` and `tests/`), recorded at 17:12. It was built at 17:13–17:15 by
  `scripts/prebuilt.sh`'s compile step: the release profile and its own target directory.
- **Desktop app:** the same commit `8b7ba00`, the 0.4.8 sources, with no uncommitted changes
  under `src/` or `src-tauri/`. It is copied and built as before (`desktop/prepare.sh`: the
  WaftBench copy with its own identifier, keychain service and data directory, and no updater).

**How it was run.**
- One run per scenario and client. Each run was a job in the build lane, two scenarios to a
  job at most, at 17:47–19:07.
- The client was the frontmost app for 100 % of every run's activity.
- The machine was **not** quiet: see the load table below.
- The full three-run set, with compose and settings, is left for the final pass on a quiet
  machine.

The 08:47 column is the median (range) of the three unlocked runs earlier in this report.

| Memory, all processes (MB) | Native, 08:47 build | Native, current | Desktop, current | Native vs desktop, current |
|---|---|---|---|---|
| Idle, 10–60 s after the first list frame | 80 (79–83) | 78 | 198 (162 without the shader compiler¹) | 61 % lower (52 %¹) |
| Idle, the last minute of 5 | 80 (79–81) | 75 | 189 (155¹) | 60 % lower (52 %¹) |
| Reading 1,000 mails, steady (last 20 %) | 231 (230–231) | 226 | 847 (830¹) | 73 % lower |
| Reading 1,000 mails, peak | 244 (238–245) | 237 | 933 (916¹) | 75 % lower |
| 2 min after the last mail | 138 (137–141) | 134 | 654 (636¹) | 79 % lower |
| Complex HTML ×20, steady (last 20 %) | 194 (194–194) | 201 | 367 | 45 % lower |
| 90 s after the last complex mail | 95 (95–105) | 102 | 258 | 60 % lower |
| Minimised (60 s) | 80 (80–93) | 78 | 160 | 51 % lower |
| Closed to the background, first 2 min | 81 (78–91) | 76 | 157 | 52 % lower |
| **Closed to the background, after 2 min** | 74 (73–86) | **65** | **62** | **5 % higher** |
| Shown again | 80 (77–87) | 83 | 151 | 45 % lower |
| Compose ×20, settings ×30 | see "Memory" below | not rerun | not rerun | moved to the final pass |

¹ **The shader compiler.** Apple's Metal shader compiler service (`MTLCompilerService`) was
attributed to the desktop app by its responsible pid in the first two desktop runs after the
build: idle, where it held 33 MB to the end, and reading, up to 24 MB. It did not appear in the
later two runs. It is counted in the main figures, as every process of the client is. The
figure in brackets is the same run without it.

| Run (start time) | Load average, mean / max during the run | Compilers' CPU, max (% of one core) | Test lane |
|---|---|---|---|
| Native idle (17:47) | 33.1 / 46.4 | 1,304 | held throughout |
| Desktop idle (18:12) | 33.2 / 39.0 | 1,283 | held throughout |
| Native complex (18:17) | 27.9 / 32.7 | 1,261 | held throughout |
| Desktop complex (18:34) | 24.6 / 32.5 | 1,181 | held throughout |
| Native reading (18:36) | 28.1 / 35.1 | 1,301 | held throughout |
| Desktop reading (18:51) | 32.6 / 39.7 | 1,330 | held in 150 of 152 samples |
| Native background (19:00) | 30.1 / 66.9 | 1,486 | held in 164 of 165 samples |
| Desktop background (19:07) | 8.8 / 11.7 | 1,441 | held throughout |

The morning's unlocked runs had a load average of 2–15. A first native idle attempt was set
aside: on the new binary's first launch, at a load of 40, the process used 21 ms of CPU in
120 s and drew no frame. The retry started normally.

**What changed, and what didn't.**

- **The native client is where it was.**
  - Idle 75–78 MB against 80.
  - Reading 226 MB against 231, and 134 MB against 138 after it.
  - Complex HTML 201 MB against 194 while reading, 102 against 95 after: slightly higher, from
    one run.
- **The desktop app measured higher than in the morning, mostly while reading.** Its
  WebContent process held 639 MB at the steady state of the reading run against 431 MB this
  morning. After the 200th mail it grew 30.7 MB per 100 mails, against 9.6. The steady state
  was 847 MB against 622 (613–650).
  - That is one run, at a load average around 30. Whether the 0.4.8 sources or the load caused
    it was not established; the three-run pass will show.
  - So the larger saving while reading (73 % against 63 %) comes from the desktop figure, not
    from the native one.
- **Idle on the desktop** is 155 MB without the shader compiler, against 159 this morning.

**Where the native client is not lower.**

- **Closed to the background for more than two minutes: 65 MB against the desktop's 62 MB.**
  - The current tree now gives up its main window after 120 s hidden. The client logged
    `main window released in the background`, and showing it again rebuilt the window
    (`rebuilt=1`) in 62.6 ms, against 11 ms when the window was kept. That brought this phase
    from 74 MB to 65 MB.
  - The desktop app ends its web page at the same point. Its WebContent process exits and
    leaves the main process (36 MB), WebKit's GPU (16 MB) and Networking (5 MB) processes and
    the audio helper (5.5 MB). Showing it again costs it 587 ms.
  - What remains on the native side is its main process, 53 MB (the heap it keeps, see "The
    heap at start and after reading"), and `com.apple.SafariPlatformSupport.Helper`, 12 MB.
    That is the Apple text-input service named in the no-browser section.
- **Settings** was not rerun. On the 08:47 build the native client was lower there, but only
  32 % at the steady state (253 MB against 372). The cause: about 76 MB more GPU memory, which
  is likely the pooled textures of the settings sheet's full-window backdrop blur (see "About
  90 MB of GPU memory while it draws").
- **Complex HTML** stays under 50 % while the mails are being read: 45 % lower here, 42 % on the
  08:47 build. That is the roughly 90 MB of GPU memory the native client holds while it draws.

**Latency in this set is not comparable with the morning.** The load average averaged 9–33
during these runs (up to 67), against 2–15 in the morning. Both clients opened mail more slowly than in the morning:

| Median latency | Native, current | Native, 08:47 | Desktop, current | Desktop, morning |
|---|---|---|---|---|
| Next mail (J) | 47.8 ms | 28.7 ms | 42 ms | 30 ms |
| Complex HTML mail | 102.8 ms | 46.3 ms | 36 ms | 28 ms |

The native client slowed more than the desktop. So these runs can't tell whether the current
tree's off-thread layout (the reader's `BodyJob` / `ReadyBody`, new since the 08:47 build)
shortens the opening of the complex mail. That waits for the locked and quiet runs.

Tables and charts for this set: [`perf/current-tree/tables.md`](perf/current-tree/tables.md)
and `perf/current-tree/current/`.

![Memory against mails read, current tree](perf/current-tree/current/read-memory-vs-mails.png)

![Background, current tree](perf/current-tree/current/memory-background.png)

## Memory (unlocked series, three repetitions, median and range)

All the client's processes together, MB. *Steady* is the last 20 % of the activity, *fall-back*
the last 30 s of the cool-down after it (90 s; 120 s after reading 1,000 mails).

| Scenario | Desktop peak | Native peak | Desktop steady | Native steady | Desktop fall-back | Native fall-back |
|---|---|---|---|---|---|---|
| Idle, 10–60 s after start | – | – | 159 (159–166) | 80 (79–83) | – | – |
| Idle, last minute of 5 | 322 (318–336) | 173 (173–174) | 159 (157–164) | 80 (79–81) | – | – |
| Read 1,000 mails | 685 (682–767) | 244 (238–245) | 622 (613–650) | 231 (230–231) | 382 (378–384) | 138 (137–141) |
| Complex HTML ×20 | 356 (350–368) | 197 (194–198) | 336 (333–349) | 194 (194–194) | 220 (210–234) | 95 (95–105) |
| 30 picture mails | 525 (503–546) | 227 (219–228) | 447 (439–448) | 225 (219–226) | 289 (286–293) | 117 (113–132) |
| Accounts ×10 rounds | 528 (519–533) | 196 (194–196) | 500 (495–502) | 196 (194–196) | 271 (262–282) | 100 (99–103) |
| Compose ×20 | 393 (392–411) | 186 (184–186) | 362 (357–372) | 179 (178–180) | 170 (170–184) | 85 (82–86) |
| Settings ×30 | 386 (385–403) | 256 (253–258) | 372 (364–389) | 253 (252–254) | 217 (200–224) | 96 (94–99) |
| Translate ×20 | 479 (449–499) | 189 (186–190) | 447 (423–463) | 187 (185–188) | 230 (214–239) | 93 (90–94) |
| Scroll the list 10 s | 340 (331–343) | 179 (178–193) | 319 (303–326) | 179 (178–193) | 208 (202–215) | 88 (86–102) |

The peak of the idle run is the start-up. Per process, at the steady state of each scenario
(median of the repetitions):

| Scenario | Desktop main | WebContent | WebKit GPU | WebKit Networking | Other¹ | Native main | Other¹ |
|---|---|---|---|---|---|---|---|
| Idle | 45 | 87 | 18 | 5 | 6 | 68 | 13 |
| Read 1,000 | 48 | 431 | 132 | 5 | 3 | 219 | 12 |
| Complex HTML | 46 | 167 | 119 | 5 | 6 | 184 | 12 |
| Picture mails | 47 | 257 | 145 | 5 | 6 | 213 | 12 |
| Compose | 50 | 147 | 142 | 5 | 18 | 167 | 12 |
| Settings | 45 | 172 | 150 | 5 | 6 | 240 | 13 |

¹ Desktop: `com.apple.audio.SandboxHelper` (6 MB) in every run, and
`com.apple.SafariPlatformSupport.Helper` (12 MB) in the compose runs. Native:
`com.apple.SafariPlatformSupport.Helper` (12–13 MB) in every run (see the no-browser section).

![Steady memory by process](perf/unlocked/steady-by-process.png)

![Memory by kind](perf/unlocked/memory-by-kind.png)

### Reading 100, 500 and 1,000 mails in a row

| | After start | At 100 | At 500 | At 1,000 | 2 min after | MB per 100 mails from the 200th (all / main process) |
|---|---|---|---|---|---|---|
| Desktop | 244 (221–263) | 599 (561–653) | 588 (584–712) | 615 (583–640) | 382 (378–384) | 9.6 (−2.1–9.7) / 0.0 (−0.6–0.3) |
| Native | 84 (83–122) | 234 (232–236) | 227 (227–239) | 231 (230–231) | 138 (137–141) | −1.0 (−1.2–0.3) / −1.0 (−1.3–0.3) |

![Memory against mails read](perf/unlocked/read-memory-vs-mails.png)

The native client rises over the first 75 or so mails and is then flat to the 1,000th. The
desktop's WebContent process climbs for longer and swings by about 100 MB; in two of the three
runs it was still growing by about 10 MB per 100 mails after the 200th.

### Minimised and in the background

Memory (MB) and CPU (% of one core) per phase of the `background` scenario (minimised 60 s,
restored 30 s, closed to the background 180 s, shown 30 s):

| | Minimised | Restored | Background, first 2 min | Background, after 2 min | Shown again |
|---|---|---|---|---|---|
| Desktop | 165 (159–169) MB, 0.15 % | 158 (156–159) MB, 0.01 % | 158 (152–159) MB, 0.09 % | **65 (63–67) MB**, 0.67 % | 156 (153–160) MB, 0.26 % |
| Native | 80 (80–93) MB, 0.06 % | 87 (83–93) MB, 0.41 % | 81 (78–91) MB, 0.02 % | 74 (73–86) MB, 0.01 % | 80 (77–87) MB, 0.00 % |

After two minutes in the background the desktop app ends its web page: its WebContent process
(87 MB) exits, leaving the main process (36–42 MB), WebKit's GPU (16 MB) and Networking (5 MB)
processes. It is then **below** the native client, which keeps its whole view and lets only its
drawing surfaces go. Bringing the window back costs the desktop a
rebuilt page (608 ms to the first frame with the list, against 11 ms).

![Background](perf/unlocked/memory-background.png)

## CPU, GPU and disk (unlocked series: indicative)

CPU time of all the client's processes over the activity ÷ its wall time (100 % = one core),
GPU time likewise, bytes written to disk by all its processes over the whole run, and how much
its data directory grew; median (range) of three runs. Other builds were running on the
machine (see "Machine state"), so these are indicative until the locked and quiet runs replace
them.

**The native CPU and GPU figures here are too low where another app was in front.** Behind
another app, the native client's window is inactive, and GPUI draws inactive windows at most
every 33 ms. The desktop draws at its usual 60 Hz there. In this series the client was in front
for only part of most runs (`perf/tables.md` gives the share per scenario). Where both kinds of
run exist, the native client used more, up to 2.5 times as much, when it was in front the whole
time:

| Native, % of one core | In front the whole activity | In front 9–39 % of it |
|---|---|---|
| Scroll 10 s | 35.0 (1 run) | 13.6–14.3 (2 runs) |
| Translate ×20 | 31.2 (1 run) | 12.4–13.7 (2 runs) |
| Accounts ×10 | 21.2 (1 run) | 13.9–18.7 (2 runs) |

The desktop's CPU depended on it much less: scrolling used 45.2 % in the run where it was in
front 30 % of the time, and 49.9–52.1 % in the runs where it was in front throughout. So for
anything that draws continuously, the gap between the two clients is narrower than the medians
below show. The locked series counts only runs during which the client was in front for at
least 95 % of the activity.

| Scenario | CPU % desktop | CPU % native | GPU % desktop | GPU % native | Energy J desktop / native | Written MB desktop / native | Data dir growth MB desktop / native |
|---|---|---|---|---|---|---|---|
| Idle 5 min | 0.2 (0.2–0.2) | 0.1 (0.0–0.2) | 0.00 | 0.00 | 1 / 1 | 0.3 / 0.0 | 0.60 / 0.04 |
| Read 1,000 | 80.7 (76.9–81.7) | 19.2 (18.6–19.7) | 2.23 | 1.08 | 472 / 156 | 5.1 / 3.0 | 4.19 / 4.12 |
| Complex HTML ×20 | 16.6 (16.5–17.8) | 9.3 (9.3–9.8) | 0.31 | 0.16 | 9 / 6 | 0.3 / 0.0 | 0.60 / 0.04 |
| 30 picture mails | 26.6 (25.8–27.2) | 12.4 (10.7–13.2) | 0.68 | 0.53 | 7 / 5 | 0.3 / 0.0 | 0.92 / 0.36 |
| Accounts ×10 | 63.2 (62.5–63.8) | 18.7 (13.9–21.2) | 1.84 | 1.30 | 27 / 7 | 0.3 / 0.0 | 0.60 / 0.04 |
| Compose ×20 | 16.8 (15.7–22.8) | 5.4 (4.3–6.0) | 0.12 | 0.03 | 18 / 2 | 0.4 / 0.0 | 0.60 / 0.04 |
| Settings ×30 | 23.8 (21.3–24.5) | 2.2 (1.6–2.4) | 0.69 | 0.16 | 15 / 1 | 0.3 / 0.0 | 0.60 / 0.04 |
| Translate ×20 | 30.2 (30.0–43.7) | 13.7 (12.4–31.2) | 1.42 | 1.65 | 16 / 11 | 7.8 / 0.0 | 1.65 / 1.98 |
| Scroll 10 s | 49.9 (45.2–52.1) | 14.3 (13.6–35.0) | 1.40 | 1.54 | 13 / 5 | 0.3 / 0.0 | 0.60 / 0.04 |
| Background (5 min) | 0.4 (0.4–0.4) | 0.1 (0.0–0.1) | 0.00 | 0.00 | 4 / 1 | 0.5 / 0.0 | 0.60 / 0.04 |
| 30-minute mixed run (1 run) | 54.8 | 14.3 | 1.24 | 1.83 | 3,009 / 964 | 5.3 / 1.2 | 4.41 / 4.37 |

- **Disk.** The desktop's data directory grows by 0.60 MB in every run (its first-start
  writes), the native one by 0.04 MB. Reading writes the read flags to the database in both
  (4.1–4.2 MB), and translating stores the translations (1.7–2.0 MB). The desktop also writes
  0.6 MB into WebKit's own directories each run. The bytes *read* from disk depend on what the
  file cache held at the time (emptying it needs root), so they are not compared.
- **GPU.** GPU time is the IORegistry's per-process accumulated GPU time (`AppUsage`). The
  native client draws at the display's 240 Hz while WebKit draws at 60 Hz, which is why its
  GPU share is close to the desktop's during scrolling and translation despite drawing less per
  frame.
- **Energy** is the kernel's billed-energy estimate (`ri_energy_nj`), not a power measurement.

## Start-up and latency (unlocked series: indicative)

Start-up, spawn → the first frame that shows the message list, every run of the series:
desktop **826 ms** median (p90 994, 667–1,104; 32 runs), native **459 ms** (p90 628, 331–832;
31 runs). The client was the frontmost app at its first frame in all 32 desktop runs and in 30
of the 31 native runs. The OS file cache was warm in both (see "What could not be measured").

**Only latencies during which the client was in front.** Every run's frontmost app comes from
WindowServer's log (`native/scripts/bench/frontmost.py`). A latency counts only if the client
was the frontmost app from its input to its frame. The same rule applies to both clients;
*dropped* counts the others.

The drivers send their keys inside the app, so they kept going while other agents' test windows
were in front, and this happened often in the unlocked series. With another app in front, the
native client's window is inactive, and GPUI draws inactive windows at most every 33 ms
(`inactive_frame_interval`, `native/vendor/gpui/src/platform.rs`). A window that is fully
covered isn't drawn at all (see "Compose windows that took seconds to appear"). Restore and show
bring the client to the front themselves, so all of those are kept. The rule was applied to the
unlocked series afterwards; WindowServer's log still held those hours.

Latencies, pooled over the three runs (median / p95 / max, ms), with the range of the per-run
medians:

| Event | Desktop | Native | n desktop / native (dropped) | Per-run medians desktop / native |
|---|---|---|---|---|
| Open the next mail (J), reading 1,000 | 30.0 / 47.0 / 64 | 28.7 / 38.5 / 56.6 | 1,651 / 1,840 (1,349 / 1,160) | 25.0–32.0 / 27.4–30.6 |
| Open the complex HTML mail | 28.0 / 91.0 / 94 | **46.3 / 74.5 / 88.6** | 26 / 45 (34 / 15) | 27.0–57.0 / 44.3–52.4 |
| Open a simple mail (after the complex one) | 18.0 / 25.0 / 27 | **26.8 / 33.8 / 34.5** | 24 / 45 (36 / 15) | 17.5–24.0 / 25.3–29.7 |
| Open a picture mail (body shown) | 32.0 / 42.0 / 49 | **40.3 / 48.1 / 54.2** | 78 / 73 (12 / 17) | 32.0–33.5 / 37.1–44.4 |
| … all its pictures shown | 49.0 / 58.0 / 64 | 40.3 / 48.1 / 54.2 | 78 / 73 (12 / 17) | 48.5–49.5 / 37.1–44.4 |
| Switch account | 53.0 / 65.0 / 66 | 29.9 / 38.3 / 45.1 | 67 / 68 (53 / 52) | 50.0–55.0 / 24.0–31.3 |
| Open compose (⌘N → first frame) | 479 / 573 / 579 | 33.6 / 60.5 / 65.2 | 44 / 38 (16 / 22) | 469–488 / 25.3–49.0 |
| Close compose | 12.0 / 83.0 / 112 | 0.1 / 0.2 / 0.4 | 57 / 36 (3 / 24) | 9.0–15.5 / 0.1–0.1 |
| Open settings | 27.0 / 38.0 / 344 | 4.5 / 8.3 / 9.8 | 69 / 47 (21 / 43) | 25.0–31.0 / 3.8–5.0 |
| Close settings | 18.0 / 25.0 / 26 | 2.9 / 4.5 / 6.1 | 66 / 45 (24 / 45) | 16.0–21.0 / 2.6–4.3 |
| Translation on (T → translation shown) | 23.5 / 48.0 / 61 | 8.8 / 30.9 / 37.9 | 46 / 28 (14 / 32) | 22.5–24.0 / 8.4–15.0 |
| Translation off | 16.0 / 18.0 / 18 | 1.1 / 3.2 / 3.2 | 44 / 28 (16 / 32) | 16.0–16.0 / 0.1–3.0 |
| Restore from minimised | 548 / 556 / 556 | 545 / 558 / 558 | 3 / 3 (kept) | 520–556 / 528–558 |
| Show from the background | 608 / 628 / 628 | 10.7 / 14.7 / 14.7 | 3 / 3 (kept) | 453–628 / 10.5–14.7 |

- The native client decodes a mail's pictures with its document, before the first paint, so
  its two picture figures are the same event. The desktop shows the body first and the pictures
  about 17 ms later.
- Restoring from the Dock takes 545–548 ms in both, with the same spread, so the time is
  what the system takes to restore a window, not either client's work.
- Showing from the background costs the desktop a rebuilt page, because it ended its web page
  after two minutes hidden. The native client keeps its view.
- Dropping the events with another app in front changed the native figures most where the
  frame is cheap. The translation-off median was 11.4 ms with them, near the inactive window's
  33 ms frame interval, and is 1.1 ms without; the per-run medians for translation on, 4–34 ms
  with them, are now 8.4–15.0 ms. The desktop's medians moved by at most 1 ms. These counts are
  small, and the locked and quiet series, run in the build lane, will have fewer of these events
  to drop.

### Scrolling (2,000 px/s for 10 s)

Interval between each client's own frame callbacks, over the runs during which the client was
the frontmost app the whole time (median (range) where there are several):

| | Runs (dropped) | Frames/s | p50 ms | p95 ms | p99 ms | max ms | > 2× median | > 50 ms |
|---|---|---|---|---|---|---|---|---|
| Desktop | 2 (1) | 60 (60–60) | 17.0 | 19.0 | 21.0 (20–22) | 27.0 (26–28) | 0 | 0 |
| Native | 1 (2) | 192 | 4.3 | 8.3 | 8.4 | 8.5 | 0 | 0 |

- **Desktop:** a steady 60 fps, in the dropped run too.
- **Native:** 192 fps with no frame over 8.5 ms in the run where it was in front. The two dropped
  runs fell to 49–70 fps, with frames 33 ms apart. Another app was in front for 72 % and 86 % of
  their activity, and 33 ms is GPUI's frame interval for an inactive window.
  - In the window-size test, scrolling at 640×410 and 1280×820 also ran with p50 4.2 ms, p95
    8.3 ms and max 8.5 ms.
- **Neither client** had a frame over 50 ms.
- One native run is thin evidence; the locked series repeats it in the build lane.


## What was compared

| | Desktop app (old) | Native client (new) |
|---|---|---|
| Stack | Tauri 2 + React in WebKit (`src/`, `src-tauri/`) | Rust + GPUI (`native/apps/waftmail`) |
| Source | `src/` and `src-tauri/` at commit `b59361f` (last desktop change: #89), plus the working tree's uncommitted database-layer changes at build time, copied out of the repository and patched for benchmarking (below) | the working tree at commit `b59361f` plus the uncommitted native work at 08:47 on the day of the runs |
| Build | `tauri build --no-bundle`: the shipped release profile (LTO, one codegen unit, `opt-level = 3`, stripped), frontend embedded | `cargo build --release`: the workspace's release profile (`opt-level = 3`, no LTO, line tables) |
| Binary | `WaftBench`, 25 MB | `waftmail-native`, 91 MB (line tables included) |
| Allocator | system malloc (plus WebKit's own in its processes) | system malloc |
| Window | 1280×820 (its default) | 1280×820 (`--size 1280x820`) |

Both clients opened copies of one SQLite file (the native seeder writes the desktop app's own
schema): three synthetic accounts on `.test`/`.example` domains, 3,000 generated conversations
(1,980 in the unified Inbox), each newest message one of the 24 synthetic HTML mails in
`native/fixtures/mail` in turn. The scenarios use a complex mail (six fixtures' bodies and
styles in one 77 KB document), 30 picture mails (eight JPEGs each, 1200×800 and 600×400, as
inline `data:` URIs, 290 KB of HTML each) and 30 different English mails to translate.

The same settings row in both: **remote pictures blocked**. The fixtures name made-up remote
hosts; with pictures allowed, each client would try to fetch them (the desktop through WebKit,
the native client through its own fetcher), the timing would depend on DNS failures, and the
runs would touch the network. The picture scenario uses inline pictures instead, which both
clients draw without fetching.

The benchmark copy of the desktop app differs from the shipped one only in what keeps it
apart from an installed WaftMail and offline: its own identifier, binary name, keychain
service and data directory (refused under `app.waftmail*`), no updater check, and no mail
sync, to-do scan, WebDAV sync or website icons; no launch intro or tour. The native client runs
no sync for the sample accounts either and kept account secrets in memory (no `--keychain`).
Translation went to a loopback stand-in model (`native/scripts/mock-llm-translate.py`) in both;
no real provider and no mail server was contacted.

## Method

**Machine.** Mac mini, Apple M5 Pro (18 CPU cores: 6 + 12; 20 GPU cores), 64 GB, macOS 27.0.1,
one 1920×1080 display at 1x and **240 Hz**. About 15 other agents were building and testing
on the same machine during the runs (see "Machine state" below).

**Series.**
- *Unlocked*: the full scenarios, three repetitions each, the two clients back to back with
  the order alternating (native first in repetitions 1 and 3, desktop first in 2), 09:53–13:49
  on 14 December 2026. Memory figures come from this series, and so, for now, do the CPU and
  latency figures, marked as indicative.
- *Locked* (in progress): shorter forms of the CPU- and latency-sensitive scenarios (3 minutes
  idle, reading 300 mails, and the complex, picture, account, compose, settings, translation
  and scrolling scenarios), three repetitions, the old and new runs interleaved, in the build
  lane of the repository's lock (`native/scripts/locked.sh`).
  - Holding the build lane doesn't make the machine quiet. Type checks take no lock, and
    `cargo test` has a lane of its own. So every run samples, every 2 s, the load average, the
    CPU used by compilers and linkers (`ps`) and the test lane's holder.
  - A job starts only while the test lane is free. A run during which compilers reached 20 % of
    one core, or the test lane was held, is set aside and run again later; set-aside runs are
    not reported.
- *Stability*: 30 minutes of mixed activity per client (the desktop twice). The 60-minute
  native run waits for the quiet machine (see "Sixty minutes").
- *Quiet* (planned): the locked scenarios and the long runs again with every other helper
  paused, once the native feature work is done.

**The build lane, and the frontmost app.** Both clients open windows, and every other agent's
window test runs in the build lane, so that no two windows take the front from each other.
- **Unlocked runs.** The unlocked series and the stability runs ran outside the build lane,
  beside those tests.
- **From now on.** `bench.py` runs every run as part of a build-lane job. A job takes on no more
  than 9 minutes of expected runs, so it stays under about 10 minutes. `run.py` refuses to start
  outside the build lane, and `stallwatch.py` and `nobrowser.py` put themselves there. Runs too
  long for one job (`stability`, `stability-60`) need `--quiet` and wait for the quiet machine.
- **Every run records the frontmost app.** It is taken from WindowServer's log over the run
  (`frontmost.json`). Latencies count only while the client was in front (see "Start-up and
  latency").

**Attribution: which processes count.** Each client is launched through a small wrapper
(`native/scripts/bench/disclaim.c`) that makes it its own *responsible process*; WebKit's
WebContent, Networking and GPU processes (and any other XPC service started for the client)
then report the client as responsible. The sampler (`sampler.c`) lists, every 0.5 s (1 s in the
stability run), every process whose responsible pid
(`responsibility_get_pid_responsible_for_pid`) is the client, plus the client's own children,
and reads each one's `phys_footprint`, lifetime peak, CPU time, disk bytes, energy
(`proc_pid_rusage`, `RUSAGE_INFO_V6`) and GPU time (IORegistry `AppUsage` of the
IOAccelerator user clients the process created). Memory is the **sum of `phys_footprint` over
all those processes** at each sample. At the end of the activity and of the cool-down,
`footprint -t` (which groups a process with those it is responsible for) gives the same
process set and the per-category breakdown; its totals agree with the sampler's (see the leak
analysis).

**Definitions** (identical for both clients; the drivers are in `native/scripts/bench/PROTOCOL.md`):
- *Start-up*: spawn of the process → the first frame that shows the message list with rows
  (WebKit `requestAnimationFrame` / GPUI `on_next_frame`). Process launch, database open, first
  query and first paint are all inside it. The OS file cache was warm (purging it needs root),
  and every binary had been launched once before measuring (the first launch of a newly copied
  unsigned binary waits about a minute for the system's assessment).
- *Open latency*: the input (J, or a click on a row) → the frame that shows the conversation
  with its body. Desktop: the `requestAnimationFrame` after the body's frame has loaded and has
  a height (the start of the frame that paints it). Native: the moment the body view is first
  painted, inside the frame that shows it, so the native figure also holds that frame's paint.
- *After start*: the median over the 3 s between the first list frame and the scenario start.
  *Peak*: the highest sample. *Steady*: the median over the last 20 % of the activity (at least
  10 s). *Fall-back*: the median over the last 30 s of the cool-down (90 s, or 120 s after
  reading). *Trend*: the least-squares slope over the activity, MB per minute.
- *CPU %*: CPU time of all the client's processes over the activity ÷ its wall time; 100 % is
  one core. *Idle CPU*: the same from 60 s after the first frame to the end of the idle run.
- Frame rates differ: GPUI draws at the display's 240 Hz (4.2 ms frames) while WebKit's
  `requestAnimationFrame` runs at 60 Hz (16.7 ms), so every latency includes its own frame
  quantisation.

## Machine state

Recorded with every run (`meta.json`; per run in [`perf/tables.md`](perf/tables.md)). The
unlocked series (62 runs, 09:53–13:49):

- **Load.** The 1-minute load average at the start and end of each run was 2.3–39.9 (median
  7.8; the machine has 18 cores).
- **CPU.** The CPU used by all processes on the machine (`ps`, at the same moments) was
  188–1,630 % (median 453 %; 100 % = one core).
- **Builds.** Up to 6 compiler or linker processes were running at the start of a run; none
  were running at the start of 29 of the 62 runs.
- **During the run.** The last 12 runs of the series, from 12:17 on, also sampled the load every
  2 s:
  - the highest load during a run was 10.4–29.4 (median 14.6);
  - compilers and linkers used 6.3–15.3 cores at their busiest in every one of them;
  - in the median run they were running in 90 % of the samples.

These are the conditions that make the series' CPU and latency figures indicative only.

## Scenarios covered

| # | Scenario | Driver | Both clients? |
|---|---|---|---|
| 1 | Cold start | every run | yes |
| 2 | Idle 5 minutes after start | `idle` | yes |
| 3 | Read 100, 500 and 1,000 mails in a row | `read:1000` (J, 150 ms apart; marks at 100/500/1,000) | yes |
| 4 | Repeatedly read a complex HTML mail | `complex:20` (complex, simple, complex …) | yes |
| 5 | Open many picture mails | `images` (30 mails, 8 pictures each) | yes |
| 6 | Switch accounts repeatedly | `accounts:10` (3 accounts + all, 10 rounds) | yes |
| 7 | Open and close the compose window | `compose:20` | yes |
| 8 | Translate repeatedly | `translate:20` (20 different mails, on and off) | yes |
| 9 | Open and close settings | `settings:30` | yes |
| 10 | Minimise, restore; close to the background, show | `background` | yes |
| 11 | Long-running stability | `stability:30` (desktop twice, native once); `stability:60` (native) | yes |
| – | Scrolling the list | `scroll:10` (2,000 px/s for 10 s) | yes |

## Where the native client misses its targets, and why

Memory: all the native client's processes, median (range) of three unlocked runs. CPU: the
unlocked series (indicative).

| Target | Range | Measured as | Native | | Desktop | Native vs desktop |
|---|---|---|---|---|---|---|
| Idle after cold start | 40–70 MB | 10–60 s after the first list frame | 80 (79–83) | above | 159 (159–166) | 50 % lower |
| | | the last minute of 5 | 80 (79–81) | above | 159 (157–164) | 50 % lower |
| Browsing the list | 50–90 MB | while scrolling (last 20 % of 10 s) | 179 (178–193) | above | 319 (303–326) | 44 % lower |
| | | 30 s after scrolling stopped | 88 (86–102) | within | 208 (202–215) | 58 % lower |
| Reading normal mail | 60–100 MB | the 5 s before the 100th mail (J) | 234 (232–236) | above | 599 (561–653) | 61 % lower |
| Reading complex HTML | 90–150 MB | while reading it (last 20 %) | 194 (194–194) | above | 336 (333–349) | 42 % lower |
| | | 90 s after the last | 95 (95–105) | within | 220 (210–234) | 57 % lower |
| Steady state after continuous reading | 70–120 MB | the last 20 % of 1,000 mails | 231 (230–231) | above | 622 (613–650) | 63 % lower |
| | | 2 min after the last mail | 138 (137–141) | above | 382 (378–384) | 64 % lower |
| Idle CPU | < 0.5 % | minutes 1–5 of the idle run, % of one core | 0.08 (0.02–0.14) | within | 0.16 (0.15–0.25) | – |
| Overall memory | ≥ 50 % lower | steady state, per scenario | −1 to 78 % lower | 7 of 11 | | |
| | | fall-back after the activity, per scenario | 48–85 % lower | 9 of 10 | | |

- **Under 50 % lower.**
  - Steady state, four scenarios: settings (32 %), complex HTML (42 %), scrolling (44 %) and
    the background run (−1 %); idle and picture mails are at exactly 50 %.
  - Fall-back: only the background run (48 %).
  - Peak: idle (46 %), complex HTML (45 %), scrolling and background (47 %), and settings
    (34 %).
- **Hidden for more than two minutes**, the native client is no lower at all (74 MB against the
  desktop's 65 MB; see "Minimised and in the background"). That is why the background run's
  steady state, its last 20 %, is the same for both.
- **Where it misses.** In every scenario the native client is within or near its targets once
  the activity stops, and above them while it draws. Two causes account for most of the gap,
  described next: about 90 MB of GPU memory whenever it draws, and the heap the client holds.

### 1. About 90 MB of GPU memory while it draws

Whenever the native client draws frames, its footprint carries about 90 MB in the category
`Owned physical footprint (unmapped) (graphics)`: memory the GPU driver owns on the process's
behalf, not mapped into it. It appears with the first frame and is gone 1–3 s after the last
one. It is why every activity reads 170–250 MB while it runs and 80–140 MB once it stops, and
why the idle run shows brief 90 MB spikes whenever something redraws the window (each spike
coincides with GPU time in the sampler: 0.2–0.3 ms of GPU work and about 10 ms of CPU).

What was measured about it:

- **It does not depend on the window size.** `scroll:3` at 640×410, 1280×820 and 1800×1000:
  88.9, 89.4 and 89.5 MB, while the window's drawables (`IOSurface`) scale with the window
  (3.1, 12.4 and 21.0 MB).
- **The desktop app carries the same amount.** WebKit's GPU process holds 91.0–91.9 MB in the
  same category while the desktop app draws (end of the complex, reading and scrolling runs),
  and drops to 3 MB when it is idle. It is part of the desktop's "WebKit GPU" column above.
- **Settings adds about 76 MB more** (165.7 MB in that category at the end of every settings
  run). The settings sheet is drawn over a full-window `backdrop_blur(4px)`
  (`apps/waftmail/src/app/settings/view.rs`), and GPUI's backdrop filters draw through pooled
  intermediate textures (`native/vendor/WAFTMAIL-PATCHES.md`, "Backdrop filters"). That this
  pool is the 76 MB is likely but was not measured directly.

What it is was not identified: neither `footprint` nor `vmmap` names unmapped memory, and
Instruments' Metal traces were not run. Next steps: a Metal System Trace / Allocations capture of
one frame burst; the same test on a 60 Hz display (this one runs at 240 Hz, and GPUI draws at
the display's rate while WebKit caps at 60 Hz); and, for settings, sizing the backdrop texture
pool and freeing it when no backdrop has been drawn for a while.

### 2. The heap at start and after reading

- **At start** the main process is 68 MB (67–69): the malloc heap is 44–47 MB of dirty pages
  (`vmmap`: 38.7 MB allocated, 9 % fragmentation), the two window drawables 8.2 MB, GPU buffers
  3.5 MB and code and static data about 10 MB. Together with
  `com.apple.SafariPlatformSupport.Helper` (12–13 MB, an Apple service that AppKit's text input
  starts when the window is shown; not started when the client runs hidden) that is 80 MB,
  against a target of 40–70 MB. Which parts of the 39 MB of live heap are fonts, styles, the
  opened conversation or the list was not measured.
- **After reading 1,000 mails** the live heap is 72.5 MB (`vmmap`, against 38.7 MB at idle),
  with 21 % fragmentation (93 MB resident), and stays there: all processes together are at 138
  MB two minutes after the last mail, against a target of 70–120 MB. It grows over the first 75
  or so mails and is then flat to the 1,000th (−1.0 MB per 100 mails from the 200th), so it is
  bounded state, not a leak. The known holders that fill up over that range are the
  conversation cache (12 conversations, `app/detail.rs`), the list's loaded pages, and the text
  system's font and glyph caches (the mailbox mixes Chinese and English); their sizes were not
  measured one by one.
- **After the other scenarios** the heap returns close to its start: 39–42 MB allocated after
  complex mail, compose, settings, translation, scrolling and account switching, 50 MB after the
  picture mails. What stays above the start in their fall-back is allocator retention
  (fragmentation 11–28 %) and the GPU buffers.

Next steps: count the bytes in each cache (the conversation cache's bodies, list pages, font
and glyph caches, decoded pictures) with a heap profiler in a profiling build; keep the
conversation cache's summaries but drop its bodies when it is idle; return free pages to the
system after bursts (`malloc_zone_pressure_relief`). Also, see whether the window can stop
taking text input while no text field has focus: AppKit's text input starts
`SafariPlatformSupport.Helper` (12–13 MB) for such windows (see "No-browser verification").

### 3. Slower to open the complex, simple and picture mails

The user's targets name no latencies, but these are the places where the native client is
slower than the desktop app (unlocked series, indicative):

| Mail | Desktop median | Native median |
|---|---|---|
| Complex HTML mail (77 KB) | 28 ms | 46.3 ms |
| Simple mail opened after it | 18 ms | 26.8 ms |
| Picture mail, body shown | 32 ms | 40.3 ms |

All its pictures shown, the native client is the faster (40 against 49 ms), and the next mail
on J is about even (28.7 against 30 ms). These are the events during which the client was in
front (see "Start-up and latency").

The two definitions are not quite the same. The native time ends when the body view is
painted, so it includes that paint. The desktop time ends at the `requestAnimationFrame` before
WebKit paints, so it doesn't include its paint. Part of the gap may be that difference. How the
native time splits between parsing, styling, layout, text shaping and painting was not
measured.

Next steps:
- profile the complex mail's opening (Time Profiler, or `sample` during `complex:20`);
- give the desktop number its paint too (a second `requestAnimationFrame`), so both end at the
  same point.

### 4. Compose windows that took seconds to appear

**Not a target miss: a benchmark artefact, found and fixed in the method.**

Most native compose windows draw their first frame 20–65 ms after ⌘N (the desktop: about
480 ms). But in the unlocked series some took seconds:
- in the 30-minute run, 19 of the 160 openings took 1.1–8.7 s, all after minute 12;
- in the short runs, 2 of 60 did (1.7 and 3.5 s);
- in the first four minutes of a 60-minute run, 7 did (0.5–4.4 s).

During these stalls the client was **waiting, not working**. In the eight longest of the
30-minute run (1.6–8.7 s, from the sampler):
- the native process used about 2 % of one core, against 5–15 % in the three seconds before;
- it used no GPU time;
- its memory fell to 144 MB, the level it has when no window is drawing.

**Cause: another app was in front and covered the new window, so it drew nothing.**
- **Background windows open behind.** The benchmark's ⌘N is sent inside the app, so its driver
  opens compose windows even while another app is in front. A window that an app in the
  background opens goes behind the frontmost app's windows.
- **GPUI doesn't draw covered windows.** It stops drawing a window that macOS reports as covered
  (`gpui_platform_macos` 0.3.0, `src/window.rs`):
  - `start_display_link` stops the window's display link unless the window's occlusion state
    includes Visible;
  - `windowDidChangeOcclusionState:` starts the link again when the window is uncovered.
- **So the opening ends when the window is uncovered.** The driver's first frame is a
  `Window::on_next_frame` callback, and only a display-link tick runs one.

It was established four ways, on a frozen build of the current tree (commit `bb54f94` plus the
working tree's changes, diff hash `52917cb2ae0ff9e6`):

- **Stacks.** `sample` (2 s at 1 ms intervals) was taken during five slow openings:
  - the main thread waited in the run loop (`mach_msg`) in 762–790 of 790 samples;
  - the only app frames were the driver's 1 ms poll for the first frame (`app/bench.rs`);
  - the worker threads were parked;
  - no lock, keychain, database, font loading or other synchronous wait on the main thread.
- **Reproduced on purpose.** `stallwatch.py --cover` lays a plain window of another app over the
  client while the compose loop runs. That app is `appkit-control.m`, made the frontmost app.
  - Five covers over the client's whole windows (6–20 s each): each ended in one stalled
    opening (3.4, 5.6, 7.3, 9.4 and 19.2 s). In the four where the cover's closing was timed to
    the millisecond, the frame came 9–22 ms after it. In those four, the first 2–4 openings
    under the cover still drew in 41–49 ms before one stalled, so a new window can draw once
    before macOS reports it as covered.
  - Covers over only the left half of the client's windows: 25 openings, none stalled
    (31–80 ms).
- **The original runs.** WindowServer logs every change of frontmost app with its pid, readable
  without root (`log show`).
  - In the 30-minute run, 113 openings came while the client was frontmost: none took over
    66 ms.
  - The other 47 came while another app was in front, 21 of them slow. In 45 of the 47 that app
    was another agent's native client, which a screenshot loop started every 12–25 s, its window
    at the same place on the screen.
  - Every one of the 21 slow openings ended within 21 ms of that other client quitting, when the
    benchmark's client came back to the front.
  - The 60-minute run's seven slow openings fit the same pattern.
- **The desktop's long stalls** in its first 30-minute run were also while another app was in
  front: a J opening of 15.7 s and a simple-mail opening of 8.1 s.

**What it means for users:** nothing that was measured.
- A user's ⌘N comes while the app is in front, so the window opens on top.
- A covered window can't be seen, and it drew within about 20 ms of being uncovered.
- Compose does none of its own work on a frame callback.
- The native client has no way into compose from outside the app yet (mailto, open-URL). The
  feature inventory (`01-ui-and-feature-inventory.md`, compose window) now notes that such a path
  must bring the app to the front first.

**What changed in the method.**
- Latencies count only while the client was in front, for both clients (see "Start-up and
  latency").
- Every run with a window is now a job in the build lane, so the benchmark's client and other
  agents' window tests no longer take the front from each other. In the unlocked series, the
  benchmark's client was itself in front for most of its runs, and may have taken the front
  from other agents' window tests just as theirs took it from the benchmark.

### 5. Scrolling pace

**Explained: another app was in front.** At 240 Hz the native client held 192 frames per second
in the one scrolling run during which it was in front. In the two runs that dropped to frames
33 ms apart, another app was in front for most of the scrolling. GPUI draws an inactive window
at most every 33 ms (see "Scrolling"). The desktop holds 60 fps either way. The locked series
repeats the run in the build lane.

## Long-running stability (unlocked)

**What the run does.** `stability:30` starts the client on the sample mailbox, waits 3 s after
the first list frame and then repeats one loop until 30 minutes have passed, finishing the loop
in progress. Each step goes through the same path as a user's input (the drivers are described
in `native/scripts/bench/PROTOCOL.md`). One loop:

1. J ×40: each press waits until the next conversation is shown, then 150 ms.
2. The complex HTML mail, then a simple one, three times over (as clicks on their rows), 300 ms
   apart.
3. One round of accounts: each of the three accounts and then all of them, as sidebar clicks,
   300 ms apart.
4. Compose twice: ⌘N, 500 ms, its close button (empty draft), 500 ms.
5. Settings twice: ⌘, to open, 300 ms, ⌘, to close, 300 ms.
6. Translate twice: open the next of 30 English mails, T (translation from the loopback model
   shown), 300 ms, T (original shown), 300 ms.
7. Five picture mails, the next five of 30 in turn: each opened, all eight pictures shown,
   300 ms.
8. Three seconds of scrolling the list at 2,000 px/s.

The first 30-minute run of each client logged identical work: 80 loops, made up of:
- 3,200 J presses;
- 240 openings each of the complex and the simple mail;
- 320 account switches;
- 160 compose windows opened and closed;
- 160 settings openings and closings;
- 160 translations on and off;
- 400 picture-mail openings;
- 80 scrolls.

The loopback model received the same 140 requests from each. The J presses do not walk
through the mailbox: the loop's other steps select other conversations first, so the J presses
revisit the same 41 conversations, in both clients. Memory was sampled every second, all
processes, with no `leaks`/`vmmap` pauses until after the cool-down.

**Runs.**
- Desktop: twice, 13:16–13:49 and, to check the growth wasn't a one-off, again 14:11–14:44.
- Native: once for 30 minutes (12:44–13:17). A 60-minute run was started at 14:44 and stopped
  at minute 37 (see "Sixty minutes" below).

The second desktop run had the busiest machine of all the runs:
- the load average reached 51.7;
- the test lane was held in 886 of its 940 two-second samples;
- this report's own no-browser check ran beside it.

It managed 78 loops instead of 80. All processes, MB, median of each minute (*0* = the first
minute of the loop, *last* = the last minute before it ended):

| Minute | 0 | 5 | 10 | 15 | 20 | 25 | last | 2 min after |
|---|---|---|---|---|---|---|---|---|
| Desktop, run 1 | 584 | 632 | 727 | 834 | 954 | 1,051 | 1,132 | 990 |
| … of which WebContent | 367 | 427 | 515 | 617 | 736 | 837 | 918 | – |
| Desktop, run 2 | 506 | 619 | 719 | 815 | 941 | 1,030 | 1,114 | 966 |
| … of which WebContent | 293 | 415 | 517 | 615 | 738 | 826 | 907 | – |
| Native | 272 | 254 | 243 | 240 | 238 | 238 | 238 | 150 |

| | Desktop (2 runs) | Native (1 run) |
|---|---|---|
| First 5 minutes, median | 566 MB (553–580) | 249 MB |
| Last 5 minutes, median | 1,089 MB (1,075–1,103) | 238 MB |
| Trend over the second half | +20.4 MB/min (20.1–20.7) | +0.1 MB/min |
| Main process, first → last 5 minutes | 43 → 47 MB | 237 → 225 MB |
| Peak | 1,203 MB (1,197–1,210) | 336 MB |
| Two minutes after the last loop | 978 MB (966–990) | 150 MB |
| CPU over the 30 minutes (% of one core) | 60.3 % (54.8–65.7) | 14.3 % |

The desktop's growth repeated almost exactly: its WebContent process gained about 620 MB in
each run, at 20.1 and 20.7 MB per minute over the second half. The second run had a busier
machine and two fewer loops and grew the same, which points to the work done, not the
machine's load.

![Stability](perf/unlocked/memory-stability-30.png)

The two desktop runs are drawn in two shades. The native line's short drops after about minute
12 are the compose windows that took seconds to appear while another agent's client covered
them (see "Compose windows that took seconds to appear"): while one waited, nothing drew, and
the client's drawing memory was released.

### Sixty minutes (native)

Not measured yet. A 60-minute run started at 14:44, outside the build lane, and was stopped at
minute 37 when every run that opens a window moved into the build lane. It is set aside and not
reported: it ran beside other agents' windows and, from minute 19, beside this report's own
stall reproductions. A run this long can't fit in a build-lane job of under 10 minutes, so the
60-minute run waits for the quiet machine, with the other long runs.

## Leak analysis

Memory that grows during use is not necessarily a leak: caches fill up to their bounds,
allocators keep freed pages, and GPU memory comes and goes with drawing. The runs separate
these by looking at the same activity repeated, at the fall-back after it, at the trend over
a long run, and at what the memory consists of (`footprint` categories, `vmmap` malloc zones),
never at one snapshot.

**Native client.**

- *Repeated activities return to the start.* After 20 complex mails, 20 compose windows, 30
  settings openings, 20 translations, 10 account rounds and 10 s of scrolling, the live heap
  of the main process is 39–42 MB (`vmmap`, against 38.7 MB at idle) and the whole client is
  85–100 MB, against 80 MB idle. What remains above idle is allocator retention (11–28 %
  fragmentation) and GPU buffers, not live objects.
- *Reading levels off.* Reading 1,000 mails adds about 34 MB of live heap, all of it within the
  first 75 or so mails; from the 200th mail on the trend is −1.0 MB per 100 mails (−1.2 to
  +0.3). Bounded caches, not a leak (see "The heap at start and after reading").
- *Thirty minutes do not grow it.* The stability run is at 238 MB from minute 20 to minute 29
  (+0.1 MB/min over the second half) and falls to 150 MB two minutes after it. Its live heap at
  the end is 66 MB with 34 % fragmentation (118 MB resident): the gap between the 150 MB
  fall-back and the 80 MB idle is that heap's caches, the allocator's free pages and the GPU
  buffers (`IOAccelerator` 20 MB, against 3.5 MB at idle), not a growing amount.
- *`leaks`* (restricted mode, after the stability run): 459 unreachable blocks, 3.4 MB. 3.2 MB
  of it is three large untyped blocks (1.3, 1.2 and 0.8 MB); the rest are small Objective-C
  objects (`NSMutableArray`) and a cycle of `NSXPCConnection`s of Apple's LinkServices
  (`LNDaemonApplicationInterface`), which the desktop app's main process shows as well. Whether
  the three large blocks are truly unreferenced (`leaks` in restricted mode can't read every
  region) and whether they grow with time was not established: one `leaks` snapshot is not a
  trend, and the 30-minute memory trend above shows no growth that size would need to matter.

**Desktop app.**

- *The main process is flat* (43 → 47 MB over 30 minutes). `leaks` finds 933 and 1,010
  unreachable blocks (33 and 34 KB) after the two runs, among them the same three LinkServices
  `NSXPCConnection` cycles (417 blocks) and 50 `ipcURLSchemeHandler` objects.
- *Its WebContent process keeps growing in the stability run, with no sign of levelling off:*
  367 → 918 and 293 → 907 MB in the two 30-minute runs, a steady 20 MB per minute, and the
  client is still at 966–990 MB two minutes after the activity stopped. At the end, 747 MB of
  it is dirty `WebKit Malloc` (WebKit's and JavaScript's heap), with another 653 MB marked
  reclaimable (purgeable, not counted). The 1,000-mail reading run shows the same in two of
  three repetitions (+9.7 MB per 100 mails after the 200th). Whether this is the app's
  JavaScript keeping old objects alive or WebKit's caches not being trimmed was not determined
  (WebContent can't be inspected without root); it is the desktop app's largest memory problem
  in these runs.
- In the shorter runs the desktop's fall-back is 50–230 MB above its idle, mostly WebContent's
  heap and WebKit's GPU process.

## No-browser verification

`native/scripts/bench/nobrowser.py` checks the native client in three ways; the desktop app is
the positive control for the run-time checks.

**Static** (the binary that was measured):

- `cargo tree` of `waftmail-native` and of `waftmail-core` (normal and build dependencies,
  `aarch64-apple-darwin`): 507 and 278 distinct crates, none of them tauri, wry, tao,
  webkit2gtk, webview2, cef, chromium, JavaScriptCore or `objc2-web-kit`. The crates with "web"
  in the name are image-webp, parley_web (CSS text-transform and white-space collapsing for
  Parley), rustls-webpki, web-time (std::time on Wasm), web_atoms (html5ever's atoms) and
  webpki-roots: none is an engine.
- `otool -L`: 22 libraries (AppKit, QuartzCore, CoreGraphics, CoreText, Metal, PDFKit,
  Security, Network, UserNotifications …); no WebKit, WebCore or JavaScriptCore.
- `nm -u`: 915 imported symbols, none from a web engine; the Objective-C classes it uses are
  AppKit, Core Animation, Foundation, PDFKit (`PDFDocument`) and UserNotifications ones.
- `strings`: no `WKWebView`, `WebView`, `JavaScriptCore`, `com.apple.WebKit`, `JSContext`,
  CEF or WebView2 names, so no class is looked up by name at run time either.

**At run time.** Three clients ran while being watched:
- each client through `stability:3` (start, reading, complex HTML, accounts, compose,
  settings, translation against the loopback model, picture mails, scrolling) and through
  `background` (minimised, restored, closed to the background for 3 minutes, shown);
- the smallest AppKit app, with and without a focused text field
  (`native/scripts/bench/appkit-control.m`), as a control for what macOS itself does.

How each thing was checked:

1. **Processes.** Which processes the client is responsible for, every 0.5–1 s through every
   benchmark run (32 runs per client so far) and every 20 s in these runs. The same responsible-pid
   list the memory figures use.
2. **Engine heaps.** `vmmap -w` of each of those processes every 20 s. A WebKit view or a
   JavaScript context leaves regions of its own: `WebKit Malloc` (WebKit's allocator),
   `JS VM …` (a JavaScript VM's reservations) and `JS JIT Generated Code`.
3. **Libraries.** The libraries each process has loaded, from the same `vmmap`, leaving out the
   shared-cache entries vmmap marks "unused". `lsof` can't show these: system libraries live in
   the shared cache, not in files of their own.
4. **WebKit services.** The XPC services the main process connected to (unified log,
   `activating connection`). A WebKit view connects to `com.apple.WebKit.WebContent`,
   `.Networking` and `.GPU`.
5. **Load trace.** When each web-engine library was loaded (`DYLD_PRINT_LIBRARIES`), and
   through which links (`dyld_info -dependents`; `otool -L` for the stripped desktop binary).

| | Native client | Desktop app (positive control) | AppKit control | AppKit control + text field |
|---|---|---|---|---|
| Processes it was responsible for | itself, `com.apple.SafariPlatformSupport.Helper` | itself, WebKit WebContent, Networking and GPU, `com.apple.audio.SandboxHelper`, `MTLCompilerService` (at times), `SafariPlatformSupport.Helper` (compose) | itself | itself, `SafariPlatformSupport.Helper` |
| Web-engine heaps in any of them | **none** | `WebKit Malloc` and `JS VM` in the main process and all three WebKit processes; JIT code in WebContent | none | none |
| Connections to WebKit's services | **none** (21 services in all) | WebContent, Networking, GPU (35–50 services) | none (19) | none (22) |
| WebKit, WebCore, JavaScriptCore loaded in the main process | yes: at start-up, through Writing Tools | yes: the binary links WebKit | yes: through Writing Tools | yes: through Writing Tools |

**Result: the native client starts no web engine.** No WebContent, Networking or GPU process
of WebKit, no other browser process, no WebKit or JavaScript heap in any of its processes, and
no connection to WebKit's services, in any scenario, including complex HTML mail, compose,
translation and the background.

Two system behaviours appear in it. The control shows both in an app with no web code at all:

- **WebKit's libraries are loaded, but not used.** The binary doesn't link them:
  - `otool -L` and the link closure of its libraries (`dyld_info`) reach `WritingTools`, which
    AppKit weak-links, but not WebKit.
  - At start-up, macOS loads Writing Tools' interface, `WritingToolsUI`, which isn't among those
    links. Its links bring the rest:
    `WritingToolsUI → GenerativeAssistantSettings (weak) → GenerativePartnerServiceUI → WebKit
    → WebCore, JavaScriptCore`.
  - The smallest AppKit app loads the same libraries the same way when its window is shown.
  - Loaded this way, they create nothing: neither process holds a WebKit or JavaScript heap.
- **`com.apple.SafariPlatformSupport.Helper`** (12–13 MB) is an Apple XPC service that
  AppKit's text input starts for an app whose window takes text input.
  - The control with a focused text field gets it; the plain window doesn't. In the native
    client it appears when the window is shown, right after the input method client and the
    text cursor UI connect (unified log), and not when the client runs hidden.
  - It has WebKit's libraries loaded, but no engine heap of its own.
  - It counts in the native client's memory figures (12–13 MB of the 80 MB at idle).
  - Neither the client nor GPUI asks for it by name: `strings` finds no "SafariPlatformSupport"
    in the binary.

The raw lists (process names, libraries, services, load traces) are in the work directory's
`nobrowser/` folder.


## What could not be measured

- **A cold file cache.** "Cold start" here is a new process with the OS file cache warm:
  emptying it (`purge`) needs root. Every binary had also been launched once before the
  measured runs (the first launch of a newly copied unsigned binary waits about a minute for
  the system's assessment, which says nothing about either app).
- **WindowServer's share.** Both clients' windows are composited by WindowServer, a root
  process whose CPU, GPU time and memory can't be read or split per client without root. Every
  figure here leaves it out, for both.
- **GPU memory as a number of its own.** Apple silicon has no separate video memory. What the
  GPU uses for a process is in that process's `phys_footprint`, in `footprint`'s categories
  `IOSurface`, `IOAccelerator (graphics)` and `Owned physical footprint (unmapped) (graphics)`,
  which the memory-by-kind chart groups as "GPU and window surfaces". `ioreg` gives each
  process's GPU *time* (used here) but not its GPU memory.
- **Frames as displayed.** Scrolling smoothness is the interval between each client's own frame
  callbacks (`requestAnimationFrame`, GPUI's `on_next_frame`), not when each frame reached the
  display; present times need Instruments' Metal System Trace. WebKit runs its callbacks at
  60 Hz on this 240 Hz display and GPUI at up to 240 Hz, so the two aim at different rates.
- **Heap contents.** Neither build can say which of its caches hold its heap. `leaks` only
  finds unreachable blocks; Rust allocations carry no type names; WebKit's processes are
  platform binaries that refuse inspection. `leaks` ran on the two main processes only, in its
  restricted mode (neither binary has `get-task-allow`, and re-signing them was out of bounds).
- **Energy.** The energy column is the kernel's billed-energy estimate per process
  (`ri_energy_nj`), not a power measurement.
- **Sync, remote pictures, real accounts.** By design: both clients ran offline with sample
  accounts, sync off and remote pictures blocked; their costs are not in these figures.
