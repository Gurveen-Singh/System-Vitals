# System Vitals

A Windows desktop tool that explains *why* a PC is slow. It samples real system metrics, applies deterministic
rules over a sustained time window, and reports findings with evidence, confidence, alternative explanations
and recommended actions. It starts in **Analyze Only** mode and changes nothing until you switch to Guided mode and
approve a specific action.

Status: early vertical slice (monitoring + root-cause engine). See [ROADMAP.md](ROADMAP.md).

## Prerequisites
Node 20+, Rust (stable, MSVC), Visual Studio Build Tools ("Desktop development with C++"), WebView2 runtime.

## Install
`npm run bundle` builds `System Vitals_<version>_x64-setup.exe` (NSIS) and an `.msi` in
`src-tauri/target/release/bundle/`. Both install for all users into Program Files (administrator permission is
needed to install). They are not code-signed yet, so Windows shows "unknown publisher".

## Develop
```
npm install
npm run tauri dev
```
Checks: `cargo test --lib`, `cargo clippy --all-targets -- -D warnings` (in `src-tauri`), `npx tsc --noEmit`.

## What it does today
- Live CPU, memory, disk activity/latency, paging, clock speed, GPU use and free space (PDH counters + sysinfo).
- History page: CPU (average and peak), memory, disk and GPU over the last hour, day or week, from saved samples.
- Power: plugged in or on battery, charge, battery saver, power plan and Windows power mode; battery wear.
- Process explorer (read-only): parent/child tree, publisher and signature, hosted services, and
  [classification with reasons](docs/process-classification.md).
- Rule engine: sustained CPU, thermal throttling, memory pressure / insufficient RAM, disk latency, low disk space, memory growth,
  WSL/VM memory, a single busy program, and departures from this machine's own history ([docs/rules.md](docs/rules.md)).
- Transparent health score ([docs/scoring.md](docs/scoring.md)); sensors that are unavailable are shown as N/A and never lower the score.
- Startup page: programs, scheduled tasks and services that start automatically, with publisher, on/off state
  and what each running one has cost since it started (memory, CPU time, average processor share); sign-in timing and unexpected shutdowns.
- Windows health from the event logs: program crashes, blue screens, service and driver failures, disk and
  hardware errors, failed updates and pending restarts.
- Storage page: drive types (SSD/HDD, bus, model) and an on-demand scan showing what uses space, what could
  be freed and how safely, with a preview. Nothing is deleted ([docs/storage.md](docs/storage.md)).
- A local log file for troubleshooting, shown in Settings. It contains no file names, user names or event text.
- Developer page: WSL distributions and virtual disks, Docker containers and space (read through Docker's own
  API), development servers, build daemons, databases and left-behind processes ([docs/developer.md](docs/developer.md)).
- Clean-up of old temporary files (Guided mode): preview every file, approve, restore, or delete for good with a
  second approval. Nothing is deleted without your approval ([docs/remediation.md](docs/remediation.md)).
- Clean-up of browser and package caches (Guided mode): only cache folders of closed programs; restore, or delete for
  good with a second approval.
- Start-up time as Windows measures it, and what slowed it, read on request through an administrator prompt.
- Turn off a startup program for all users (Windows asks for administrator permission; the app itself never runs
  elevated).
- Turn off one of your own startup programs (Guided mode): review, approve, and turn it back on from Activity or
  Task Manager. Nothing is uninstalled or deleted ([docs/remediation.md](docs/remediation.md)).
- Assistant (optional): an AI model explains the findings. Copy the summary into your own Claude or ChatGPT chat,
  or use your own Anthropic or OpenAI API key, or a local model through Ollama. You see exactly what is shared;
  paths and names are removed. It cannot change anything ([docs/assistant-plan.md](docs/assistant-plan.md)).
- Settings: clear saved history (confirmation names how many samples).
- Settings: sampling interval, retention and diagnostic thresholds, validated and applied without a restart.
- Local history (7 days by default) in SQLite ([docs/schema.md](docs/schema.md)). No telemetry; no network access unless you use the assistant's API or local option.

Diagnostics need a sustained window: the first ~1 minute after launch reports "collecting data".
