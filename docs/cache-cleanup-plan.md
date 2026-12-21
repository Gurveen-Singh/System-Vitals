# Plan: clean-up of browser and developer caches

Status: **approved 2026-12-21 with the three recommendations, and built** (docs/remediation.md).

## What it would free on this machine (storage scan, 2026-12-21)
| Cache | Size | Rebuilt by |
|---|---|---|
| npm (`%LOCALAPPDATA%\npm-cache`) | 3.83 GB | npm, when a package is next installed |
| pip (`%LOCALAPPDATA%\pip\cache`) | 0.98 GB | pip, when a package is next installed |
| Chrome (Cache, Code Cache, GPUCache) | 0.74 GB | Chrome, as pages are visited |
| Edge (same folders) | 0.05 GB | Edge |
| **Total** | **about 5.6 GB** | |

## In scope
- **Browser caches only:** the `Cache`, `Code Cache` and `GPUCache` folders of each Chrome, Edge and Brave profile,
  and Firefox's `cache2`. **Never** cookies, history, saved passwords, bookmarks, extensions, Local Storage or
  IndexedDB: they sit in other folders, which the fix does not touch.
- **Package download caches:** npm, pip and Yarn.

## Out of scope (shown by the storage scan, not cleaned)
- `.cargo\registry`, `.m2`, `.nuget\packages`, `.gradle`: builds read these directly, and offline builds break.
- `.cache\huggingface` (3.36 GB here): downloaded AI models, slow and large to fetch again.
- Windows Update cache: needs administrator rights (step 11).

## How it would work (same pattern as the temp-file clean-up)
1. **Preview:** each cache with its program, size and file count. A cache whose program is running is listed but
   cannot be selected ("close Chrome first"). The check is made again just before anything moves.
2. **Approval:** the owner ticks the caches to clean and approves that list.
3. **Execute:** files are moved, handle by handle, to the holding folder on the same drive. Files that are open,
   have changed since the preview, or are links are skipped. Every item is recorded before it moves.
4. **Undo:** restore from Activity, as for temp files.
5. **Free the space:** "Delete for good" on Activity, a second approval naming the number of files.

Safety tests (throwaway folders): a running program blocks its cache; profile data next to the cache is untouched;
a link inside a cache is not followed; interruption and restore, as for temp files.

## Decisions for the owner
1. **Age:** temp files must be 15 days old. Caches are rebuilt by their program, and its being closed is the safety
   condition. **Recommendation: no age limit for caches**, only "the program is closed". Alternative: the same
   15-day rule (frees much less: browsers rewrite their caches constantly).
2. **Two steps or one:** **Recommendation: the same two steps as temp files** (move to holding, then delete for good
   with a second approval), so a mistake can be undone. Alternative: one approved deletion, which frees the space
   at once but cannot be undone.
3. **Scope of the first version:** **Recommendation: npm, pip, Yarn and the four browsers** as listed above.
