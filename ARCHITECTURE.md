# Architecture

System Vitals is a Tauri 2 desktop app: a Rust process that measures, diagnoses and (with approval) fixes, and a
React page in WebView2 that only displays and asks. All logic that decides anything lives in Rust.

```
 WebView2 page (React, TypeScript)                Rust process (Tauri)
 ┌──────────────────────────────┐   invoke    ┌──────────────────────────────────────────────┐
 │ pages/  Dashboard, Diagnostic │ ──────────► │ lib.rs  commands (typed, validated)          │
 │ Center, Processes, Startup,   │             │   │                                          │
 │ Storage, Developer, Activity, │ ◄────────── │   ├─ ring buffer ◄── sampler thread           │
 │ Settings                      │  event      │   │                   └─ Collector (PDH,      │
 │ React Query polling, paused   │ "window-    │   │                      sysinfo) ─► store.rs │
 │ while minimized               │  shown"     │   ├─ engine.rs + rules  (pure functions)      │
 └──────────────────────────────┘             │   ├─ ReportCache: startup, event logs, dev    │
                                              │   ├─ storage_scan (on demand, own thread)     │
                                              │   └─ remediation/ (approval, journal, undo)   │
                                              └──────────────────────────────────────────────┘
```

## Processes and threads
- **App process (Rust).** Owns all data. Threads: Tauri's main/UI thread; `sampler` (one sample every 5 s by
  default); short-lived report threads (`startup-report`, `event-log-report`, `developer-report`), started at launch
  and when a report is older than its maximum age; a storage-scan thread when the user asks for a scan; Tauri's
  async pool for commands marked `async`.
- **Administrator helper** (`system-vitals-admin.exe`, `src/bin/`, `admin.rs`), started through the Windows prompt
  for one approved action at a time, then exits (SECURITY.md).
- **WebView2 processes.** Browser, renderer (the page), GPU (software drawing, `--disable-gpu`), network, storage
  and crash handler. Most of the app's memory is here (docs/benchmarks.md).

## Data flow
1. **Sampling.** `collector.rs` reads system counters (PDH) and processes (sysinfo) on the sampler thread, which alone
   owns its `Collector`, so page requests cannot skew CPU deltas. Each sample goes into a ring buffer (720 samples);
   every 30 s one is saved to SQLite (`store.rs`). Unavailable sensors are `Reading::Unsupported/Unavailable`.
2. **Diagnosis.** `analyze_now` takes the current run's latest gap-free session (`engine::latest_session`), the
   analysis window (`engine::recent`), the hourly baseline (`baseline.rs`) and whichever slow reports are ready,
   and runs the rules (`engine.rs`, `process_rules.rs`, `startup.rs`, `health.rs`, `storage.rs`, `devenv.rs`).
   Rules are pure functions over data, tested with synthetic inputs. It never waits for a slow collection; it sets
   `checksPending` instead.
3. **Slow reports.** Startup items (registry, Startup folders, Task Scheduler, services), event logs and the
   developer environment take seconds to collect. `report_cache.rs` collects each at launch in parallel, serves the
   last result, refreshes it in the background when old, and never collects the same report twice at once.
4. **Display.** The page polls through React Query `refetchInterval`. WebView2 reports the page as visible even when
   minimized, so the backend reads the real window state (`sync_window_state`) on every window event, sampler tick
   and page request, and tells the page; polling pauses while minimized. `callwatch.rs` logs any page call made
   while minimized.
5. **Assistant (optional).** `assistant.rs` builds a redacted summary of the current report, shown to the owner
   first; questions about it go from the backend to the chosen provider (or are copied by the owner into their own
   chat app). It has no tools.
6. **Changes.** Only `remediation/` changes the system: preview, approval, execute, record, undo
   (docs/remediation.md). The mode (Analyze Only or Guided) is checked in the backend on every change.

## Data on disk
| What | Where | Kept |
|---|---|---|
| Samples (`vitals.db`, SQLite, JSON per sample) | `%APPDATA%\dev.systemvitals.app` | retention setting, default 7 days |
| Settings (`settings.json`, validated) | `%APPDATA%\dev.systemvitals.app` | until changed |
| Record of changes (`operations.db`) and held files (`holding\`) | `%LOCALAPPDATA%\dev.systemvitals.app` | until the user deletes them |
| Log (JSON lines, 1 MB x 4 files) | `%LOCALAPPDATA%\dev.systemvitals.app\logs` | rotated |
| WebView2 profile | `%LOCALAPPDATA%\dev.systemvitals.app\EBWebView` | managed by WebView2 |

Schema: docs/schema.md.

## Contracts between Rust and TypeScript
Every type sent to the page is a Rust type with `Serialize` (camelCase). ts-rs generates its TypeScript into
`src/api/generated/` when `cargo test` runs; `src/api/types.ts` re-exports it. A change to a Rust type that the
page does not handle fails `npx tsc --noEmit`.

## Windows interfaces used (all unprivileged)
PDH counters; sysinfo; registry (read-only helpers in `winreg.rs`; the only writer is
`remediation/startup_items.rs`); Task Scheduler and shell links through COM (`com.rs` keeps the apartment alive);
service control manager (query only); event logs (`EvtQuery`); Authenticode and catalog signature checks (offline);
`IOCTL_STORAGE_QUERY_PROPERTY` for drive types; `GetExtendedTcpTable` for listening ports; Docker's Engine API over
its named pipe (GET only, 5 s timeout); file system for the storage scan (read-only) and the temp clean-up
(handle-based rename into the holding folder).

## Key decisions
- **Deterministic rules, not a model.** Every finding has evidence, confidence and alternatives; thresholds are
  settings. Rules need a sustained window, never one snapshot (docs/rules.md, docs/scoring.md).
- **Missing data lowers nothing.** A category without data has no score; weights renormalize.
- **Measure, don't assume.** Performance claims come from `scripts/benchmark.ps1` and are recorded in
  docs/benchmarks.md with their limits.
- **Nothing changes without approval of that specific action**, and every change can be undone or is a separately
  approved deletion. No shell commands, no unattended mode.
