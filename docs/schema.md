# Database schema (schema_version 1)

`vitals.db` in the app data directory, WAL mode.

- `schema_version(version INTEGER)`
- `samples(ts_ms INTEGER PRIMARY KEY, payload TEXT)` — JSON-serialized `Sample`; one row per 30 s; rows older than the retention setting (default 7 days) are pruned at startup and hourly.

Saved samples are used for history charts only; diagnostics read samples from the current run.

Since 2026-12-17 a sample also carries `gpuPercent` and `gpuDedicatedBytes` (`unavailable` in older rows) and `power` (source, charge, battery saver, plan, mode); older rows have none.
JSON payloads keep the schema stable while metrics evolve; unreadable rows are skipped on load.
