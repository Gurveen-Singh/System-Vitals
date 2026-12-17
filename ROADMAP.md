# Roadmap and progress log

## Done (verified: 130 Rust tests, 38 frontend tests, opt-in live CPU load test, clippy -D warnings, tsc, vite build)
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
- Phase 5 (partial): clean-up of old temporary files with preview, approval, holding folder, restore, approved
  deletion and a record (docs/remediation.md). Settings has Analyze Only / Guided.
- Phase 5 (partial): turning one of the signed-in user's startup programs off and on again, through Task
  Manager's own switch, with review, approval, a saved earlier state and a record (docs/remediation.md).
- Peak memory cut from 141-145 MB to 109 MB by running WebView2 with `--disable-gpu` (docs/benchmarks.md).
- Log warning when the page calls the backend while the window is minimized (callwatch.rs), so a recurrence
  of the unexplained minimized-CPU readings names its cause.
- Fixed the test-process crash: releasing COM unloaded `urlmon.dll` after a shortcut was read (3 of 30 runs of a
  reproduction before, 0 of 60 after).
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
- Phase 5 remainder: more fixes (browser and developer caches; startup items for all users, tasks and services
  need elevation), administrator elevation, before/after performance comparison.
- Turning a startup item off has only been run against a throwaway registry key, never on a real item: both of
  this machine's own items (Discord, Docker Desktop) are already off. Its first real use is the owner's.
- First real clean-up on the owner's machine has not been run (it needs their approval).
- Phase 6: optional AI assistant. Phase 7: installer, updater, security review.
- More component tests, end-to-end tests.
- Dashboard chart redraws about 180 points every 10 s; refetching history less often would cut the remaining
  WebView cost (docs/benchmarks.md, 2026-12-11).
- Window state at launch: page stuck paused while shown, 4 of about 9 launches of one build, cause unknown;
  0 of 38 launches since (22 with diagnostics only, 16 with the fail-safe changes). Fail-safes now guarantee
  recovery on user input; watch the log for "window minimized" right after start.
- Unexplained high minimized CPU readings (1.37 %, 0.41 % earlier; one 10 s slice of 1.82 % in 30 minutes of
  soak on 2026-12-17, all in WebView2 processes with no backend calls). Not reproduced on demand. The app now logs
  page calls made while minimized (a recurrence from the page would name the command) and
  `scripts/soak-minimized.ps1` repeats the check. Suspected outside trigger (e.g. taskbar preview) is not proven.
- Memory: 109 MB peak with `--disable-gpu`, against a 150 MB target. CPU with software drawing was measured only
  at this machine's screen size; a high-resolution or multi-monitor display may cost more.
- Benchmarks still missing: Process Explorer open, battery, startup time, multi-hour runs.

## Known limitations
See CLAUDE.md ("Known limitations").
