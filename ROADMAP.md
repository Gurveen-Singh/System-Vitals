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
- ESLint with React hook rules (`npm run lint`, clean). Frontend types generated from the Rust model by ts-rs
  (63 types); before switching, all 45 hand-written types were checked against them and matched.
- ARCHITECTURE.md (with the Windows interfaces used), SECURITY.md, CONTRIBUTING.md. The page's permissions were
  narrowed to listening for events (the unused opener plugin removed); a release check confirmed plugin calls
  are refused and the app's own commands still work.
- Power: source, charge, battery saver, plan and Windows power mode every sample; battery capacity hourly; rules
  `POWER-LIMITED-001` and `BATTERY-WEAR-001`; shown on the Dashboard. On this machine both apply: power mode
  "Best power efficiency" while plugged in, and the battery at 48 % of design capacity (matches powercfg).
- GPU: busiest engine (as Task Manager computes it) and dedicated memory, from the GPU Engine and GPU Adapter
  Memory counters, every sample (all counters together take about 3.5 ms per read). Shown on the Dashboard; no rule
  reads it yet.
- History page: saved samples condensed on the backend to 240 buckets (average and peak); a full week of
  20,160 samples takes 163 ms (synthetic data, release build).
- Settings: clear saved history, with a confirmation naming the number of samples (checked again in the backend).
- Startup page: each running startup program's memory, CPU time, average processor share and start time; rule
  `STARTUP-HEAVY-001` names heavy third-party ones and points to turning them off. Services running as SYSTEM
  cannot be measured without administrator rights and say so.
- Assistant: copy-to-chat, own API key (Anthropic, OpenAI) and local model (Ollama); redacted summary previewed
  before use; keys in Credential Manager. Not yet tried against the live APIs or a running Ollama.
- Installers: NSIS and MSI from `npm run bundle`, per-machine into Program Files, helper included once (checked in
  the MSI file table and the NSIS script; not yet installed on a test machine). Not signed.
- Administrator helper (docs/elevation-plan.md): one allowlisted action per Windows prompt, answers over a checked
  named pipe. Start-up timing read through it (manual test with a real prompt: 85 start-ups read); all-users
  startup items turned off and on through it (tested against throwaway keys only).
- Clean-up of browser (Chrome, Edge, Brave, Firefox) and package (npm, pip, Yarn) caches, approved with the
  owner's three choices: no age limit while the program is closed, the two-step holding flow, that scope.
- Before/after for startup changes: measurements saved when a program is turned off, compared on Activity after the
  next sign-in. Plan for cache clean-up written (docs/cache-cleanup-plan.md), awaiting the owner's decisions.
- Fixed the test-process crash: releasing COM unloaded `urlmon.dll` after a shortcut was read (3 of 30 runs of a
  reproduction before, 0 of 60 after).
- Idle targets met in docs/benchmarks.md (0.22% CPU, 122 MB private with Dashboard maximized).
- Phase 3 (partial): rule engine including WSL memory, single-program CPU and
  historical baselines (docs/rules.md), confidence, health score, diagnostics page.

## Plan (from 2026-12-17), executed in order
1. ESLint configured and passing (`npm run lint`).
2. Check that `src/api/types.ts` matches the Rust model.
3. ARCHITECTURE.md, SECURITY.md, CONTRIBUTING.md.
4. Battery and power plan collectors, and a rule.
5. GPU utilization from Windows' GPU Engine counters.
6. Performance history page.
7. Settings: clear saved history.
8. Startup impact per program.
9. Browser and developer cache clean-up (plan first; owner approves before building).
10. Before/after performance comparison for fixes.
11. Administrator elevation helper (design first; owner approves before building).
12. Installer; code signing needs the owner's certificate.
13. Optional AI assistant (owner decides key, privacy and data shown before building).

## Not done yet
- Verify the WSL rule on a machine actually running WSL.
- Per-process resource history, GPU and network per process.
- "Potentially unnecessary" classification (needs usage history).
- Settings still lacking: scan frequency, AI options, app resource limits.
- Adaptive sampling (slower when the window is hidden).
- Phase 4: driver inventory and versions, SFC/DISM health.
- Verify the Docker path against a running Docker Desktop (tested only against a fake engine).
  Boot duration needs administrator rights.
- Verify the blue screen, service, driver, disk and hardware event paths on a machine that has such events.
- Startup impact in the first minutes after sign-in (Task Manager's figure) needs a log that requires
  administrator rights; the Startup page shows each program's cost since it started instead.
- Phase 5 remainder: more fixes (scheduled tasks and services; C:\Windows\Temp and the Windows Update cache through
  the helper, each with its own plan), before/after performance comparison.
- Turning a startup item off has only been run against a throwaway registry key, never on a real item: both of
  this machine's own items (Discord, Docker Desktop) are already off. Its first real use is the owner's.
- First real clean-up on the owner's machine has not been run (it needs their approval).
- Phase 6 remainder: streamed replies; first real use against each provider. Phase 7: updater, code signing, security
  review.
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
