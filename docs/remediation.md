# Fixes (remediation)

The app starts in **Analyze Only** mode. In **Guided** mode it can make a fix, after showing exactly what would
change and getting approval for that action. There is no automatic mode and no automatic purge.

## Available fixes

| Fix | What it changes | Undo | Admin |
|---|---|---|---|
| Move old temporary files to a holding folder | Files in your own temp folder that were created **and** modified more than 15 days ago | Restore, until you delete them for good | No |
| Move browser and package caches to a holding folder | Cache folders of closed browsers (Chrome, Edge, Brave, Firefox) and of npm, pip and Yarn; no age limit | Restore, until you delete them for good | No |
| Turn off a startup program for all users | One machine-wide `StartupApproved` value, written by the administrator helper after the Windows prompt | Turn back on (another prompt) or Task Manager | Yes |
| Turn off a startup program | One registry value, the per-user on/off switch on Task Manager's Startup tab | Turn back on (Activity or Task Manager) | No |

## Safety matrix (old temporary files)

| Risk | Protection | Test |
|---|---|---|
| Something happens without approval | Execute needs the ID of a current preview and Guided mode; checked in the backend | refused in Analyze Only, wrong or expired ID; an approval is used once |
| More files than were shown | Only the previewed list is moved | file added after the preview stays |
| Recent file with an old date | Both creation and modification must be over 15 days old | unpacked-style file excluded |
| File changed since preview | Size and both dates re-checked on the open handle | changed file skipped |
| File in use | Opened with sharing denied; failure means skip | open file skipped |
| No permission | Skipped, never forced; no elevation | real deny-ACL fixture |
| Link pointing elsewhere | Links never followed; the open file's resolved path must be inside the temp folder | folder swapped for a junction after preview |
| Temp folder variable points at personal files | Folder asked of Windows (local app data), not `TEMP` | known-folder test |
| Program's own files | Files in the folder of a running program are left out | listed exclusion |
| Lost on crash or power cut | Every item recorded before anything moves; the disk decides what happened | interrupted-run test |
| Restore destroys newer data | Restore never overwrites | conflict test |
| Deleting the wrong thing | Separate approval naming the number of files; only held files of that clean-up | wrong count and Analyze Only refused; other clean-up untouched |
| Stopping midway | Cancel stops before the next file; moved files stay restorable | cancel test |

A move is a rename of the open handle on the same drive: it cannot copy, cross drives or replace a file.

## Safety matrix (browser and package caches)
Built on the temp-file clean-up: same holding folder, record, restore and delete-for-good approval.

| Risk | Protection | Test |
|---|---|---|
| Browser data lost (sign-ins, history) | Only `Cache`, `Code Cache` and `GPUCache` of `Default` and `Profile N`, and Firefox's `cache2`, are listed | cookies and site storage beside the cache untouched; "System Profile" not listed |
| Files in use by the program | A cache can only be selected while its program is closed; checked again at approval; open files are skipped anyway | program opened between review and approval refused, nothing recorded |
| Package tool mid-install | npm, pip and Yarn are recognised by their command lines (a dev server under node does not block npm) | recognition test |
| More moved than reviewed | Exactly the files listed at review time; new or changed files stay | file added and file changed after review |
| Link out of the cache | Links never followed | junction to a folder outside the cache |
| Restore outside the cache | Each held file records the cache folder it came from; restore stays inside it | restore test |
| Delete without approval | Same second approval naming the file count | wrong count refused |

## Safety matrix (startup programs)

The change is Windows' own switch: `HKCU\...\Explorer\StartupApproved\Run` (registry items) or `...\StartupFolder`
(shortcuts in your Startup folder), the value Task Manager writes. The Run entry, the shortcut and the program are
never touched, and a running program is not stopped.

| Risk | Protection | Test |
|---|---|---|
| Changed without approval | Guided mode checked in the backend; the review and the checkbox come first in the interface | refused in Analyze Only; nothing recorded |
| Not what was reviewed | The review returns a fingerprint (the command, or the shortcut's path, size and date); the change is refused if it no longer matches | changed command and replaced shortcut refused |
| Needs administrator rights | Only the signed-in user's own items; machine-wide items, tasks and services are refused in the backend | refused, with the reason |
| Cannot go back | The switch's earlier bytes (or "no entry") are saved before the change; turning back on restores exactly that | exact-bytes and no-entry tests |
| Undo overwrites someone else's change | If the program was already turned on (for example in Task Manager), nothing is written | test |
| Lost on crash | The change is recorded as pending before the registry is written; the registry decides at next start | interrupted-before and interrupted-after tests |
| Written wrongly | The value is read back; if it differs the earlier state is put back | not tested directly (a failed write cannot be forced safely); reported as "not verified" |
| Other programs affected | Only the one named value is written | other switches and the Run entry unchanged |

Tests use a throwaway key under `HKCU\Software\sv-test-...` and a throwaway folder, never the real keys.
A program may start again if it re-adds itself to Run at its next launch; turning it off again is then a new review.

## Before and after
- **Startup programs:** when one is turned off, the app saves whether it was running, its memory and average
  processor use, and the median time from sign-in to startup programs (last 5 measured sign-ins). After the next
  sign-in, Activity shows the same figures again. Sign-in time also depends on updates and other programs, so one
  sign-in is not treated as proof; the page says so.
- **Old temporary files:** no effect on speed is claimed; the record shows the space held and freed.

## Where things are
- Held files: `%LOCALAPPDATA%\dev.systemvitals.app\holding\<number>\<item>.held`
- `manifest.json` in each of those folders lists the original path, size and dates of every item.
- Record: `%LOCALAPPDATA%\dev.systemvitals.app\operations.db` (tables `operations`, `operation_items` and
  `startup_changes`). Nothing prunes it.

## Recovering by hand
**Startup program:** Task Manager > Startup apps > right-click the program > Enable. That is the same switch.
**Old temporary files**, if the app cannot run: open the numbered folder, find the file's number in `manifest.json`, then copy
`<number>.held` back to the listed path under that name.

## Limitations
- Approving a clean-up frees **no space**; deleting the held files does.
- A file that a program only has mapped in memory may not be detected as in use. It is moved, not deleted, so
  restoring fixes it.
- Empty folders are left behind. Uninstalling the app does not remove the holding folder.
- No effect on speed is claimed or measured.
- Uses the signed-in user's temp folder only. `C:\Windows\Temp` needs administrator rights and is not handled.

## Other things the app deletes by itself
Its own data only: monitoring samples older than the retention setting (default 7 days) and old log files. These
are not your files, and they are not part of this approval model.
