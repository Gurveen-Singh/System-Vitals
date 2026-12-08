# Performance benchmarks

Reproduce with `npm run tauri build -- --no-bundle`, then
`powershell -ExecutionPolicy Bypass -File scripts\benchmark.ps1 -Maximize`.
`scripts\probe-visibility.ps1` shows which backend calls the page makes when shown and minimized.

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
