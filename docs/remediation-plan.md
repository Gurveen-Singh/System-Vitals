# Phase 5 plan: the first fix

Status: **approved 2026-12-16, being built.** Approved with two changes: files must be 15 days old, and nothing
is deleted without the owner's approval.

## Goal
Let the app remove old temporary files, safely and undoably, and build the framework every later fix will use:
preview, approval, execution, record, undo.

## Step 0: correct the age rule
The storage scan treated a temporary file as old if its **modified** date was over 7 days ago. Unpacked installers
keep their original dates, so new files can look old. The rule is now: **created and modified** more than 15 days
ago. Measured in the development machine's temp folder on 2026-12-16 (17,530 files):

| Rule | Files | Size |
|---|---|---|
| Modified over 15 days ago | 2,304 | 117 MB |
| Of those, created within the last 15 days | 2,297 | 116 MB |
| Created **and** modified over 15 days ago (used) | 7 | 1 MB |

So a clean-up offered today would be very small. More files qualify as they age.

## What you would see
1. **Settings:** switch from *Analyze Only* (still the default) to *Guided*.
2. **Storage page:** "Review old temporary files" lists every file, with sizes, and what was left out and why.
3. **Approve:** the files move into a holding folder inside the app's data. A summary shows moved, skipped and why.
4. **Activity page (new):** each clean-up, with **Restore** and, separately, **Delete for good**, which asks again.

## Why a holding folder, not the Recycle Bin
| | Holding folder (proposed) | Recycle Bin | Delete at once |
|---|---|---|---|
| Undo | The app restores exactly what it moved | You restore by hand | None |
| Risk of permanent loss | None until you choose it: the move is a rename on the same drive | Microsoft does not document when a "recycle" deletes for good | Certain |
| Frees space | When you delete for good | When you empty the bin | Immediately |

The cost: **approving a clean-up frees no space by itself.** The app will say so, not report space as reclaimed.

## Safety rules
- Only your own temp folder, found by asking Windows. The `TEMP` variable is not trusted: it can point anywhere.
- Links and junctions are never followed or moved.
- Only files created and modified more than 15 days ago.
- Nothing moves or is deleted without approval of that specific action. There is no automatic purge.
- Files next to a running program are left out.
- Each file is checked again just before moving: still inside the folder, same size and dates as previewed.
- Files that are in use, protected or changed are skipped and listed. No administrator rights are requested.
- The interface sends only the ID of a preview, never file paths. A preview expires after 10 minutes.
- Each move is written to a journal **before** it happens, so an interrupted clean-up can still be restored.
- Restore never overwrites a file that has since appeared at the original place.
- Cancel stops between files. What has moved stays restorable.

## Design
- `remediation/`: a list of typed handlers. Each declares what it changes, whether it can be undone and whether it
  needs administrator rights, and provides `preview`, `execute` and `undo`. No commands or scripts are run.
- A separate local database (`operations.db`): `operations` and `operation_items` (original path, size, dates,
  outcome). Nothing prunes it. File paths stay there and never go into the log file.
- A small manifest beside the moved files, so they can be identified even if the database is lost.
- Empty folders are left in place.

## Done when
- Preview, approve, restore and delete-for-good work in the release app.
- Tests cover: file in use, access denied, changed after preview, expired preview, link pointing outside the folder,
  interrupted run, restore conflict, cancel.
- Tests use their own throwaway folders and never touch your real temp folder.
- Restoring a test clean-up gives back byte-identical files with their dates.
- The result reports files and bytes moved, and makes **no claim about speed**.

## Not in this step
Windows' own temp folder and other system fixes (need administrator elevation, designed separately), browser and
developer caches, turning startup items off, SFC/DISM, and unattended "Safe Automatic" mode.

## Decisions
1. Removed files move to a holding folder the app can restore from.
2. Held files are kept until the owner approves deleting them.
3. A file must be 15 days old by both dates.
