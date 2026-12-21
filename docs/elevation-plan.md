# Plan: administrator actions (elevation helper)

Status: **approved 2026-12-21 with the three recommendations, and built.** The manual test was the read-only
start-up timing read instead of a throwaway switch: the helper only writes switches of existing all-users startup
entries, so a throwaway switch would have needed a real all-users Run entry, created with a second prompt and
started at sign-in if left behind. The read covers the same path (prompt, helper, pipe, process check); it returned
85 start-ups. Writing a machine-wide switch has been tested only against throwaway HKCU keys.

## Why
Some useful things need administrator rights, and System Vitals runs without them:
- **Read-only:** how long Windows takes to start (the Diagnostics-Performance log; the Startup page now says
  "not available without administrator rights").
- **Changes:** turning off startup programs that start for all users (`HKLM` Run keys, the all-users Startup
  folder), and later Windows' own temp folder and the Windows Update download cache.

## Design
1. **A separate small program**, `system-vitals-admin.exe`, beside the main one. The main app never runs elevated.
2. **One prompt per action.** When the owner approves an admin action, the main app starts the helper through
   Windows' normal administrator prompt (UAC, `runas`). The helper does that one action and exits. No service, no
   scheduled task, nothing stays elevated, and no elevation is cached between actions.
3. **Typed, allowlisted requests.** The request is one action name plus its parameters, on the command line. The
   helper accepts only the actions compiled into it, checks every parameter again itself, and never runs a shell,
   a script or a path it was given. A forged request can therefore do at most one allowlisted action, and still
   needs the owner to accept the Windows prompt.
4. **Same safety pattern as today.** Preview without rights; approval in the app; the main app writes the record
   as pending *before* starting the helper; the helper reports what it did in a result file; after a crash, the
   real state (registry, files) decides, as now.
5. **Where the helper lives.** Installed in Program Files (step 12), where only administrators can replace it.
   Before starting it, the main app checks that it sits next to itself and, once the app is code-signed, that it
   has the same signature. Development builds in a user folder show a warning that this check is not possible.
6. **Logs** in the main app's log: action name, result and duration only.

## First actions (proposal)
| Action | Kind | Undo |
|---|---|---|
| Read start-up timing (Diagnostics-Performance event 100: boot time, and programs Windows reports as slowing it) | read-only | none needed |
| Turn off / back on a startup program for all users (`HKLM\...\StartupApproved\Run`, `Run32`, `StartupFolder`) | change | restore the saved earlier value, as for your own items |

Later candidates, each with its own plan: old files in `C:\Windows\Temp` (15 days by both dates, holding folder
under `C:\ProgramData` readable only by administrators), and the Windows Update download cache.

## Testing
The helper's actions are library code with the registry root and folders passed in. Automated tests run them
against throwaway keys under `HKCU` and throwaway folders (no elevation needed). A short manual test with a real
prompt, on a throwaway `HKLM` value only, is documented and run once before release.

## Decisions for the owner
1. **First actions:** **recommendation: the two above** (read start-up timing; all-users startup items).
2. **One prompt per action, no background service:** **recommendation: yes.** The alternative, a service that stays
   elevated, means fewer prompts but a permanent target for attack.
3. **Manual elevated test:** **recommendation:** I run it once, creating and removing only a value named
   `SystemVitalsTest` under `HKLM\...\StartupApproved\Run`, which needs you to accept one Windows prompt.
