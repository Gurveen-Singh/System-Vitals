# Developer environment

Implemented in `docker.rs` (engine client), `devenv_collect.rs` (collection) and `devenv.rs` (data and rules).
Read-only: no command is run, and nothing is started, stopped or removed. Clean-up commands appear only as text.

## Sources
| What | How | Needs |
|---|---|---|
| WSL distributions | `HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss` (name, version, base path, default) | nothing |
| WSL and Docker virtual disks | `ext4.vhdx` in each distribution's base path, plus `*.vhdx` under `%LOCALAPPDATA%\Docker\wsl` | nothing |
| WSL memory limit | `memory=` in the `[wsl2]` section of `%UserProfile%\.wslconfig` | nothing |
| WSL virtual machine | `vmmem` / `vmmemWSL` process; its memory may not be readable (shown as such) | nothing |
| Docker | Engine API over `\\.\pipe\docker_engine`: `GET /version`, `GET /system/df`; 5 s timeout | Docker Desktop running |
| Development processes | Process names and command lines; listening TCP ports from `GetExtendedTcpTable` | nothing |

Command lines are shown on the Developer page only; they are never logged.

## Classification
- Editors (VS Code, Cursor, Visual Studio, JetBrains IDEs, Android Studio), Docker Desktop and the WSL virtual
  machine are summed per application.
- Databases by process name (PostgreSQL, MySQL, MariaDB, MongoDB, Redis, Memurai, SQL Server).
- Runtimes (node, python, deno, bun, java, dotnet, ruby, php): a **development server** if listening on a TCP port
  below 49152; a **build daemon** if the command line names Gradle, Kotlin or Maven daemons; otherwise a runtime.
  The tool (Vite, webpack, Next.js, Django, Flask, Uvicorn and others) comes from the command line.
- **Left behind**: a runtime or server whose parent process is gone (or whose ID was reused by a newer process),
  with no window, running for over an hour. Build daemons are excluded: they outlive their builds by design.

## Rules
| ID | Fires when | Severity |
|---|---|---|
| `DEV-DOCKER-IDLE-001` | Docker reachable, no running containers, WSL VM holds at least 1 GB | Low |
| `DEV-DOCKER-SPACE-001` | Unused images + unused build cache + stopped containers reach the reclaimable limit (default 5 GB); volumes never counted | Low |
| `DEV-VDISK-001` | A WSL or Docker virtual disk reaches the size limit (default 30 GB) | Low |
| `DEV-SERVERS-001` | Development servers running at once reach the limit (default 3) | Low |
| `DEV-ORPHANS-001` | Any left-behind development process | Low |
| `DEV-DAEMONS-001` | Build daemons together hold at least 1.5 GB | Low |

The report refreshes in the background every 2 minutes; the Developer page reads it fresh on Refresh.

## Limitations
- Docker data is available only while Docker Desktop runs; the engine was not running on the development machine,
  so the Docker path is tested against a fake engine on a private named pipe, not a real one.
- Running state of individual WSL distributions is not read (that needs `wsl.exe`); only whether the WSL virtual
  machine runs.
- Free space inside virtual disks is not known, so compaction benefit cannot be estimated.
- Tool recognition uses command-line patterns and can mislabel.
