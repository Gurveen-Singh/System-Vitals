# Roadmap and progress log

## Done (verified: 43 Rust tests, 16 frontend tests, opt-in live CPU load test, clippy -D warnings, tsc, vite build)
- Phase 1: Tauri/React foundation, shared model, real collectors (sysinfo + PDH), dashboard.
- Phase 2 (partial): 5 s sampler, ring buffer, SQLite persistence with retention, read-only process explorer.
- Process explorer: parent/child tree, signatures, service mapping, classification with reasons.
- Idle targets met in docs/benchmarks.md (0.22% CPU, 122 MB private with Dashboard maximized).
- Phase 3 (partial): rule engine (6 rule families), confidence, health score, diagnostics page.

## Not done yet
- Per-process resource history, GPU and network per process.
- "Potentially unnecessary" classification (needs usage history).
- Performance history page.
- Settings still lacking: scan frequency, privacy controls (clear history), AI options, app resource limits.
- Adaptive sampling (slower when the window is hidden).
- Phase 4: startup/boot, event logs, storage analyzer, drivers, Docker/WSL/dev environment.
- Phase 5: remediation framework (typed handlers, dry-run, elevation, rollback, before/after verification).
- Phase 6: optional AI assistant. Phase 7: installer, updater, security review.
- Component tests beyond Process Explorer, end-to-end tests, ESLint.
- Benchmarks still missing: Process Explorer open, battery, startup time, multi-hour runs.

## Known limitations
See CLAUDE.md ("Known limitations").
