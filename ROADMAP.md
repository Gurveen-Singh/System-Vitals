# Roadmap and progress log

## Done (verified: 102 Rust tests, 29 frontend tests, opt-in live CPU load test, clippy -D warnings, tsc, vite build)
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
- Phase 4 (partial): Developer page: WSL distributions, virtual disks and memory limit; Docker state, containers
  and space via the engine API; development servers, build daemons, databases and left-behind processes;
  six rules (docs/developer.md).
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
- Phase 4: driver inventory and versions, SFC/DISM health.
- Verify the Docker path against a running Docker Desktop (tested only against a fake engine).
  Boot duration needs administrator rights.
- Verify the blue screen, service, driver, disk and hardware event paths on a machine that has such events.
- Startup impact per program (only current memory is shown).
- Phase 5: remediation framework (typed handlers, dry-run, elevation, rollback, before/after verification).
- Phase 6: optional AI assistant. Phase 7: installer, updater, security review.
- More component tests, end-to-end tests.
- Dashboard chart redraws about 180 points every 10 s; refetching history less often would cut the remaining
  WebView cost (docs/benchmarks.md, 2026-12-11).
- Window state at launch: page stuck paused while shown, 4 of about 9 launches of one build, cause unknown;
  0 of 38 launches since (22 with diagnostics only, 16 with the fail-safe changes). Fail-safes now guarantee
  recovery on user input; watch the log for "window minimized" right after start.
- Rust test process crashed 4 times on 11 Dec (Windows records: 3 in `urlmon.dll_unloaded`, 1 in `ntdll.dll`,
  all 0xC0000005), the last two with the same binary that then ran 240+ times without a crash. Trigger unknown and
  apparently environmental; the app itself has no crash records. Needs a crash dump (Windows only saves them with
  admin-set LocalDumps keys). `scripts/crash-count.ps1` counts real crashes separately from test failures.
  Fixed along the way: DeviceIoControl called without its required returned-bytes pointer (drives.rs), and a
  flaky Docker pipe test that read the request with a single read.
- Two unexplained high minimized CPU readings (1.37 %, 0.41 %); not reproduced by stress testing or five later
  runs. Minimize detection is now self-correcting. Watch benchmark results for a recurrence.
- Peak memory with the window shown: 133 MB after loading pages on demand (141 MB just before; 146 MB on 11 Dec)
  against a 150 MB target. Most is WebView2 itself (GPU process 37 MB); disabling GPU acceleration is untested and
  could raise CPU.
- Benchmarks still missing: Process Explorer open, battery, startup time, multi-hour runs.

## Known limitations
See CLAUDE.md ("Known limitations").
