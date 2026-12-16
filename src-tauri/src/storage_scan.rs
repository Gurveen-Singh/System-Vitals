//! Measures disk use in the user profile and known Windows locations. Read-only: it lists
//! and measures files, and never opens, changes or deletes them.
use crate::remediation::{self, MIN_AGE_DAYS};
use crate::storage::*;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub cancel: AtomicBool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removable {
    All,
    OlderThanDays(i64),
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub kind: StorageKind,
    pub removable: Removable,
}

const PREVIEW_ITEMS: usize = 20;
const LARGEST_FILES: usize = 30;
const MAX_FOLDERS: usize = 300;
const FOLDER_DEPTH: u8 = 3;
const DAY_MS: i64 = 86_400_000;

// Windows file attributes.
const REPARSE_POINT: u32 = 0x400;
const SPARSE: u32 = 0x200;
const COMPRESSED: u32 = 0x800;
/// Cloud placeholders that are not stored locally.
const NOT_LOCAL: u32 = 0x1000 | 0x4_0000 | 0x40_0000;

/// The N largest items seen.
#[derive(Default)]
struct Largest(BinaryHeap<Reverse<(u64, String, Option<i64>)>>);

impl Largest {
    fn push(&mut self, n: usize, bytes: u64, path: &Path, modified_ms: Option<i64>) {
        if self.0.len() < n || self.0.peek().is_some_and(|Reverse((b, _, _))| bytes > *b) {
            self.0.push(Reverse((
                bytes,
                path.to_string_lossy().into_owned(),
                modified_ms,
            )));
            if self.0.len() > n {
                self.0.pop();
            }
        }
    }

    fn into_items(self) -> Vec<FileItem> {
        let mut v: Vec<FileItem> = self
            .0
            .into_iter()
            .map(|Reverse((bytes, path, modified_ms))| FileItem {
                path,
                bytes,
                modified_ms,
            })
            .collect();
        v.sort_by_key(|f| Reverse(f.bytes));
        v
    }
}

#[derive(Default)]
struct Tally {
    bytes: u64,
    files: u64,
    reclaimable_bytes: u64,
    reclaimable_files: u64,
    unreadable: u64,
    preview: Largest,
    locations: Vec<Location>,
}

/// Lower case, backslashes only, no trailing separator.
fn normal(p: &Path) -> String {
    p.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// Matches known folders and files to storage kinds. Paths are compared in lower case.
pub struct Matcher {
    roots: Vec<(String, Rule)>,
}

impl Matcher {
    pub fn new(roots: Vec<(PathBuf, Rule)>) -> Self {
        Self {
            roots: roots.into_iter().map(|(p, r)| (normal(&p), r)).collect(),
        }
    }

    pub fn dir(&self, path: &Path) -> Option<Rule> {
        let p = normal(path);
        if let Some((_, r)) = self.roots.iter().find(|(root, _)| *root == p) {
            return Some(*r);
        }
        let name = p.rsplit('\\').next().unwrap_or("");
        let chromium = [
            "\\microsoft\\edge\\user data\\",
            "\\google\\chrome\\user data\\",
            "\\bravesoftware\\brave-browser\\user data\\",
        ];
        let browser_cache = (matches!(name, "cache" | "code cache" | "gpucache")
            && chromium.iter().any(|c| p.contains(c)))
            || (name == "cache2" && p.contains("\\mozilla\\firefox\\profiles\\"));
        browser_cache.then_some(Rule {
            kind: StorageKind::BrowserCaches,
            removable: Removable::All,
        })
    }

    pub fn file(&self, path: &Path) -> Option<Rule> {
        let ext = path.extension()?.to_string_lossy().to_lowercase();
        matches!(ext.as_str(), "vhdx" | "vhd").then_some(Rule {
            kind: StorageKind::VirtualDisks,
            removable: Removable::Nothing,
        })
    }
}

struct Walker<'a> {
    deadline: Instant,
    progress: &'a Progress,
    now_ms: i64,
    stopped: bool,
    matcher: &'a Matcher,
    tallies: HashMap<StorageKind, Tally>,
    largest: Largest,
    folders: Vec<FolderSize>,
    files: u64,
    unreadable: u64,
}

fn modified_ms(meta: &std::fs::Metadata) -> Option<i64> {
    meta.modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_millis() as i64)
}

/// The later of creation and modification. Unpacked installers keep old modification dates
/// on new files, so modification alone would call them old.
fn newest_ms(meta: &std::fs::Metadata) -> Option<i64> {
    let created = remediation::files_time_ms(meta.created())?;
    Some(created.max(modified_ms(meta)?))
}

#[cfg(windows)]
fn attributes(meta: &std::fs::Metadata) -> u32 {
    std::os::windows::fs::MetadataExt::file_attributes(meta)
}

#[cfg(not(windows))]
fn attributes(_meta: &std::fs::Metadata) -> u32 {
    0
}

/// Space a sparse or compressed file actually occupies.
#[cfg(windows)]
pub(crate) fn on_disk(path: &Path) -> Option<u64> {
    use windows::Win32::Storage::FileSystem::GetCompressedFileSizeW;
    use windows::core::HSTRING;
    let mut high = 0u32;
    // SAFETY: the path is a valid null-terminated string for the call's duration.
    let low = unsafe { GetCompressedFileSizeW(&HSTRING::from(path.as_os_str()), Some(&mut high)) };
    (!(low == u32::MAX && high == 0)).then(|| (u64::from(high) << 32) | u64::from(low))
}

#[cfg(not(windows))]
pub(crate) fn on_disk(_path: &Path) -> Option<u64> {
    None
}

impl Walker<'_> {
    fn should_stop(&mut self) -> bool {
        if !self.stopped
            && (self.progress.cancel.load(Ordering::Relaxed) || Instant::now() >= self.deadline)
        {
            self.stopped = true;
        }
        self.stopped
    }

    fn count(&mut self, rule: Rule, path: &Path, bytes: u64, meta: &std::fs::Metadata) {
        let modified = modified_ms(meta);
        let removable = match rule.removable {
            Removable::All => true,
            Removable::OlderThanDays(days) => {
                newest_ms(meta).is_some_and(|m| self.now_ms - m > days * DAY_MS)
            }
            Removable::Nothing => false,
        };
        let t = self.tallies.entry(rule.kind).or_default();
        t.bytes += bytes;
        t.files += 1;
        if removable {
            t.reclaimable_bytes += bytes;
            t.reclaimable_files += 1;
        }
        // For kinds never removed, the preview shows the largest items instead.
        if removable || rule.removable == Removable::Nothing {
            t.preview.push(PREVIEW_ITEMS, bytes, path, modified);
        }
    }

    /// Measures one known location and records it.
    fn measure(&mut self, path: &Path, rule: Rule) {
        let status = match std::fs::symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(LocationStatus::Absent),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                Some(LocationStatus::NeedsAdministrator)
            }
            Err(_) => Some(LocationStatus::NeedsAdministrator),
            Ok(meta) if meta.is_file() => {
                let bytes = meta.len();
                self.count(rule, path, bytes, &meta);
                self.location(rule.kind, path, bytes, 1, LocationStatus::Measured);
                None
            }
            Ok(_) => match std::fs::read_dir(path) {
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                    Some(LocationStatus::NeedsAdministrator)
                }
                Err(_) => Some(LocationStatus::Absent),
                Ok(_) => {
                    self.walk_known(path, rule, 0, false);
                    None
                }
            },
        };
        if let Some(status) = status {
            self.location(rule.kind, path, 0, 0, status);
        }
    }

    fn location(
        &mut self,
        kind: StorageKind,
        path: &Path,
        bytes: u64,
        files: u64,
        status: LocationStatus,
    ) {
        self.tallies
            .entry(kind)
            .or_default()
            .locations
            .push(Location {
                path: path.to_string_lossy().into_owned(),
                bytes,
                files,
                status,
            });
    }

    /// Walks a folder that matched a known location, recording it as a location.
    fn walk_known(&mut self, path: &Path, rule: Rule, depth: u8, record: bool) -> u64 {
        let before = self
            .tallies
            .get(&rule.kind)
            .map_or((0, 0, 0), |t| (t.bytes, t.files, t.unreadable));
        let size = self.walk(path, depth, Some(rule), record);
        let after = self
            .tallies
            .get(&rule.kind)
            .map_or((0, 0, 0), |t| (t.bytes, t.files, t.unreadable));
        let status = if self.stopped {
            LocationStatus::Incomplete
        } else if after.2 > before.2 {
            LocationStatus::Partial
        } else {
            LocationStatus::Measured
        };
        self.location(
            rule.kind,
            path,
            after.0 - before.0,
            after.1 - before.1,
            status,
        );
        size
    }

    /// Total bytes below `dir`. `rule` applies when inside a known location; `record` keeps
    /// folder sizes and largest files (profile walk only).
    fn walk(&mut self, dir: &Path, depth: u8, rule: Option<Rule>, record: bool) -> u64 {
        if self.should_stop() {
            return 0;
        }
        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(_) => {
                self.unreadable += 1;
                if let Some(r) = rule {
                    self.tallies.entry(r.kind).or_default().unreadable += 1;
                }
                return 0;
            }
        };
        let mut total = 0;
        for entry in entries.flatten() {
            if self.should_stop() {
                break;
            }
            // On Windows this comes from the directory listing; the file is not opened.
            let Ok(meta) = entry.metadata() else { continue };
            let attrs = attributes(&meta);
            let path = entry.path();
            if meta.is_dir() {
                // Junctions and links point elsewhere: following them could loop or double count.
                if attrs & REPARSE_POINT != 0 {
                    continue;
                }
                let size = match (rule, self.matcher.dir(&path)) {
                    (None, Some(r)) => self.walk_known(&path, r, depth + 1, record),
                    _ => self.walk(&path, depth + 1, rule, record),
                };
                if record && depth < FOLDER_DEPTH {
                    self.folders.push(FolderSize {
                        path: path.to_string_lossy().into_owned(),
                        bytes: size,
                        depth: depth + 1,
                    });
                }
                total += size;
            } else {
                if attrs & NOT_LOCAL != 0 {
                    continue;
                }
                let mut size = meta.len();
                if size > 64 << 20 && attrs & (SPARSE | COMPRESSED) != 0 {
                    size = on_disk(&path).unwrap_or(size);
                }
                let modified = modified_ms(&meta);
                self.files += 1;
                self.progress.files.fetch_add(1, Ordering::Relaxed);
                self.progress.bytes.fetch_add(size, Ordering::Relaxed);
                total += size;
                match rule {
                    Some(r) => self.count(r, &path, size, &meta),
                    None => {
                        if let Some(r) = self.matcher.file(&path) {
                            self.count(r, &path, size, &meta);
                            self.location(r.kind, &path, size, 1, LocationStatus::Measured);
                        }
                    }
                }
                if record {
                    self.largest.push(LARGEST_FILES, size, &path, modified);
                }
            }
        }
        total
    }
}

pub struct Places {
    pub profile: PathBuf,
    /// Known locations inside the profile, matched while walking it.
    pub inside: Vec<(PathBuf, Rule)>,
    /// Known locations elsewhere, measured separately, before the profile.
    pub outside_first: Vec<(PathBuf, Rule)>,
    /// Large locations elsewhere, measured after the profile.
    pub outside_last: Vec<(PathBuf, Rule)>,
}

pub fn default_places() -> Places {
    let env = |k: &str| std::env::var(k).map(PathBuf::from).unwrap_or_default();
    let (profile, local) = (env("USERPROFILE"), env("LOCALAPPDATA"));
    let (windows, data) = (env("SystemRoot"), env("ProgramData"));
    let drive = PathBuf::from(format!(
        "{}\\",
        std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
    ));
    let rule = |kind, removable| Rule { kind, removable };
    use Removable::*;
    use StorageKind::*;
    // The same folder a clean-up uses, not whatever TEMP points at.
    let temp = remediation::known_temp_dir().unwrap_or_else(|_| local.join("Temp"));
    let mut inside = vec![
        (temp, rule(TempFiles, OlderThanDays(MIN_AGE_DAYS))),
        (local.join("CrashDumps"), rule(CrashReports, All)),
        (
            local.join(r"Microsoft\Windows\WER"),
            rule(CrashReports, All),
        ),
        (local.join("npm-cache"), rule(DeveloperCaches, All)),
        (local.join(r"Yarn\Cache"), rule(DeveloperCaches, All)),
        (local.join(r"pip\Cache"), rule(DeveloperCaches, All)),
        (local.join("pnpm-cache"), rule(DeveloperCaches, All)),
        (profile.join(r".cargo\registry"), rule(DeveloperCaches, All)),
        (profile.join(r".gradle\caches"), rule(DeveloperCaches, All)),
        (profile.join(r".m2\repository"), rule(DeveloperCaches, All)),
        (profile.join(r".nuget\packages"), rule(DeveloperCaches, All)),
    ];
    for folder in [
        "Downloads",
        "Documents",
        "Desktop",
        "Pictures",
        "Videos",
        "Music",
    ] {
        inside.push((profile.join(folder), rule(PersonalFiles, Nothing)));
    }
    Places {
        profile,
        inside,
        outside_first: vec![
            (
                windows.join("Temp"),
                rule(TempFiles, OlderThanDays(MIN_AGE_DAYS)),
            ),
            (data.join(r"Microsoft\Windows\WER"), rule(CrashReports, All)),
            (windows.join("Minidump"), rule(CrashReports, All)),
            (windows.join("MEMORY.DMP"), rule(CrashReports, All)),
            (
                windows.join(r"SoftwareDistribution\Download"),
                rule(WindowsUpdateCache, All),
            ),
            (drive.join("hiberfil.sys"), rule(SystemFiles, Nothing)),
            (drive.join("pagefile.sys"), rule(SystemFiles, Nothing)),
            (drive.join("swapfile.sys"), rule(SystemFiles, Nothing)),
        ],
        outside_last: vec![(drive.join("Windows.old"), rule(PreviousWindows, All))],
    }
}

const ORDER: [StorageKind; 10] = [
    StorageKind::TempFiles,
    StorageKind::RecycleBin,
    StorageKind::CrashReports,
    StorageKind::BrowserCaches,
    StorageKind::DeveloperCaches,
    StorageKind::WindowsUpdateCache,
    StorageKind::PreviousWindows,
    StorageKind::VirtualDisks,
    StorageKind::SystemFiles,
    StorageKind::PersonalFiles,
];

pub fn scan(places: &Places, progress: &Progress, budget: Duration) -> StorageReport {
    let now = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64)
    };
    let started_ms = now();
    let matcher = Matcher::new(places.inside.clone());
    let mut w = Walker {
        deadline: Instant::now() + budget,
        progress,
        now_ms: started_ms,
        stopped: false,
        matcher: &matcher,
        tallies: HashMap::new(),
        largest: Largest::default(),
        folders: Vec::new(),
        files: 0,
        unreadable: 0,
    };
    for (path, rule) in &places.outside_first {
        w.measure(path, *rule);
    }
    let profile_bytes = w.walk(&places.profile, 0, None, true);
    // Known folders inside the profile that do not exist still get a row.
    for (path, rule) in &places.inside {
        let seen = w.tallies.get(&rule.kind).is_some_and(|t| {
            t.locations
                .iter()
                .any(|l| Path::new(&l.path) == path.as_path())
        });
        if !seen && !w.stopped && !path.exists() {
            w.location(rule.kind, path, 0, 0, LocationStatus::Absent);
        }
    }
    for (path, rule) in &places.outside_last {
        w.measure(path, *rule);
    }
    let complete = !w.stopped;
    let mut tallies = std::mem::take(&mut w.tallies);
    if let Some((bytes, items)) = recycle_bin() {
        let t = tallies.entry(StorageKind::RecycleBin).or_default();
        t.bytes = bytes;
        t.files = items;
        t.reclaimable_bytes = bytes;
        t.reclaimable_files = items;
        t.locations.push(Location {
            path: "Recycle Bin (all drives)".into(),
            bytes,
            files: items,
            status: LocationStatus::Measured,
        });
    }
    let categories = ORDER
        .iter()
        .map(|&kind| {
            let t = tallies.remove(&kind).unwrap_or_default();
            StorageCategory {
                kind,
                safety: kind.safety(),
                bytes: t.bytes,
                reclaimable_bytes: t.reclaimable_bytes,
                reclaimable_files: t.reclaimable_files,
                locations: t.locations,
                preview: t.preview.into_items(),
                advice: kind.advice().into(),
            }
        })
        .collect();
    let mut folders = std::mem::take(&mut w.folders);
    folders.sort_by_key(|f| Reverse(f.bytes));
    folders.truncate(MAX_FOLDERS);
    StorageReport {
        started_ms,
        finished_ms: now(),
        profile_path: places.profile.to_string_lossy().into_owned(),
        profile_bytes,
        files_scanned: w.files,
        complete,
        unreadable_folders: w.unreadable,
        categories,
        folders,
        largest_files: std::mem::take(&mut w.largest).into_items(),
    }
}

#[cfg(windows)]
fn recycle_bin() -> Option<(u64, u64)> {
    use windows::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
    use windows::core::PCWSTR;
    // The shell may load COM libraries here.
    crate::com::keep_apartment_alive();
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a null root means all drives; `info` is sized for the call.
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }.ok()?;
    Some((info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64))
}

#[cfg(not(windows))]
fn recycle_bin() -> Option<(u64, u64)> {
    None
}

/// Lowers this thread's CPU and disk priority so a scan does not slow other work.
#[cfg(windows)]
pub fn background_priority() {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
    };
    // SAFETY: affects only the calling thread.
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
}

#[cfg(not(windows))]
pub fn background_priority() {}

#[cfg(test)]
mod tests {
    use super::*;

    /// A private temporary folder tree, removed on drop.
    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("sv-scan-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }

        fn file(&self, rel: &str, bytes: usize) -> PathBuf {
            let p = self.0.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, vec![0u8; bytes]).unwrap();
            p
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn category(r: &StorageReport, kind: StorageKind) -> &StorageCategory {
        r.categories.iter().find(|c| c.kind == kind).unwrap()
    }

    #[test]
    fn known_folders_are_categorised_and_everything_is_counted_once() {
        let t = Tree::new("categories");
        t.file("Downloads/movie.mkv", 5000);
        t.file("AppData/Local/npm-cache/a.tgz", 3000);
        t.file(
            "AppData/Local/Google/Chrome/User Data/Default/Cache/Cache_Data/f_1",
            700,
        );
        t.file("AppData/Local/Docker/wsl/disk.vhdx", 900);
        t.file("Projects/src/main.rs", 100);
        let local = t.0.join("AppData/Local");
        let places = Places {
            profile: t.0.clone(),
            inside: vec![
                (
                    local.join("npm-cache"),
                    Rule {
                        kind: StorageKind::DeveloperCaches,
                        removable: Removable::All,
                    },
                ),
                (
                    t.0.join("Downloads"),
                    Rule {
                        kind: StorageKind::PersonalFiles,
                        removable: Removable::Nothing,
                    },
                ),
                (
                    t.0.join("Missing"),
                    Rule {
                        kind: StorageKind::PersonalFiles,
                        removable: Removable::Nothing,
                    },
                ),
            ],
            outside_first: vec![(
                t.0.join("no-such-folder"),
                Rule {
                    kind: StorageKind::TempFiles,
                    removable: Removable::All,
                },
            )],
            outside_last: vec![],
        };
        let r = scan(&places, &Progress::default(), Duration::from_secs(60));
        assert!(r.complete);
        assert_eq!(r.profile_bytes, 5000 + 3000 + 700 + 900 + 100);
        assert_eq!(r.files_scanned, 5);
        assert_eq!(
            category(&r, StorageKind::DeveloperCaches).reclaimable_bytes,
            3000
        );
        assert_eq!(
            category(&r, StorageKind::BrowserCaches).reclaimable_bytes,
            700
        );
        let personal = category(&r, StorageKind::PersonalFiles);
        assert_eq!((personal.bytes, personal.reclaimable_bytes), (5000, 0));
        assert_eq!(personal.preview[0].bytes, 5000);
        assert!(
            personal
                .locations
                .iter()
                .any(|l| l.status == LocationStatus::Absent)
        );
        assert_eq!(category(&r, StorageKind::VirtualDisks).bytes, 900);
        assert_eq!(
            category(&r, StorageKind::TempFiles).locations[0].status,
            LocationStatus::Absent
        );
        assert_eq!(r.largest_files[0].bytes, 5000);
        assert!(
            r.folders
                .iter()
                .any(|f| f.path.ends_with("Downloads") && f.bytes == 5000 && f.depth == 1)
        );
    }

    #[test]
    fn only_old_temporary_files_are_removable() {
        use std::os::windows::fs::FileTimesExt;
        let t = Tree::new("temp");
        let old = t.file("Temp/old.tmp", 400);
        t.file("Temp/new.tmp", 600);
        let unpacked = t.file("Temp/unpacked.tmp", 50); // new file with an old modified date
        let long_ago = SystemTime::now() - Duration::from_secs(20 * 86_400);
        let open = |p: &Path| std::fs::File::options().write(true).open(p).unwrap();
        let both = std::fs::FileTimes::new()
            .set_created(long_ago)
            .set_modified(long_ago);
        open(&old).set_times(both).unwrap();
        open(&unpacked).set_modified(long_ago).unwrap();
        let places = Places {
            profile: t.0.clone(),
            inside: vec![(
                t.0.join("Temp"),
                Rule {
                    kind: StorageKind::TempFiles,
                    removable: Removable::OlderThanDays(MIN_AGE_DAYS),
                },
            )],
            outside_first: vec![],
            outside_last: vec![],
        };
        let r = scan(&places, &Progress::default(), Duration::from_secs(60));
        let temp = category(&r, StorageKind::TempFiles);
        assert_eq!(
            (temp.bytes, temp.reclaimable_bytes, temp.reclaimable_files),
            (1050, 400, 1)
        );
        assert!(temp.preview[0].path.ends_with("old.tmp"));
    }

    #[cfg(windows)]
    #[test]
    fn junctions_are_not_followed() {
        let t = Tree::new("junction");
        t.file("real/data.bin", 1000);
        let link = t.0.join("link");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(t.0.join("real"))
            .output()
            .unwrap();
        assert!(status.status.success(), "{status:?}");
        let places = Places {
            profile: t.0.clone(),
            inside: vec![],
            outside_first: vec![],
            outside_last: vec![],
        };
        let r = scan(&places, &Progress::default(), Duration::from_secs(60));
        assert_eq!(r.profile_bytes, 1000);
    }

    #[test]
    fn cancelling_marks_the_scan_incomplete() {
        let t = Tree::new("cancel");
        t.file("a/b.bin", 10);
        let progress = Progress::default();
        progress.cancel.store(true, Ordering::Relaxed);
        let places = Places {
            profile: t.0.clone(),
            inside: vec![],
            outside_first: vec![],
            outside_last: vec![],
        };
        let r = scan(&places, &progress, Duration::from_secs(60));
        assert!(!r.complete);
        assert_eq!(r.files_scanned, 0);
    }

    /// Scans this machine's real profile and known locations and prints a summary.
    #[test]
    #[ignore = "diagnostic report"]
    fn storage_report() {
        background_priority();
        let started = Instant::now();
        let r = scan(
            &default_places(),
            &Progress::default(),
            Duration::from_secs(120),
        );
        println!(
            "{:?}: {} files, {:.1} GB in profile, complete={}, unreadable folders={}",
            started.elapsed(),
            r.files_scanned,
            r.profile_bytes as f64 / 1e9,
            r.complete,
            r.unreadable_folders
        );
        for c in &r.categories {
            println!(
                "{:?} {:?}: {:.2} GB, reclaimable {:.2} GB ({} files)",
                c.kind,
                c.safety,
                c.bytes as f64 / 1e9,
                c.reclaimable_bytes as f64 / 1e9,
                c.reclaimable_files
            );
            for l in &c.locations {
                println!(
                    "    {:?} {:.2} GB {}",
                    l.status,
                    l.bytes as f64 / 1e9,
                    l.path
                );
            }
        }
        println!("Largest folders:");
        for f in r.folders.iter().take(10) {
            println!("  {:.2} GB  {}", f.bytes as f64 / 1e9, f.path);
        }
        println!(
            "Reclaimable (safe + moderate): {:.2} GB",
            r.reclaimable() as f64 / 1e9
        );
    }
}
