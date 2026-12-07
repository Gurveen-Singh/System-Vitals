# Roadmap and progress log

## Done (verified: 18 Rust tests, opt-in live CPU load test, clippy -D warnings, tsc, vite build)
- Phase 1: Tauri/React foundation, shared model, real collectors (sysinfo + PDH), dashboard.
- Phase 2 (partial): 5 s sampler, ring buffer, SQLite persistence with retention, read-only process explorer.
- Phase 3 (partial): rule engine (6 rule families), confidence, health score, diagnostics page.

## Not done yet
- Process tree, signatures/classification, service mapping, per-process history.
- Settings (thresholds, intervals), performance history page.
- Phase 4: startup/boot, event logs, storage analyzer, drivers, Docker/WSL/dev environment.
- Phase 5: remediation framework (typed handlers, dry-run, elevation, rollback, before/after verification).
- Phase 6: optional AI assistant. Phase 7: installer, updater, security review.
- Frontend component tests, end-to-end tests.
- Benchmarks: idle CPU/RAM targets (<1% / <150 MB) are **not yet measured**.

## Known limitations
See CLAUDE.md ("Known limitations").
