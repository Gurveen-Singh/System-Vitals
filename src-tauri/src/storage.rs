//! Storage analysis: what uses space, what could be reclaimed and how safely. Data and rules.
//! Scanning lives in `storage_scan.rs`. Nothing here deletes anything.
use crate::drives::{Drive, Media};
use crate::engine::{Thresholds, fix};
use crate::model::*;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum Safety {
    /// Can be removed without losing anything the user needs.
    Safe,
    /// Removable, but the user should decide (Recycle Bin, caches that will be rebuilt).
    Moderate,
    /// Needs administrator rights or removes a recovery option.
    Advanced,
    /// Never offered for removal: personal files, virtual disks, system files.
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum StorageKind {
    TempFiles,
    RecycleBin,
    CrashReports,
    BrowserCaches,
    DeveloperCaches,
    WindowsUpdateCache,
    PreviousWindows,
    VirtualDisks,
    SystemFiles,
    PersonalFiles,
}

impl StorageKind {
    pub fn safety(self) -> Safety {
        use StorageKind::*;
        match self {
            TempFiles | CrashReports => Safety::Safe,
            RecycleBin | BrowserCaches | DeveloperCaches => Safety::Moderate,
            WindowsUpdateCache | PreviousWindows => Safety::Advanced,
            VirtualDisks | SystemFiles | PersonalFiles => Safety::Never,
        }
    }

    pub fn advice(self) -> &'static str {
        use StorageKind::*;
        match self {
            TempFiles => {
                "Temporary files created and changed more than 15 days ago are counted as removable. System Vitals can move those in your own temporary folder to a holding folder, with your approval."
            }
            RecycleBin => {
                "Emptying the Recycle Bin permanently deletes what you put there. Check it first."
            }
            CrashReports => {
                "Crash dumps and error reports are only needed when investigating a crash."
            }
            BrowserCaches => {
                "Browsers rebuild their cache; pages load a little slower at first. System Vitals can move the cache folders of a closed browser to a holding folder, with your approval (Review caches, below). Sign-ins, history and site data are not touched."
            }
            DeveloperCaches => {
                "Package caches are downloaded again when needed. System Vitals can move the npm, pip and Yarn caches to a holding folder, with your approval, while those tools are not running (Review caches, below). Build caches such as .cargo or .nuget are only shown."
            }
            WindowsUpdateCache => {
                "Downloaded update files. Disk Cleanup (Clean up system files) or Storage Sense removes them; this needs administrator rights."
            }
            PreviousWindows => {
                "The previous Windows installation. Removing it frees space but you can no longer go back to that version."
            }
            VirtualDisks => {
                "Disks of WSL distributions, Docker or virtual machines. They contain data and are never removed. They do not shrink by themselves; they can be compacted with the right tools when unused space inside them is large."
            }
            SystemFiles => "Managed by Windows. Do not delete them or turn off the page file.",
            PersonalFiles => {
                "Your own files. Shown so you can see where space goes; never removed by System Vitals."
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum LocationStatus {
    Measured,
    /// Measured, but some folders inside could not be read.
    Partial,
    Absent,
    NeedsAdministrator,
    /// The time limit or a cancellation stopped the scan here.
    Incomplete,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Location {
    pub path: String,
    pub bytes: u64,
    pub files: u64,
    pub status: LocationStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct FileItem {
    pub path: String,
    pub bytes: u64,
    pub modified_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct StorageCategory {
    pub kind: StorageKind,
    pub safety: Safety,
    pub bytes: u64,
    /// The part that could be removed under this category's rule.
    pub reclaimable_bytes: u64,
    pub reclaimable_files: u64,
    pub locations: Vec<Location>,
    /// Largest items that would be removed (or, for kinds never removed, the largest items).
    pub preview: Vec<FileItem>,
    pub advice: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct FolderSize {
    pub path: String,
    pub bytes: u64,
    /// 1 = directly inside the profile folder.
    pub depth: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct StorageReport {
    pub started_ms: i64,
    pub finished_ms: i64,
    pub profile_path: String,
    pub profile_bytes: u64,
    pub files_scanned: u64,
    /// False when the time limit or a cancellation stopped the scan.
    pub complete: bool,
    pub unreadable_folders: u64,
    pub categories: Vec<StorageCategory>,
    /// Largest folders inside the profile, up to three levels deep.
    pub folders: Vec<FolderSize>,
    pub largest_files: Vec<FileItem>,
}

impl StorageReport {
    /// Space that could be freed by Safe and Moderate actions.
    pub fn reclaimable(&self) -> u64 {
        self.categories
            .iter()
            .filter(|c| matches!(c.safety, Safety::Safe | Safety::Moderate))
            .map(|c| c.reclaimable_bytes)
            .sum()
    }
}

const GB: f64 = 1_073_741_824.0;

/// `report` is the latest storage scan, if any. `disk_strain` is true when another finding
/// shows the system disk is slow or busy.
pub fn findings(
    drives: &[Drive],
    report: Option<&StorageReport>,
    disk_strain: bool,
    t: &Thresholds,
) -> Vec<Finding> {
    let mut out = Vec::new();
    let system = drives.iter().find(|d| d.system);

    if let Some(d) = system
        && d.media == Media::Hdd
    {
        out.push(Finding {
            id: "STOR-HDD-001".into(),
            category: Category::Storage,
            title: "Windows is on a hard disk".into(),
            description: "The system drive is a spinning hard disk, which is much slower than an SSD for starting Windows and programs.".into(),
            evidence: vec![format!(
                "{} is {}{}",
                d.mount,
                d.model.as_deref().unwrap_or("a hard disk"),
                d.bus.as_deref().map(|b| format!(" ({b})")).unwrap_or_default()
            ), if disk_strain { "Disk delays were also measured in this window".into() } else { "No disk delays were measured in this window".into() }],
            hypothesis: "Disk access time limits how quickly Windows and programs respond.".into(),
            alternatives: vec!["If the computer mostly runs already-open programs, the effect is smaller".into()],
            confidence: 0.9,
            severity: if disk_strain { Severity::Moderate } else { Severity::Low },
            affected_processes: vec![],
            fixes: vec![fix(FixClass::Hardware, "Moving Windows to an SSD is usually the largest single speed-up on such computers", "Needs a new drive and copying or reinstalling Windows", false, true, true)],
            estimated_impact: "Typically much faster start-up and program loading; not measured here".into(),
            verification: "System drive reported as SSD".into(),
        });
    }

    let Some(r) = report else { return out };
    let reclaimable = r.reclaimable();
    let low_space = system.is_some_and(|d| {
        d.total_bytes > 0
            && (d.free_bytes as f64 * 100.0 / d.total_bytes as f64) < t.free_space_low_percent
    });
    if reclaimable as f64 >= t.reclaimable_gb * GB || (low_space && reclaimable as f64 >= GB) {
        let mut parts: Vec<&StorageCategory> = r
            .categories
            .iter()
            .filter(|c| {
                matches!(c.safety, Safety::Safe | Safety::Moderate) && c.reclaimable_bytes > 0
            })
            .collect();
        parts.sort_by_key(|c| std::cmp::Reverse(c.reclaimable_bytes));
        let mut evidence = vec![format!(
            "About {:.1} GB could be freed{}",
            reclaimable as f64 / GB,
            if r.complete {
                ""
            } else {
                " (scan incomplete; possibly more)"
            }
        )];
        evidence.extend(
            parts
                .iter()
                .map(|c| format!("{:?}: {:.1} GB", c.kind, c.reclaimable_bytes as f64 / GB)),
        );
        out.push(Finding {
            id: "STOR-RECLAIM-001".into(),
            category: Category::Storage,
            title: "Space can be freed safely".into(),
            description: "Temporary files, caches and reports take up space that can be reclaimed. See the Storage page for a preview.".into(),
            evidence,
            hypothesis: "Files that accumulate over time and are not cleaned up automatically.".into(),
            alternatives: vec![],
            confidence: 0.9,
            severity: if low_space { Severity::Moderate } else { Severity::Low },
            affected_processes: vec![],
            fixes: parts.iter().map(|c| reclaim_fix(c.kind)).collect(),
            estimated_impact: "Frees disk space. This alone does not make the computer faster unless the drive is nearly full.".into(),
            verification: "Free space on the system drive increases".into(),
        });
    }
    out
}

fn reclaim_fix(kind: StorageKind) -> Fix {
    use StorageKind::*;
    match kind {
        TempFiles | CrashReports => fix(
            FixClass::Safe,
            "Review old temporary files on the Storage page, or use Settings > System > Storage > Temporary files",
            "Nothing you need is removed when only these are selected",
            false,
            false,
            false,
        ),
        RecycleBin => fix(
            FixClass::Moderate,
            "Check the Recycle Bin, then empty it",
            "Its contents are deleted permanently",
            false,
            false,
            false,
        ),
        BrowserCaches => fix(
            FixClass::Moderate,
            "Clear cached images and files in each browser's settings, with the browser closed",
            "Pages load a little slower at first",
            false,
            false,
            false,
        ),
        DeveloperCaches => fix(
            FixClass::Moderate,
            "Clear package caches with each tool's own command when no build is running",
            "Packages are downloaded again when next needed",
            false,
            false,
            false,
        ),
        _ => fix(
            FixClass::Advanced,
            kind.advice(),
            "See advice",
            true,
            false,
            false,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive(media: Media, free_percent: u64) -> Drive {
        Drive {
            mount: "C:\\".into(),
            file_system: "NTFS".into(),
            total_bytes: 100 << 30,
            free_bytes: free_percent << 30,
            removable: false,
            system: true,
            media,
            bus: Some("SATA".into()),
            model: Some("Example HDD".into()),
        }
    }

    fn category(kind: StorageKind, gb: u64) -> StorageCategory {
        StorageCategory {
            kind,
            safety: kind.safety(),
            bytes: gb << 30,
            reclaimable_bytes: gb << 30,
            reclaimable_files: 1,
            locations: vec![],
            preview: vec![],
            advice: kind.advice().into(),
        }
    }

    fn ids(f: &[Finding]) -> Vec<&str> {
        f.iter().map(|x| x.id.as_str()).collect()
    }

    #[test]
    fn a_hard_disk_is_reported_and_rated_by_measured_strain() {
        let t = Thresholds::default();
        let f = findings(&[drive(Media::Hdd, 50)], None, false, &t);
        assert_eq!(
            (ids(&f), f[0].severity),
            (vec!["STOR-HDD-001"], Severity::Low)
        );
        let f = findings(&[drive(Media::Hdd, 50)], None, true, &t);
        assert_eq!(f[0].severity, Severity::Moderate);
        assert!(findings(&[drive(Media::Ssd, 50)], None, true, &t).is_empty());
    }

    #[test]
    fn only_safe_and_moderate_space_counts_as_reclaimable() {
        let t = Thresholds::default();
        let mut r = StorageReport {
            complete: true,
            categories: vec![
                category(StorageKind::TempFiles, 2),
                category(StorageKind::VirtualDisks, 50),
                category(StorageKind::PreviousWindows, 20),
            ],
            ..Default::default()
        };
        assert_eq!(r.reclaimable(), 2 << 30);
        assert!(findings(&[drive(Media::Ssd, 50)], Some(&r), false, &t).is_empty());
        // Low free space lowers the bar to 1 GB and raises severity.
        let f = findings(&[drive(Media::Ssd, 5)], Some(&r), false, &t);
        assert_eq!(
            (ids(&f), f[0].severity),
            (vec!["STOR-RECLAIM-001"], Severity::Moderate)
        );
        r.categories.push(category(StorageKind::BrowserCaches, 4));
        let f = findings(&[drive(Media::Ssd, 50)], Some(&r), false, &t);
        assert_eq!(f[0].severity, Severity::Low);
        assert!(f[0].evidence[1].starts_with("BrowserCaches: 4.0"));
        assert_eq!(f[0].fixes.len(), 2);
        assert_eq!(f[0].fixes[1].class, FixClass::Safe);
    }

    #[test]
    fn personal_files_and_virtual_disks_are_never_removable() {
        for kind in [
            StorageKind::PersonalFiles,
            StorageKind::VirtualDisks,
            StorageKind::SystemFiles,
        ] {
            assert_eq!(kind.safety(), Safety::Never);
        }
    }
}
