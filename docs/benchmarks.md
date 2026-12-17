# Performance benchmarks

Reproduce with `npm run tauri build -- --no-bundle`, then
`powershell -ExecutionPolicy Bypass -File scripts\benchmark.ps1 -Maximize`.
`scripts\probe-visibility.ps1` shows which backend calls the page makes when shown and minimized.
`scripts\render-cost.ps1` splits CPU by page and WebView2 process type; `scripts\cdp-profile.mjs` profiles the
page's JavaScript (both use a localhost debugging port on an instance they start).

Setup for all runs: Intel i7-8550U (8 logical processors), 7.9 GB RAM, on AC power, machine in normal use, default
settings (5 s sampling), about 2 minutes per phase after a 60 s warm-up. Totals cover the app and its 6 WebView2
processes. Release builds, 2026-12-07: "before" is commit `c4bf4d8`; "after" is `c4bf4d8` plus the changes below.

## Before and after, window maximized

| Metric | Before: shown | After: shown | Before: minimized | After: minimized | Target |
|---|---|---|---|---|---|
| CPU, share of whole machine | 1.38 % | **0.22 %** | 0.78 % | **0.08 %** | < 1 % |
| Private memory, median | 149 MB | **122 MB** | 150 MB | **118 MB** | < 150 MB |
| Private memory, max | 165 MB | **128 MB** | 162 MB | **126 MB** | < 150 MB |
| CPU, Rust process only | 0.57 % | 0.04 % | 0.07 % | 0.05 % | |
| Private memory, Rust process | 12 MB | 10 MB | 12 MB | 10 MB | |
| Summed working set | 460 MB | 408 MB | 452 MB | 405 MB | |
| Process I/O writes | 45 KB/s | 39 KB/s | 41 KB/s | 1.3 KB/s | minimal |

A third run with the window at its default size (after the changes) gave 0.23 % / 121 MB shown and
0.06 % / 113 MB minimized, with 8.5 KB/s writes shown.

## After adding startup analysis, window maximized (2026-12-10)

Release build of `a79d508` plus the Startup page; the Diagnostic Center now also reads the startup report
(collected at most every 10 minutes, about 4 s the first time).

| Metric | Shown (Dashboard) | Minimized | Target |
|---|---|---|---|
| CPU, share of whole machine | 0.35 % | 0.09 % | < 1 % |
| Private memory, median / max | 130 / 135 MB | 99 / 123 MB | < 150 MB |
| CPU, Rust process only | 0.09 % | 0.07 % | |
| Process I/O writes | 48 KB/s | 0.6 KB/s | minimal |

Shown-window CPU and memory are higher than in the previous run (0.22 %, 122 MB). With one run each on a machine in
use, it is not known how much of that is the change and how much is variation.

## After adding event-log analysis, window maximized (2026-12-10)

Two consecutive runs of the same release build (`466563d` plus event-log analysis).

| Metric | Run A shown | Run B shown | Run A minimized | Run B minimized | Target |
|---|---|---|---|---|---|
| CPU, share of whole machine | 0.37 % | 0.51 % | 0.41 % | 0.06 % | < 1 % |
| Private memory, median / max | 137 / 140 MB | 129 / 142 MB | 82 / 111 MB | 80 / 86 MB | < 150 MB |
| CPU, Rust process only | 0.08 % | 0.08 % | 0.07 % | 0.06 % | |
| Process I/O writes | 6.9 KB/s | 14.3 KB/s | 13.8 KB/s | 0.5 KB/s | minimal |

- The higher minimized CPU in run A did not repeat in run B. The extra was in WebView2 processes, not the Rust
  process; the cause is unknown.
- Shown-window CPU has risen over the last runs (0.22, 0.35, 0.37, 0.51 %) while the Rust process stayed at
  0.04-0.09 %. The rise is in WebView2 drawing and has not been explained; the target is still met, with less margin.
- Peak private memory with the window shown (142 MB) is close to the 150 MB target.

## Investigation: rising WebView CPU (2026-12-11)

Per-page measurement (`render-cost.ps1`, maximized, 60 s per page) showed the cost was the Dashboard's JavaScript:
about 0.4 s of script per minute, against 0.05 s on Diagnostic Center and none on Settings. Layout, style and the
GPU process were small; the Rust process stayed at about 0.05 %.

A JavaScript profile attributed 224 of 429 ms per minute to the chart's time-label formatter
(`src/historySeries.ts`). The chart library formats a label for every point on each redraw (every 10 s) to decide
which labels fit, and each call created a new date formatter; once history spans more than one day, each label
formats a date as well. That cost grows with saved history, which fits the rise across runs, but earlier builds
were not profiled, so this is the likely rather than proven cause of the rise.

Fix: formatters created once and labels remembered. Same measurements, release build:

| Measure (Dashboard, maximized) | Before | After |
|---|---|---|
| JavaScript self time per minute (profile) | 429 ms | 304 ms |
| Of which the label formatter | 224 ms | not among top functions |
| Page script time per minute (two runs) | 0.39, 0.42 s | 0.26, 0.17 s |
| WebView page process CPU (two runs) | 0.147, 0.141 % | 0.152, 0.086 % |
| Benchmark CPU shown / minimized | 0.37 and 0.51 % / 0.41 and 0.06 % | 0.28 % / 0.04 % |
| Benchmark private memory shown, median / max | 137 / 140, 129 / 142 MB | 132 / 135 MB |

The reduction in JavaScript work is clear. Process-level CPU is lower in the benchmark but within the run-to-run
variation seen before, so its size is not established. The remaining Dashboard cost is mostly the chart library
redrawing about 180 points every 10 s.

## After adding the storage analyzer (2026-12-11)

Release build of `9288202` plus the label fix and the storage analyzer.

| Metric | Run 1 shown | Run 2 shown | Run 1 minimized | Run 2 minimized | Target |
|---|---|---|---|---|---|
| CPU, share of whole machine | 0.44 % | 0.24 % | **1.37 %** | 0.29 % | < 1 % |
| CPU, Rust process only | 0.05 % | 0.05 % | **0.57 %** | 0.06 % | |
| Private memory, median / max | 135 / 141 MB | 131 / 133 MB | 128 / 145 MB | 77 / 98 MB | < 150 MB |

Run 1's minimized phase missed the target. It did not repeat in three further checks of the same build:
`probe-visibility.ps1` (no backend calls while minimized), `thread-cpu.ps1` (Rust process 0.039 % over 180 s
minimized, every 10 s slice between 0.02 and 0.08 CPU-seconds, no bursts) and run 2. Run 1's minimized memory also
stayed high, as if the page had kept working; one explanation is that the minimize notice was missed once, so the
page kept polling, but this has not been shown. Earlier run A (2026-12-10) had a similar unexplained minimized
reading. Open item in ROADMAP.md.

A storage scan (on demand only) took 29-31 s and 12.3 CPU-seconds of one core for 328,000 files, at background
priority.

## Self-correcting minimize detection (2026-12-11)

Investigation of the unexplained minimized readings: a stress test (`scripts/minimize-stress.ps1`, 81 checks of
minimize, minimize-without-activating, restore and show-normal with varied timing, comparing the page's pause state
with Windows' own) found **no** mismatch with the previous design, and starting the app minimized is not possible
(Tauri ignores the start-minimized request). The cause of those readings remains unknown.

The design was nevertheless changed so that no single event matters: the backend reads the real window state on
every window event and on every sampler tick (5 s), and reports only changes; the page asks for the state at load
instead of assuming "shown". Release build, after the change:

| Check | Result |
|---|---|
| Stress test, 81 checks | 0 mismatches; page state set from the start |
| Backend calls while minimized (32 s) | none |
| Benchmark 1, shown / minimized CPU | 0.33 % / 0.07 % |
| Benchmark 2, shown / minimized CPU | 0.38 % / 0.07 % |
| Private memory shown, median / max | 136 / 138 and 134 / 137 MB |
| Private memory minimized, median / max | 117 / 123 and 76 / 84 MB |

Whether the earlier spikes can still happen is not known, because they were never reproduced.

## First analysis and window state at launch (2026-12-11)

**First analysis.** The log showed the first analysis taking 5.5 s: the startup report (4.1 s) and event-log report
(1.5 s) were collected one after the other inside it. Now both start at launch, in parallel, on background
threads; analysis uses whichever reports are ready, marks `checksPending` otherwise, and refreshes old ones in the
background. Measured on a release build: Diagnostic Center opened 3.8 s after launch showed its first result
0.5 s later (was about 5.5 s), with a "checks still running" notice that cleared once both reports were in. Each
report was collected once.

**Window state at launch.** While checking that, a real bug appeared: in 4 of about 9 launches of one build, the page
stayed paused for the whole observation (15-20 s) although Windows reported the window as shown every second; the
log had a single "window minimized" and no correction. The cause was not found: a build with extra diagnostics
showed 0 of 22, so the failure is timing-sensitive. Tauri's cross-thread state query returns an error when the
window is not yet registered, which the code then ignored silently; that is one possible path, not a proven one.

Changes, so that a wrong "minimized" cannot persist whatever its cause:
- an unreadable state counts as "shown" (a wrong "shown" costs polling; a wrong "minimized" freezes the display),
  and the first read error is logged;
- any click, key, pointer press or focus resumes a paused page at once and asks the backend to read again;
- the page reads the state at load through the same check.

Final release build: 0 wrong states in 16 launches; benchmark 0.28 % CPU shown, 0.05 % minimized; 140 MB peak
private memory shown.

## After adding the developer environment (2026-12-11)

| Metric | Shown (Dashboard) | Minimized | Target |
|---|---|---|---|
| CPU, share of whole machine | 0.34 % | 0.05 % | < 1 % |
| Private memory, median / max | 141 / **146 MB** | 104 / 104 MB | < 150 MB |

Peak private memory with the window shown has risen across releases (128, 135, 140, 144, 146 MB) and is now 4 MB
below the target. Almost all of it is WebView2; the Rust process holds about 15 MB. Every page is in the main
JavaScript bundle; loading pages on demand is the first thing to try.

## Loading pages on demand (2026-12-16)

Windows had updated to build 26300 (WebView2 159.0.4402.55), so the previous build was re-measured first. Both
runs: release build, window maximized, one after the other.

| Metric (window shown) | Before | After | Target |
|---|---|---|---|
| Private memory, median / max | 134 / 141 MB | 130 / 133 MB | < 150 MB |
| CPU, share of whole machine | 0.24 % | 0.25 % | < 1 % |
| Main JavaScript bundle | 307 KB | 264 KB | |

After, by process: renderer 42, GPU 37, browser 24, app (Rust) 12, network 6, storage 3, crash handler 2 MB.
Minimized: 72 MB median, 0.05 % CPU.

The difference is small, about the size of the variation seen between runs of one build, so the saving is not
established. Only 43 KB of code moved out of the main bundle. The same "before" build peaked at 146 MB on
2026-12-11 and 141 MB here, so the earlier reading of memory rising with each page added was at least partly
run-to-run variation; adding pages was not shown to be the cause. Most memory belongs to WebView2's own processes.

## After adding the temporary-file clean-up (2026-12-17)

| Metric | Shown (Dashboard) | Minimized | Target |
|---|---|---|---|
| CPU, share of whole machine | 0.28 % | 0.04 % | < 1 % |
| Private memory, median / max | 137 / 145 MB | 128 / 129 MB | < 150 MB |

Shown, by process: renderer 46, GPU 41, browser 25, app 14, network 6, storage 3, crash handler 2 MB. Peak memory is
5 MB under the target; the previous run peaked at 133 MB. One run, so it is not known how much is the change.
Minimized memory was not trimmed this time (128 MB against 67-104 MB before).

## Memory investigation: WebView2 browser options (2026-12-17)

The 2026-12-17 clean-up build peaked at 145 MB, 5 MB under the target. By process type the largest were the page's
renderer (about 42 MB), the GPU process (about 40 MB) and the browser process (about 26 MB). Browser options can be
tried without changing the app, through `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`; `scripts/memory-compare.ps1`
launches the same release build with each option set in turn, four rounds, interleaved so that drift in the machine
affects all sets alike (window maximized, 45 s warm-up, 60 s measured).

| Option | Private memory, median of 4 runs | Highest peak | CPU (mean of 4) |
|---|---|---|---|
| none (as shipped) | 134 MB | 141 MB | 0.26 % |
| `--in-process-gpu` | 107 MB | 110 MB | 0.27 % |
| `--disable-gpu` | 108 MB | 113 MB | 0.28 % |

Run-to-run spread within a set was about 2 MB, so the 27 MB saving is far outside it. Both options remove the
separate 40 MB GPU process: `--in-process-gpu` moves GPU work into the browser process (40 MB there), `--disable-gpu`
uses software drawing and leaves a 14 MB GPU process.

CPU by page (`scripts/render-cost.ps1 -ExtraArgs`, 45 s per page, one run per option, then Dashboard repeated):

| Total CPU, share of machine | none | `--in-process-gpu` | `--disable-gpu` |
|---|---|---|---|
| Dashboard | 0.20, 0.20 % | 0.26, 0.30 % | 0.84, 0.26, 0.24 % |
| Process Explorer | 0.35 % | 0.27 % | 0.33 % |
| Diagnostic Center | 0.06 % | 0.08 % | 0.08 % |

One `--disable-gpu` Dashboard reading (0.84 %, with about twice the page layouts) did not repeat in two further runs
and is unexplained. **Chosen: `--disable-gpu`**, set as `additionalBrowserArgs` in `tauri.conf.json` (with Tauri's
own default `--disable-features=...`, which setting the option replaces). Reasons: it saves the same memory with the
same measured CPU, keeps the GPU in a separate process, and does not depend on the graphics driver; in-process GPU
might take the whole browser process down with a driver fault (not tested). Not measured: high-resolution or multi-monitor
displays, where software drawing may cost more CPU, other machines, battery. If CPU on such a display is a problem,
remove the option (memory returns to about 134 MB).

Release build with the option, window maximized (full `benchmark.ps1`):

| Metric | Shown (Dashboard) | Minimized | Target |
|---|---|---|---|
| CPU, share of whole machine | 0.27 % | 0.04 % | < 1 % |
| Private memory, median / max | 108 / 109 MB | 107 / 108 MB | < 150 MB |

Shown, by process: renderer 41, browser 26, app 15, GPU 14, network 7, storage 3, crash handler 2 MB.

## Minimized CPU soak (2026-12-17)

`scripts/soak-minimized.ps1` launches the release build six times (same build as above), minimizes it after 8, 30,
8, 60, 15 and 30 s (including right after start, where the window-state race was seen), waits 20 s, then records CPU
per WebView2 process type in 10 s slices for 5 minutes (30 slices per launch, 180 in all), and reads the app's log.

| Launch (minimized after) | Average CPU | Worst 10 s slice |
|---|---|---|
| 8 s | 0.054 % | 0.12 % |
| 30 s | 0.052 % | 0.17 % |
| 8 s | 0.056 % | 0.21 % |
| 60 s | 0.043 % | 0.12 % |
| 15 s | 0.123 % | **1.82 %** at +222 s |
| 30 s | 0.058 % | 0.14 % |

One slice in 180 was high: 1.82 % of the machine for 10 s, split between the page renderer (0.68), the GPU process
(0.58) and the browser process (0.41). The Rust process was not involved, the log had no "calls while the window was
minimized" warning (the new check in `callwatch.rs`), and no state change: the page was not polling. That is
drawing work in WebView2 with no cause from inside the app. A likely trigger is something outside the app asking
for its window contents (for example a taskbar preview), but that was **not shown**. The earlier readings (Rust
process at 0.57 % over 120 s; 0.41 % total) did not recur in 30 minutes, so they remain unexplained; neither this
spike nor those are large enough to change the average (0.064 % over all launches, 0.04 % in the full benchmark).

## After adding power, GPU, History and clear history (2026-12-17)

Release build; power state and GPU counters are now read every sample (about 3.5 ms for all counters together).

| Metric | Shown (Dashboard) | Minimized | Target |
|---|---|---|---|
| CPU, share of whole machine | 0.29 % | 0.06 % | < 1 % |
| CPU, Rust process only | 0.07 % | 0.05 % | |
| Private memory, median / max | 86 / 105 MB | 55 / 63 MB | < 150 MB |

CPU is within the earlier range (0.27 % before these additions). Memory is lower than the 108 MB measured earlier
the same day, with every process smaller, including the Rust process (9 MB against 15); that pattern suggests
Windows trimmed working sets during this run rather than a saving from the change. One run.

## What changed between the runs
- Polling stops while minimized. WebView2 kept `document.visibilityState` at "visible", so the backend now reports
  minimize and restore. Probe: 25 calls in 32 s before, none after.
- The Dashboard polls the current sample at the sampling interval (5 s) instead of every 2 s.
- History returns three values per point instead of full samples with process lists.
- The charting library is a separate chunk loaded when the chart is drawn.

The effect of each change was not measured separately.

## Reading the results
- "Private memory" is the private working set, the figure Task Manager shows. The summed working set counts pages
  shared between processes more than once.
- I/O writes include inter-process pipes, so they are an upper bound and not a disk-write measurement. With the
  window shown they depend mostly on window size.
- One run per configuration, on a machine in use. Background load and CPU clock differed between runs.

## Not measured
Process Explorer open, other pages, battery power, startup time, long runs (hours), other hardware.
