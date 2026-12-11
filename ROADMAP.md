# Roadmap and progress log

## Done (verified: 87 Rust tests, 25 frontend tests, opt-in live CPU load test, clippy -D warnings, tsc, vite build)
- Phase 1: Tauri/React foundation, shared model, real collectors (sysinfo + PDH), dashboard.
- Phase 2 (partial): 5 s sampler, ring buffer, SQLite persistence with retention, read-only process explorer.
- Process explorer: parent/child tree, signatures, service mapping, classification with reasons.
- Phase 4 (partial): Startup page: startup programs, tasks and services with publisher and state;
  sign-in timing; unexpected shutdowns; three startup and stability rules.
- Phase 4 (partial): Windows health from event logs: crashes, freezes, blue screens, service and driver
  failures, disk and hardware errors, failed updates, pending restart (Diagnostic Center).
- Phase 4 (partial): Storage page and drive types: on-demand scan with categories, safety levels and a
  deletion preview (nothing deleted); hard-disk and reclaimable-space rules (docs/storage.md).
- Local log file (JSON lines, rotated, no personal data) with collection timings, window transitions, storage
  scans, slow-sample and slow-analysis warnings, and panics.
- Idle targets met in docs/benchmarks.md (0.22% CPU, 122 MB private with Dashboard maximized).
- Phase 3 (partial): rule engine including WSL memory, single-program CPU and
  historical baselines (docs/rules.md), confidence, health score, diagnostics page.

## Not done yet
- Phase 1-3 remainder: battery and power plan collectors; GPU; ESLint; generated TS types;
  ARCHITECTURE.md and a Windows API document.
- Verify the WSL rule on a machine actually running WSL.
- Per-process resource history, GPU and network per process.
- "Potentially unnecessary" classification (needs usage history).
- Performance history page.
- Settings still lacking: scan frequency, privacy controls (clear history), AI options, app resource limits.
- Adaptive sampling (slower when the window is hidden).
- Phase 4: Docker/WSL/dev environment (beyond cache and virtual disk sizes), driver inventory and versions, SFC/DISM health.
  Boot duration needs administrator rights.
- Verify the blue screen, service, driver, disk and hardware event paths on a machine that has such events.
- Startup impact per program (only current memory is shown).
- Phase 5: remediation framework (typed handlers, dry-run, elevation, rollback, before/after verification).
- Phase 6: optional AI assistant. Phase 7: installer, updater, security review.
- More component tests, end-to-end tests.
- Dashboard chart redraws about 180 points every 10 s; refetching history less often would cut the remaining
  WebView cost (docs/benchmarks.md, 2026-12-11).
- Two unexplained high minimized CPU readings (1.37 %, 0.41 %); not reproduced by stress testing or five later
  runs. Minimize detection is now self-correcting. Watch benchmark results for a recurrence.
- First analysis after launch takes about 5.5 s (log: startup report 4.1 s, mostly signature checks, then event
  logs 1.5 s, one after the other); Diagnostic Center waits that long. Collect both in the background at launch,
  in parallel.
- Benchmarks still missing: Process Explorer open, battery, startup time, multi-hour runs.

## Known limitations
See CLAUDE.md ("Known limitations").
