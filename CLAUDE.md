# System Vitals — development notes

Windows performance diagnostics app: Tauri 2 + Rust backend, React 19 + TypeScript (strict) + Tailwind 4 frontend.
Default mode is **Analyze Only**. The only code that changes the system is `remediation/` (docs/remediation.md).

## Commands
- `npm run tauri dev` — run the app (needs Rust + MSVC Build Tools + WebView2).
- `cd src-tauri && cargo test --lib` — Rust tests (engine rules, store, live collector smoke test).
- `cd src-tauri && cargo clippy --all-targets -- -D warnings` and `cargo fmt`.
- `cd src-tauri && cargo test --test live_cpu_load -- --ignored --nocapture` — real CPU load test (saturates all cores ~20-35 s).
- `npm test` — frontend tests (Vitest).
- `cd src-tauri && cargo test --release --lib startup_report -- --ignored --nocapture` — what this machine starts automatically.
- `cd src-tauri && cargo test --lib health_report -- --ignored --nocapture` — this machine's Windows health events.
- `cd src-tauri && cargo test --release --lib storage_report -- --ignored --nocapture` — scan this machine's storage (about 30 s).
- `cd src-tauri && cargo test --lib dev_report -- --ignored --nocapture` — this machine's WSL, Docker and dev processes.
- `powershell -File scripts\crash-count.ps1 -Exe <test exe>` — count real crashes of the test executable.
- `cd src-tauri && cargo test --lib classification_report -- --ignored --nocapture` — classify this machine's processes.
- `npx tsc --noEmit` and `npm run build` — frontend checks.
- On this machine `cargo` is at `%USERPROFILE%\.cargo\bin`; add it to PATH in PowerShell (Git Bash does not pick it up).

## Layout
- `src-tauri/src/model.rs` — shared contracts. **`src/api/types.ts` mirrors it by hand; change both together.**
- `collector.rs` — sysinfo + PDH counters. Unavailable data is `Reading::Unsupported/Unavailable`, never invented.
- `engine.rs` — deterministic rules, thresholds, health score. Pure functions over `&[Sample]`; test with synthetic windows.
- `process_rules.rs` (WSL, busy program, baseline deviation), `baseline.rs` (median/MAD of saved history). Rule list: docs/rules.md; keep it current.
- `startup.rs` (startup data and rules, pure) and `startup_collect.rs` (registry, Startup folders, Task Scheduler COM, services, event logs). `eventlog.rs` reads event IDs, times and data fields (untrusted text: display only).
- `health.rs` (event-log rules, pure) and `health_collect.rs` (queries, field mapping, pending restart).
- `drives.rs` (volume to disk: SSD/HDD, bus, model), `storage.rs` (categories, safety, rules, pure), `storage_scan.rs` (background scan job; read-only). See docs/storage.md.
- `signature.rs` (Authenticode + catalog, offline, cached), `ownership.rs` (services, windows), `classify.rs` (see docs/process-classification.md).
- `src/processTree.ts` — parent/child tree; guards against reused parent PIDs.
- `settings.rs` — validated JSON settings (`settings.json` in app data); an invalid file is never overwritten silently.
- `report_cache.rs` — slow reports (startup, event logs): collected at launch in parallel, refreshed in the background after 10 min, never collected twice at once.
- `docker.rs` (read-only Engine API client over the named pipe, 5 s timeout), `devenv_collect.rs` (WSL registry, .wslconfig, virtual disks, dev processes, listening ports), `devenv.rs` (rules). See docs/developer.md.
- `winreg.rs` — shared read-only registry helpers.
- `remediation/` — `mod.rs` (engine and approval rules), `files.rs` (finding and moving, handle-based), `journal.rs`
  (operations.db), `startup_items.rs` (turn a user's startup program off/on through Task Manager's StartupApproved
  switch; tests use a throwaway `HKCU\Software\sv-test-*` key, never the real keys), `tests.rs` (safety tests).
  `com.rs` — COM apartment kept alive.
- `callwatch.rs` — logs (command name and count only) page calls made while minimized.
- `tauri.conf.json` runs WebView2 with `--disable-gpu` (saves about 27 MB; docs/benchmarks.md). The option replaces
  Tauri's default browser arguments, so the config repeats `--disable-features=...`; keep both.
- `logging.rs` — JSON-lines log file in the app's local log folder (`%LOCALAPPDATA%\dev.systemvitals.app\logs`), 1 MB x 4 files, panic hook.
- `store.rs` — SQLite (JSON payload per sample, retention from settings, default 7 days). `lib.rs` — state, sampler thread (interval from settings, default 5 s), Tauri commands.

## Rules to preserve
- Rules need a sustained window (`min_samples`, `sustained_fraction`); never decide from one snapshot.
- Diagnose only the current run's latest gap-free session (`engine::latest_session`); saved samples are for charts.
- Saturation rules judge only `engine::recent` (the analysis window); only memory growth uses the whole session.
- Offer a setting only if some rule actually reads it.
- UI polling must go through React Query `refetchInterval`, which `src/visibility.ts` pauses while minimized; plain timers would keep running.
  The window state comes from `sync_window_state` in lib.rs (every window event, sampler tick and page request,
  changes only). It errs toward "shown": unreadable state counts as shown, and user input resumes a paused page.
  `scripts/minimize-stress.ps1` and `scripts/launch-state.ps1` check it against Windows.
- Windows API out-parameters: never pass `None` for a pointer the API documents as required (e.g. DeviceIoControl's
  bytes-returned without OVERLAPPED).
- Chart callbacks (tick and tooltip formatters) run for every point on every redraw: keep them cheap, never
  construct `Intl` formatters or call `toLocale*String` inside them.
- After changing UI data flow or sampling, rerun `scripts/benchmark.ps1 -Maximize` and update docs/benchmarks.md.
- Missing sensors must not lower the score (category score `None`, weights renormalize).
- Memory pressure uses available memory + paging, not "used %" (cache is reclaimable).
- Same-named processes are aggregated before per-app analysis (Chrome, Code).
- The sampler thread alone owns its `Collector`; UI queries use `ProcessMonitor`, so they cannot skew samples.
- Storage code measures only. Personal files, virtual disks and system files are `Safety::Never`.
- **Owner's requirement: nothing is moved or deleted without approval of that specific action.** No automatic
  purge or unattended mode. Temporary files must be 15 days old by both creation and modification.
- Every fix goes through `remediation/`: preview, approval, execute, record, undo. Check the mode in the backend.
  Its tests use throwaway folders only; never run a clean-up on the real temp folder to test.
- Anything that uses COM or shell APIs must call `com::keep_apartment_alive()` first: tearing the apartment
  down unloaded `urlmon.dll` while in use and crashed the process.
- Log messages carry counts, durations and states only: never file paths, user or machine names, window titles
  or event text. This app logs Info and above; other crates Warn and above.
- `analyze_now` must never wait for a slow collection: it uses ready reports and sets `checks_pending` otherwise.
- No arbitrary shell execution; future fixes must be typed, allowlisted handlers (see ROADMAP.md).

## Known limitations
- CPU temperature is always `Unsupported` (no reliable unprivileged source yet).
- "Pages Input/sec" is used as the hard-fault proxy; it also counts file-backed reads, so it can overstate paging.
- Boot duration is not available without administrator rights; sign-in time is measured instead.
- Docker data needs Docker Desktop running. The AI assistant is not implemented yet.
