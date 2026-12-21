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
| `STARTUP-HEAVY-001` | An enabled non-Microsoft program that starts automatically (services excluded) uses at least 500 MB now, or has averaged at least 5 % of the processor since it started (after 10 minutes of running) | Low |
| `STAB-SHUTDOWN-001` | Any unexpected shutdown (Kernel-Power 41) in the last 30 days | Low; Moderate from 3 |
| `STOR-HDD-001` | The system drive is a hard disk (see docs/storage.md) | Low; Moderate with measured disk strain |
| `STOR-RECLAIM-001` | A storage scan found at least 5 GB reclaimable (1 GB when space is low) | Low; Moderate when space is low |
| `POWER-LIMITED-001` | Plugged in, and battery saver, the Power saver plan or the "Best power efficiency" power mode is on, sustained over the analysis window | Moderate when the CPU is busy or its clock is low; Low otherwise |
| `BATTERY-WEAR-001` | The battery's full-charge capacity is below 70 % of its design capacity (read hourly) | Low under 50 %, else Informational (wear affects battery life, not speed) |
| `DEV-*` | WSL, Docker and development-process rules: see docs/developer.md | Low |
| `HEALTH-CRASH-*` | One program crashed or froze at least 3 times in 30 days (configurable) | Moderate; High at 3 times the limit |
| `HEALTH-BSOD-001` | Any blue screen (WER-SystemErrorReporting 1001) | High |
| `HEALTH-SERVICE-001` | A service failed to start or stopped unexpectedly at least twice | Low; Moderate from 10 events |
| `HEALTH-DRIVER-001` | A driver failed to load (Kernel-PnP 219) | Low |
| `HEALTH-DISK-001` | Disk errors (disk 7, 51, 153) or file system damage (Ntfs 55, warning or worse) | High for bad blocks or damage, else Moderate |
| `HEALTH-HARDWARE-001` | WHEA hardware error reports (warning or worse) | Moderate |
| `HEALTH-UPDATE-001` | A Windows update failed and has not installed since (same title) | Moderate |
| `HEALTH-RESTART-001` | Windows Update or component servicing reports a pending restart | Low |

The startup, stability and event-log rules use reports collected at most 10 minutes earlier (`startup_collect.rs`,
`health_collect.rs`), not the sample window.

## Power data (`power_collect.rs`)
- Source, charge and battery saver: `GetSystemPowerStatus`, every sample.
- Plan: `PowerGetActiveScheme`, every sample; the four built-in plans by GUID, anything else is "other".
- Power mode (the Settings slider): `ActiveOverlayAcPowerScheme` / `ActiveOverlayDcPowerScheme` under
  `HKLM\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes`, for the current source. Three GUIDs are known;
  others are "other" and never trigger the rule.
- Battery capacity: `IOCTL_BATTERY_QUERY_INFORMATION` on the battery device, at start and hourly. Checked on this
  machine against `powercfg /batteryreport` (same design and full-charge figures). Some batteries report relative
  units instead of mWh; the percentage is still right.
- Samples saved before power was collected have no power data and never trigger the rule.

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

## Event logs (`health_collect.rs`)
- Application and System logs, last 30 days, at most 500 events per source. All were readable without
  administrator rights on the development machine.
- Microsoft Store app updates (titled with a 12-character product ID starting with 9) are shown but never counted:
  the Store retries them, and on the development machine all five failures were "app was open" (0x80073d02).
- A failed update counts as resolved if an update with exactly the same title later installed.
- Pending restart uses only the Windows Update `RebootRequired` and servicing `RebootPending` keys.
  `PendingFileRenameOperations` is ignored: installers often leave it set (it was set on the development machine
  with nothing pending).
- Event text is written by other programs. It is displayed as text and never interpreted.
- Only the crash and Store-update paths have been seen on a real machine. Blue screen, service, driver, disk,
  hardware and Windows update failure handling is tested with synthetic events; field positions follow the event
  definitions but have not been observed here.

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
