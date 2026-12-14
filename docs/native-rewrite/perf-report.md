# Native client vs desktop app: performance and memory on macOS

The desktop app (Tauri + React in WebKit) and the native client (Rust + GPUI) were run on the same Mac with the
same synthetic mailbox, through the same eleven scenarios, each at least three times. Memory
counts every process each client is responsible for: for the desktop its main process plus
WebKit's WebContent, Networking and GPU processes. Every figure below was measured, with the
method and its limits further down. The generated tables with every scenario, repetition and
machine-state record are in [`perf/tables.md`](perf/tables.md).

## Summary

<!-- SUMMARY-TABLE -->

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
on the same machine during the runs. Every run records the 1-minute load average and the
number of compiler and linker processes before and after it (tables in the appendix).

**Series.**
- *Unlocked*: the full scenarios, three repetitions each, the two clients back to back with
  the order alternating (native first in repetitions 1 and 3, desktop first in 2). Memory
  figures come from this series. Other builds ran at the same time, so its CPU and latency
  figures are not the cleanest.
- *Locked*: shorter forms of the latency- and CPU-sensitive scenarios, three repetitions, each
  old/new pair inside one hold of the repository's build lock (`native/scripts/locked.sh`;
  stretches of at most 14 minutes), so no compiler or linker ran during them. CPU and latency
  figures in the summary come from this series.
- *Stability*: 30 minutes of mixed activity per client, once each.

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
| 11 | Long-running stability | `stability:30` | yes |
| – | Scrolling the list | `scroll:10` (2,000 px/s for 10 s) | yes |

## Where the native client misses its targets, and why

<!-- TARGETS-TABLE -->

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
  (`vmmap`: 38.7 MB allocated, 9 % fragmentation), the two window drawables 8.2 MB, GPU
  buffers 3.5 MB and code and static data about 10 MB. Together with
  `com.apple.SafariPlatformSupport.Helper` (12–13 MB, an Apple service started for the client
  when its window is shown; not started when it runs hidden) that is 80 MB, against a target of
  40–70 MB. Which parts of the 39 MB of live heap are fonts, styles, the opened conversation or
  the list was not measured.
- **After reading 1,000 mails** the live heap is 72.5 MB (`vmmap`, against 38.7 MB at idle),
  with 21 % fragmentation (93 MB resident), and stays there: all processes together are at
  138 MB two minutes after the last mail, against a target of 70–120 MB. It grows over the first 75 or so mails and is then flat
  to the 1,000th (−1.0 MB per 100 mails from the 200th), so it is bounded state, not a leak. The
  known holders that fill up over that range are the conversation cache (12 conversations,
  `app/detail.rs`), the list's loaded pages, and the text system's font and glyph caches (the
  mailbox mixes Chinese and English); their sizes were not measured one by one.
- **After the other scenarios** the heap returns close to its start: 39–42 MB allocated after
  complex mail, compose, settings, translation, scrolling and account switching, 50 MB after the
  picture mails. What stays above the start in their fall-back is allocator retention
  (fragmentation 11–28 %) and the GPU buffers.

Next steps: count the bytes in each cache (the conversation cache's bodies, list pages, font
and glyph caches, decoded pictures) with a heap profiler in a profiling build; keep the
conversation cache's summaries but drop its bodies when it is idle; return free pages to the
system after bursts (`malloc_zone_pressure_relief`); and find what starts
`SafariPlatformSupport.Helper` with the window.

<!-- LATENCY-MISSES -->

## Long-running stability (30 minutes each, unlocked)

`stability:30` repeats one loop for 30 minutes: read 40 mails (J), the complex mail three
times, one round of accounts, compose twice, settings twice, translate twice, five picture
mails, 3 s of scrolling. Both clients completed 80 loops. One run each (memory sampled every
second; all processes):

| Minute | 0 | 5 | 10 | 15 | 20 | 25 | 29 | 2 min after |
|---|---|---|---|---|---|---|---|---|
| Desktop, all processes (MB) | 584 | 632 | 727 | 834 | 954 | 1,051 | 1,128 | 989 |
| of which WebContent | 367 | 427 | 515 | 617 | 736 | 837 | 913 | – |
| Native, all processes (MB) | 272 | 254 | 243 | 240 | 238 | 238 | 238 | 150 |

| | Desktop | Native |
|---|---|---|
| First 5 minutes, median | 580 MB | 249 MB |
| Last 5 minutes, median | 1,103 MB | 238 MB |
| Trend over the second half | +20.7 MB/min | +0.1 MB/min |
| Main process, first → last 5 minutes | 44 → 46 MB | 237 → 225 MB |
| Peak | 1,210 MB | 336 MB |
| Two minutes after the last loop | 989 MB | 150 MB |
| CPU over the 30 minutes (% of one core) | 54.8 % | 14.3 % |

![Stability](perf/unlocked/memory-stability-30.png)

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

- *The main process is flat* (44 → 46 MB over 30 minutes). `leaks` finds 933 unreachable
  blocks, 33 KB in all, among them the same three LinkServices `NSXPCConnection` cycles
  (417 blocks) and 50 `ipcURLSchemeHandler` objects.
- *Its WebContent process grows without bound in the stability run:* 367 → 913 MB in 30
  minutes, a steady 20 MB per minute, and the client is still at 989 MB two minutes after the
  activity stopped. At the end, 747 MB of it is dirty `WebKit Malloc` (WebKit's and JavaScript's heap),
  with another 653 MB marked reclaimable (purgeable, not counted). The 1,000-mail reading run
  shows the same in two of three repetitions (+9.7 MB per 100 mails after the 200th). Whether
  this is the app's JavaScript keeping old objects alive or WebKit's caches not being trimmed was
  not determined (WebContent can't be inspected without root); it is the desktop app's largest
  memory problem in these runs.
- In the shorter runs the desktop's fall-back is 50–230 MB above its idle, mostly WebContent's
  heap and WebKit's GPU process.

<!-- SECTIONS-AFTER-RESULTS -->

## No-browser verification

`native/scripts/bench/nobrowser.py` checks the native client in three ways; the desktop app is
the positive control for the run-time checks.

**Static** (the binary that was measured):

- `cargo tree` of `waftmail-native` and of `waftmail-core` (normal and build dependencies,
  `aarch64-apple-darwin`): 507 and 278 distinct crates, none of them tauri, wry, tao,
  webkit2gtk, webview2, cef, chromium, JavaScriptCore or `objc2-web-kit`. The crates with "web"
  in the name are image-webp, parley_web (CSS text-transform and white-space collapsing for Parley), rustls-webpki,
  web-time (std::time on Wasm), web_atoms (html5ever's atoms) and webpki-roots: none is an engine.
- `otool -L`: 22 libraries (AppKit, QuartzCore, CoreGraphics, CoreText, Metal, PDFKit,
  Security, Network, UserNotifications …); no WebKit, WebCore or JavaScriptCore.
- `nm -u`: 915 imported symbols, none from a web engine; the Objective-C classes it uses are
  AppKit, Core Animation, Foundation, PDFKit (`PDFDocument`) and UserNotifications ones.
- `strings`: no `WKWebView`, `WebView`, `JavaScriptCore`, `com.apple.WebKit`, `JSContext`,
  CEF or WebView2 names, so no class is looked up by name at run time either.

<!-- NOBROWSER-RUNTIME -->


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
