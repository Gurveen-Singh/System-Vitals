# Diagnostic rules

All thresholds named below are configurable in Settings. "Sustained" means breached in at least the configured share
(default 80 %) of samples in the analysis window (default 5 min, minimum 12 samples).

| ID | Fires when | Severity |
|---|---|---|
| `MEM-PRESSURE-001` | Available memory sustained below limit. With sustained paging **and** a busy disk it is reported as insufficient RAM | High if correlated, else Moderate |
| `CPU-SUSTAINED-001` | Total CPU sustained above limit | Moderate |
| `CPU-THERMAL-001` | As above plus reduced clock and high temperature (needs a temperature sensor; none is read yet) | High |
| `DISK-LATENCY-001` | Latency or queue sustained high **without** memory pressure | Moderate |
| `STOR-LOWSPACE-001` | System drive free space below limit | High under 5 %, else Moderate |
| `MEM-GROWTH-*` | A program's combined memory rises almost linearly (R² > 0.9) for at least 5 min, over the whole session | Moderate |
| `WSL-MEMORY-001` | `vmmem` / `vmmemWSL` sustained above its share of physical memory (default 25 %) | Moderate under memory pressure, else Low |
| `PROC-CPU-*` | One program sustained above its CPU share (default 25 %) while the whole processor is not saturated | Moderate; Low if usual for that program |
| `BASE-CPU-001`, `BASE-MEM-001`, `BASE-DISK-001` | Sustained departure from this machine's history, in an area no other finding covers | Low |
| `STARTUP-SIGNIN-001` | Median of the last 5 measured sign-ins (at least 3) above the limit (default 30 s) | Moderate |
| `STARTUP-MANY-001` | Enabled non-Microsoft programs started at sign-in or start-up (services excluded) reach the limit (default 8) | Low; Moderate at twice the limit |
| `STAB-SHUTDOWN-001` | Any unexpected shutdown (Kernel-Power 41) in the last 30 days | Low; Moderate from 3 |

The startup and stability rules use a report collected at most 10 minutes earlier (`startup_collect.rs`), not the
sample window.

## Startup data (`startup_collect.rs`)
- Sources: Run keys (user, machine, 32-bit machine), Startup folders (user, all users), scheduled tasks with a
  sign-in or start-up trigger, and automatic services.
- On/off state comes from Task Manager's `StartupApproved` values: an odd first byte means off, no entry means on.
  This is undocumented; it was checked on this machine against which items Windows actually launched.
- Sign-in time is from User Profile Service event 1 (sign-in received) to the first Shell-Core 9705 event (Windows
  starts the Run-key programs). It excludes time spent typing a password, and ends before the programs themselves
  finish starting. Pairs longer than 10 minutes are discarded.
- Boot duration (power-on to sign-in screen) is not reported: the Diagnostics-Performance log requires administrator
  rights.
- "Microsoft" means a trusted signature whose publisher starts with "Microsoft", or, for a task without a readable
  file, a task stored in the `\Microsoft\` folder.

## Baseline (`baseline.rs`)
- Built from saved samples older than one hour, at startup and hourly. Needs 240 samples (about 2 hours of use);
  a program's own usage needs 60.
- Limit = median + max(3 × 1.4826 × MAD, floor). Floors: CPU 20 points, memory 15 points, disk latency 15 ms.
- A deviation is not a diagnosis: it says "different from usual", so it is only ever Low.

## Known weaknesses
- A problem present for most of the retained history becomes part of the baseline.
- Only the busiest and largest processes are recorded per sample, so a program's "usual" CPU is biased upwards.
- The `vmmem` rule is tested with synthetic data only; whether Windows reports that process's memory to an
  unprivileged app has not been verified on a machine running WSL.
- Memory pressure and WSL memory can both count against the Memory score.
- Program rules identify processes by file name.
