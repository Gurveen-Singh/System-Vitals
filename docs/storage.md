# Storage analysis

Implemented in `drives.rs` (drive types), `storage_scan.rs` (measuring) and `storage.rs` (categories and rules).
The scan itself changes nothing: it shows what could be removed and how. The one fix the app can make, moving old
temporary files to a holding folder with your approval, is described in [remediation.md](remediation.md).

## Drives
Each volume is mapped to its physical disk (`IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`), which is queried for seek
penalty (hard disk or SSD), bus type and model (`IOCTL_STORAGE_QUERY_PROPERTY`). Handles are opened without read or
write access, which needs no administrator rights. Volumes spanning several disks show as unknown.

## Scan
- Started from the Storage page; runs on its own thread in Windows background mode (lower CPU and disk priority),
  one at a time, with cancellation and a 2-minute limit. The result is kept in memory until the app closes.
- Walks the user profile and measures known locations elsewhere. Junctions and symbolic links are never followed;
  cloud placeholders not stored locally are skipped; large sparse or compressed files are measured by their real
  size on disk.
- Locations that cannot be read are reported as "needs administrator rights", never as empty.

| Category | Locations | Counted as removable | Safety |
|---|---|---|---|
| Temporary files | Your temp folder, `%SystemRoot%\Temp` | Created **and** modified over 15 days ago | Safe |
| Crash dumps and error reports | `CrashDumps`, WER folders, `Minidump`, `MEMORY.DMP` | All | Safe |
| Recycle Bin | All drives (Shell query) | All | Your decision |
| Browser caches | `Cache`, `Code Cache`, `GPUCache` in Edge, Chrome and Brave profiles; Firefox `cache2` | All | Your decision |
| Developer package caches | npm, Yarn, pnpm, pip, cargo registry, Gradle, Maven, NuGet | All | Your decision |
| Windows Update downloads | `SoftwareDistribution\Download` | All | Needs admin |
| Previous Windows installation | `Windows.old` | All | Needs admin |
| Virtual disks | `*.vhdx`, `*.vhd` in the profile | Never | Not removable |
| Page and hibernation files | `pagefile.sys`, `hiberfil.sys`, `swapfile.sys` | Never | Not removable |
| Personal folders | Downloads, Documents, Desktop, Pictures, Videos, Music | Never | Not removable |

"Reclaimable" in findings counts only Safe and Your-decision categories.

## Rules
- `STOR-HDD-001`: the system drive is a hard disk. Low; Moderate when the analysis window also shows disk latency or
  insufficient-RAM paging. Hardware recommendation only.
- `STOR-RECLAIM-001`: reclaimable space at least the configured amount (default 5 GB), or at least 1 GB when the
  system drive is low on space (then Moderate). Each fix names the right tool for its category. The finding states
  that freeing space alone does not make the computer faster.

## Limitations
- Only the user profile is walked fully; Program Files, Windows and other drives are not.
- `%SystemRoot%\Temp`, `Minidump` and the Delivery Optimization cache need administrator rights to measure.
- Browser cache folders are recognised by name inside known browser profile folders.
- A scan result is not saved: after restarting the app, scan again.
