# System Vitals — development notes

Windows performance diagnostics app: Tauri 2 + Rust backend, React 19 + TypeScript (strict) + Tailwind 4 frontend.
Default mode is **Analyze Only**: this codebase currently contains no code that modifies the system.

## Commands
- `npm run tauri dev` — run the app (needs Rust + MSVC Build Tools + WebView2).
- `cd src-tauri && cargo test --lib` — Rust tests (engine rules, store, live collector smoke test).
- `cd src-tauri && cargo clippy --all-targets -- -D warnings` and `cargo fmt`.
- `cd src-tauri && cargo test --test live_cpu_load -- --ignored --nocapture` — real CPU load test (saturates all cores ~20-35 s).
- `npx tsc --noEmit` and `npm run build` — frontend checks.
- On this machine `cargo` is at `%USERPROFILE%\.cargo\bin`; add it to PATH in PowerShell (Git Bash does not pick it up).

## Layout
- `src-tauri/src/model.rs` — shared contracts. **`src/api/types.ts` mirrors it by hand; change both together.**
- `collector.rs` — sysinfo + PDH counters. Unavailable data is `Reading::Unsupported/Unavailable`, never invented.
- `engine.rs` — deterministic rules, thresholds, health score. Pure functions over `&[Sample]`; test with synthetic windows.
- `store.rs` — SQLite (JSON payload per sample, 7-day retention). `lib.rs` — state, sampler thread (5 s), Tauri commands.

## Rules to preserve
- Rules need a sustained window (`min_samples`, `sustained_fraction`); never decide from one snapshot.
- Diagnose only the current run's latest gap-free session (`engine::latest_session`); saved samples are for charts.
- Missing sensors must not lower the score (category score `None`, weights renormalize).
- Memory pressure uses available memory + paging, not "used %" (cache is reclaimable).
- Same-named processes are aggregated before per-app analysis (Chrome, Code).
- No arbitrary shell execution; future fixes must be typed, allowlisted handlers (see ROADMAP.md).

## Known limitations
- The sampler and `list_processes` share one `Collector`, so an open Process Explorer shortens the sampler's CPU measurement interval and can skew CPU readings.
- CPU temperature is always `Unsupported` (no reliable unprivileged source yet).
- "Pages Input/sec" is used as the hard-fault proxy; it also counts file-backed reads, so it can overstate paging.
- Startup, event log, storage analyzer, Docker/WSL, remediation, AI assistant are not implemented yet.
