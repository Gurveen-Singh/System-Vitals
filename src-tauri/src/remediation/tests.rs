//! Every test works in its own throwaway folders. The real temporary folder is never touched.
use super::*;
use std::fs::{File, FileTimes};
use std::os::windows::fs::FileTimesExt;
use std::time::{Duration, SystemTime};

/// A fake temp folder, data folder and "outside" folder, removed afterwards.
struct Fixture {
    base: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let base = std::env::temp_dir().join(format!("sv-fix-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for d in ["temp", "data", "outside"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        Self { base }
    }

    /// Backslashes only: `mklink` reads a forward slash as the start of an option.
    fn path(&self, rel: &str) -> PathBuf {
        rel.split('/')
            .fold(self.base.clone(), |p, part| p.join(part))
    }

    fn root(&self) -> PathBuf {
        self.base.join("temp")
    }

    fn engine(&self) -> Engine {
        Engine::open(&self.base.join("data"), self.root()).unwrap()
    }

    /// A file created `created` days ago and last modified `modified` days ago.
    fn file(&self, rel: &str, content: &str, created: u64, modified: u64) -> PathBuf {
        let path = self.path(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        let ago = |days: u64| SystemTime::now() - Duration::from_secs(days * 86_400);
        let times = FileTimes::new()
            .set_created(ago(created))
            .set_modified(ago(modified));
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(times)
            .unwrap();
        path
    }

    fn old(&self, rel: &str, content: &str) -> PathBuf {
        self.file(rel, content, 30, 30)
    }

    fn junction(&self, link: &str, target: &str) {
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(self.path(link))
            .arg(self.path(target))
            .output()
            .unwrap();
        assert!(status.status.success(), "{status:?}");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn names(p: &Preview) -> Vec<String> {
    let mut v: Vec<String> = p
        .items
        .iter()
        .map(|i| {
            Path::new(&i.path)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    v.sort();
    v
}

fn run(engine: &Engine) -> Operation {
    let preview = engine.preview(now(), &[]).unwrap();
    engine.execute(&preview.id, now(), Mode::Guided).unwrap()
}

fn reasons(engine: &Engine, operation: i64) -> Vec<(String, Option<Reason>)> {
    let mut v: Vec<_> = engine
        .items(operation)
        .unwrap()
        .into_iter()
        .map(|i| {
            (
                Path::new(&i.path)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                i.reason,
            )
        })
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

#[test]
fn only_files_old_by_both_dates_are_listed() {
    let f = Fixture::new("age");
    f.old("temp/old.log", "x");
    f.file("temp/unpacked.dll", "x", 1, 400); // new file that kept an old modified date
    f.file("temp/still-used.log", "x", 400, 1);
    f.file("temp/two-weeks.log", "x", 14, 14);
    f.old("temp/app/helper.dat", "x");
    let program = f.old("temp/app/tool.exe", "x");
    let loose = f.old("temp/loose.exe", "x");
    f.old("outside/secret.txt", "x");
    f.junction("temp/link", "outside");

    let preview = f.engine().preview(now(), &[program, loose]).unwrap();
    assert_eq!(names(&preview), ["old.log"]);
    let e = &preview.excluded;
    assert_eq!((e.too_new, e.used_by_programs, e.links), (3, 3, 1));
    assert_eq!(preview.min_age_days, 15);
}

#[test]
fn nothing_changes_without_a_current_approval() {
    let f = Fixture::new("approval");
    let file = f.old("temp/old.log", "keep me");
    let engine = f.engine();
    let preview = engine.preview(now(), &[]).unwrap();
    assert!(file.exists(), "previewing must not move anything");

    let refused = engine
        .execute(&preview.id, now(), Mode::AnalyzeOnly)
        .unwrap_err();
    assert!(refused.contains("Analyze Only"), "{refused}");
    assert!(engine.execute("made-up", now(), Mode::Guided).is_err());
    let late = now() + 11 * 60_000;
    assert!(
        engine
            .execute(&preview.id, late, Mode::Guided)
            .unwrap_err()
            .contains("10 minutes")
    );
    assert!(file.exists());
    assert!(engine.operations().unwrap().is_empty());

    // An approval is used once.
    let fresh = engine.preview(now(), &[]).unwrap();
    engine.execute(&fresh.id, now(), Mode::Guided).unwrap();
    assert!(engine.execute(&fresh.id, now(), Mode::Guided).is_err());
}

#[test]
fn files_added_after_the_preview_are_not_moved() {
    let f = Fixture::new("added");
    f.old("temp/listed.log", "x");
    let engine = f.engine();
    let preview = engine.preview(now(), &[]).unwrap();
    let later = f.old("temp/not-listed.log", "x");
    let done = engine.execute(&preview.id, now(), Mode::Guided).unwrap();
    assert_eq!(done.held, 1);
    assert!(later.exists());
}

#[test]
fn moved_files_come_back_byte_identical_with_their_dates() {
    let f = Fixture::new("roundtrip");
    let a = f.file("temp/a.bin", "alpha", 40, 30);
    let b = f.old("temp/deep/er/b.bin", "bravo");
    let stamp = |p: &Path| {
        let m = std::fs::metadata(p).unwrap();
        (
            std::fs::read(p).unwrap(),
            m.created().unwrap(),
            m.modified().unwrap(),
        )
    };
    let before = (stamp(&a), stamp(&b));

    let engine = f.engine();
    let done = run(&engine);
    assert_eq!((done.held, done.held_bytes, done.skipped), (2, 10, 0));
    assert!(!a.exists() && !b.exists());
    assert!(f.base.join("data/holding/1/manifest.json").exists());

    // Restore also recreates folders that have disappeared, and works in Analyze Only.
    std::fs::remove_dir_all(f.base.join("temp/deep")).unwrap();
    let back = engine.restore(done.id).unwrap();
    assert_eq!((back.restored, back.held), (2, 0));
    assert_eq!((stamp(&a), stamp(&b)), before);
}

#[test]
fn changed_missing_and_open_files_are_skipped() {
    let f = Fixture::new("skips");
    let changed = f.old("temp/changed.log", "one");
    let gone = f.old("temp/gone.log", "x");
    let open = f.old("temp/open.log", "x");
    f.old("temp/fine.log", "x");
    let engine = f.engine();
    let preview = engine.preview(now(), &[]).unwrap();
    std::fs::write(&changed, "something new").unwrap();
    std::fs::remove_file(&gone).unwrap();
    let held_open = File::open(&open).unwrap();

    let done = engine.execute(&preview.id, now(), Mode::Guided).unwrap();
    drop(held_open);
    assert_eq!((done.held, done.skipped), (1, 3));
    assert_eq!(
        reasons(&engine, done.id),
        [
            ("changed.log".into(), Some(Reason::Changed)),
            ("fine.log".into(), None),
            ("gone.log".into(), Some(Reason::Missing)),
            ("open.log".into(), Some(Reason::InUse)),
        ]
    );
    assert_eq!(std::fs::read_to_string(&changed).unwrap(), "something new");
    assert!(open.exists());
}

#[test]
fn access_denied_is_skipped() {
    let f = Fixture::new("denied");
    let file = f.old("temp/locked/file.log", "x");
    let engine = f.engine();
    let preview = engine.preview(now(), &[]).unwrap();
    let icacls = |args: &[&str], path: &Path| {
        let out = std::process::Command::new("icacls")
            .arg(path)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    let folder = file.parent().unwrap().to_path_buf();
    // Deny deleting the file, and deleting it through its folder. S-1-1-0 is "Everyone".
    icacls(&["/deny", "*S-1-1-0:(DC)"], &folder);
    icacls(&["/deny", "*S-1-1-0:(D)"], &file);

    let done = engine.execute(&preview.id, now(), Mode::Guided);
    icacls(&["/reset"], &file);
    icacls(&["/reset"], &folder);
    let done = done.unwrap();
    assert_eq!(
        reasons(&engine, done.id),
        [("file.log".into(), Some(Reason::AccessDenied))]
    );
    assert!(file.exists());
}

#[test]
fn a_folder_swapped_for_a_link_after_the_preview_is_not_followed() {
    let f = Fixture::new("swap");
    f.old("temp/sub/data.bin", "same");
    let outside = f.old("outside/data.bin", "same");
    let engine = f.engine();
    let mut preview = engine.preview(now(), &[]).unwrap();
    // Make the outside file indistinguishable from the previewed one.
    let meta = std::fs::metadata(&outside).unwrap();
    preview.items[0].created_ms = files::time_ms(meta.created()).unwrap();
    preview.items[0].modified_ms = files::time_ms(meta.modified()).unwrap();
    *lock(&engine.preview) = Some(preview.clone());

    std::fs::rename(f.base.join("temp/sub"), f.base.join("moved-aside")).unwrap();
    f.junction("temp/sub", "outside");
    let done = engine.execute(&preview.id, now(), Mode::Guided).unwrap();
    assert_eq!(
        reasons(&engine, done.id),
        [("data.bin".into(), Some(Reason::OutsideFolder))]
    );
    assert!(outside.exists(), "a file outside the temp folder was moved");
    std::fs::remove_dir(f.base.join("temp/sub")).unwrap(); // the junction itself
}

#[test]
fn restore_never_overwrites() {
    let f = Fixture::new("conflict");
    let file = f.old("temp/report.log", "original");
    let engine = f.engine();
    let done = run(&engine);
    std::fs::write(&file, "written later").unwrap();

    let result = engine.restore(done.id).unwrap();
    assert_eq!((result.restored, result.held), (0, 1));
    assert_eq!(
        reasons(&engine, done.id),
        [("report.log".into(), Some(Reason::Conflict))]
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "written later");

    std::fs::remove_file(&file).unwrap();
    assert_eq!(engine.restore(done.id).unwrap().restored, 1);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "original");
}

#[test]
fn deleting_for_good_needs_guided_mode_and_the_exact_count() {
    let f = Fixture::new("delete");
    f.old("temp/a.log", "aaa");
    let engine = f.engine();
    let first = run(&engine);
    f.old("temp/b.log", "bb");
    let second = run(&engine);
    let held = |op: i64| f.base.join(format!("data/holding/{op}"));
    let count = |op: i64| {
        std::fs::read_dir(held(op))
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .path()
                    .extension()
                    .is_some_and(|x| x == "held")
            })
            .count()
    };

    assert!(engine.delete_held(first.id, 1, Mode::AnalyzeOnly).is_err());
    assert!(engine.delete_held(first.id, 2, Mode::Guided).is_err());
    assert_eq!(count(first.id), 1, "refused deletions must delete nothing");

    let done = engine.delete_held(first.id, 1, Mode::Guided).unwrap();
    assert_eq!((done.deleted, done.deleted_bytes, done.held), (1, 3, 0));
    assert_eq!(
        (count(first.id), count(second.id)),
        (0, 1),
        "only the approved clean-up"
    );
    assert_eq!(engine.restore(first.id).unwrap().restored, 0);
}

#[test]
fn an_interrupted_run_is_settled_from_the_disk() {
    let f = Fixture::new("interrupted");
    let a = f.old("temp/a.log", "a");
    let b = f.old("temp/b.log", "b");
    let engine = f.engine();
    let done = run(&engine);
    // As after a crash: the record still says "pending", and only one file had moved.
    let items = engine.items(done.id).unwrap();
    let changes: Vec<_> = items
        .iter()
        .map(|i| (i.id, ItemStatus::Pending, None))
        .collect();
    lock(&engine.journal).update(&changes).unwrap();
    let second = items.iter().find(|i| Path::new(&i.path) == b).unwrap();
    std::fs::rename(engine.held_path(second), &b).unwrap();
    drop(engine);

    let engine = f.engine();
    assert_eq!(
        reasons(&engine, done.id),
        [
            ("a.log".into(), None),
            ("b.log".into(), Some(Reason::Interrupted))
        ]
    );
    assert_eq!(engine.restore(done.id).unwrap().restored, 1);
    assert!(a.exists() && b.exists());
}

#[test]
fn cancelling_stops_before_the_next_file() {
    let f = Fixture::new("cancel");
    let file = f.old("temp/a.log", "a");
    let engine = f.engine();
    let preview = engine.preview(now(), &[]).unwrap();
    engine.progress.cancel.store(true, Ordering::Relaxed);
    let done = engine.execute(&preview.id, now(), Mode::Guided).unwrap();
    assert_eq!((done.held, done.skipped), (0, 1));
    assert_eq!(
        reasons(&engine, done.id),
        [("a.log".into(), Some(Reason::Cancelled))]
    );
    assert!(file.exists());
}

#[test]
fn the_temp_folder_comes_from_windows_not_from_variables() {
    let dir = known_temp_dir().unwrap();
    assert!(dir.ends_with("Temp"), "{dir:?}");
    assert!(dir.to_string_lossy().contains("AppData"), "{dir:?}");
}

// --- Browser and package caches -------------------------------------------------------------

/// A fake local app data folder with a Chrome profile (cache and other data) and an npm cache.
fn cache_fixture(name: &str) -> Fixture {
    let f = Fixture::new(name);
    f.file(
        "local/Google/Chrome/User Data/Default/Cache/Cache_Data/f_000001",
        "cached page",
        0,
        0,
    );
    f.file(
        "local/Google/Chrome/User Data/Default/Code Cache/js/abc",
        "compiled",
        0,
        0,
    );
    f.file(
        "local/Google/Chrome/User Data/Default/Cookies",
        "sign-ins",
        0,
        0,
    );
    f.file(
        "local/Google/Chrome/User Data/Default/Local Storage/leveldb/000003.log",
        "site data",
        0,
        0,
    );
    f.file(
        "local/Google/Chrome/User Data/System Profile/Cache/x",
        "not a user profile",
        0,
        0,
    );
    f.file(
        "local/npm-cache/_cacache/content-v2/sha512/aa/bb",
        "package tarball",
        0,
        0,
    );
    f
}

fn locations(f: &Fixture) -> Vec<caches::CacheLocation> {
    caches::locations(&f.path("local"))
}

fn cache_id(p: &CachePreview, program: &str, label_part: &str) -> String {
    p.caches
        .iter()
        .find(|c| c.program == program && c.label.contains(label_part))
        .unwrap_or_else(|| panic!("{program} {label_part} in {:?}", p.caches))
        .id
        .clone()
}

#[test]
fn only_cache_folders_of_real_profiles_are_listed() {
    let f = cache_fixture("cache-list");
    let labels: Vec<String> = locations(&f)
        .iter()
        .map(|l| format!("{} {}", l.program.name(), l.label))
        .collect();
    assert_eq!(
        labels,
        [
            "Chrome Default profile, Cache",
            "Chrome Default profile, Code Cache",
            "npm Package cache"
        ]
    );
}

#[test]
fn selected_caches_move_and_other_browser_data_stays() {
    let f = cache_fixture("cache-move");
    let engine = f.engine();
    let p = engine.preview_caches(now(), locations(&f), &[]).unwrap();
    let chrome = cache_id(&p, "Chrome", "Cache");
    let entry = p.caches.iter().find(|c| c.id == chrome).unwrap();
    assert_eq!((entry.files, entry.bytes), (1, 11));
    let op = engine
        .execute_caches(
            &p.id,
            std::slice::from_ref(&chrome),
            now(),
            Mode::Guided,
            &[],
        )
        .unwrap();
    assert_eq!((op.held, op.skipped, op.handler.as_str()), (1, 0, "caches"));
    assert!(
        !f.path("local/Google/Chrome/User Data/Default/Cache/Cache_Data/f_000001")
            .exists()
    );
    // Not selected, or not a cache: untouched.
    for kept in [
        "local/Google/Chrome/User Data/Default/Code Cache/js/abc",
        "local/Google/Chrome/User Data/Default/Cookies",
        "local/Google/Chrome/User Data/Default/Local Storage/leveldb/000003.log",
        "local/npm-cache/_cacache/content-v2/sha512/aa/bb",
    ] {
        assert!(f.path(kept).exists(), "{kept}");
    }
    // Restore goes back into the cache folder it came from.
    engine.restore(op.id).unwrap();
    assert_eq!(
        std::fs::read_to_string(
            f.path("local/Google/Chrome/User Data/Default/Cache/Cache_Data/f_000001")
        )
        .unwrap(),
        "cached page"
    );
}

#[test]
fn a_running_program_blocks_its_cache_and_nothing_moves() {
    let f = cache_fixture("cache-running");
    let engine = f.engine();
    let chrome_running = [("chrome.exe".to_string(), String::new())];
    let p = engine
        .preview_caches(now(), locations(&f), &chrome_running)
        .unwrap();
    let chrome = cache_id(&p, "Chrome", "Cache");
    assert!(
        p.caches
            .iter()
            .find(|c| c.id == chrome)
            .unwrap()
            .program_running
    );
    assert!(
        !p.caches
            .iter()
            .find(|c| c.program == "npm")
            .unwrap()
            .program_running
    );
    // Chrome was closed for the review but opened before approval: still refused.
    let p = engine.preview_caches(now(), locations(&f), &[]).unwrap();
    let chrome = cache_id(&p, "Chrome", "Cache");
    let e = engine
        .execute_caches(&p.id, &[chrome], now(), Mode::Guided, &chrome_running)
        .unwrap_err();
    assert!(e.contains("Chrome is running"), "{e}");
    assert!(engine.operations().unwrap().is_empty());
    assert!(
        f.path("local/Google/Chrome/User Data/Default/Cache/Cache_Data/f_000001")
            .exists()
    );
}

#[test]
fn package_tools_are_recognised_by_their_command_line() {
    let p = |name: &str, cmd: &str| vec![(name.to_string(), cmd.to_string())];
    use caches::Program::*;
    assert!(Npm.is_running(&p(
        "node.exe",
        r"node c:\nodejs\node_modules\npm\bin\npm-cli.js install"
    )));
    assert!(!Npm.is_running(&p("node.exe", r"node node_modules\vite\bin\vite.js")));
    assert!(Pip.is_running(&p("python.exe", "python -m pip install x")));
    assert!(Pip.is_running(&p("pip.exe", "")));
    assert!(!Pip.is_running(&p("python.exe", "python app.py")));
    assert!(Yarn.is_running(&p("node.exe", r"node c:\yarn\bin\yarn.js")));
    assert!(!Edge.is_running(&p("msedgewebview2.exe", "")));
}

#[test]
fn cache_approval_rules() {
    let f = cache_fixture("cache-rules");
    let engine = f.engine();
    let p = engine.preview_caches(now(), locations(&f), &[]).unwrap();
    let npm = cache_id(&p, "npm", "Package");
    let e = engine
        .execute_caches(
            &p.id,
            std::slice::from_ref(&npm),
            now(),
            Mode::AnalyzeOnly,
            &[],
        )
        .unwrap_err();
    assert!(e.contains("Analyze Only"));
    // Unknown cache, empty selection, stale list.
    let p = engine.preview_caches(now(), locations(&f), &[]).unwrap();
    assert!(
        engine
            .execute_caches(
                &p.id,
                &["npm:c:\\elsewhere".into()],
                now(),
                Mode::Guided,
                &[]
            )
            .is_err()
    );
    let p = engine.preview_caches(now(), locations(&f), &[]).unwrap();
    assert!(
        engine
            .execute_caches(&p.id, &[], now(), Mode::Guided, &[])
            .is_err()
    );
    let p = engine.preview_caches(now(), locations(&f), &[]).unwrap();
    let late = now() + PREVIEW_VALID_MS + 1;
    assert!(
        engine
            .execute_caches(&p.id, std::slice::from_ref(&npm), late, Mode::Guided, &[])
            .is_err()
    );
    assert!(engine.operations().unwrap().is_empty());
    assert!(
        f.path("local/npm-cache/_cacache/content-v2/sha512/aa/bb")
            .exists()
    );
}

#[test]
fn cache_files_added_or_changed_after_review_are_not_moved() {
    let f = cache_fixture("cache-changed");
    let engine = f.engine();
    let p = engine.preview_caches(now(), locations(&f), &[]).unwrap();
    let npm = cache_id(&p, "npm", "Package");
    let added = f.file("local/npm-cache/_cacache/new-after-review", "new", 0, 0);
    std::fs::write(
        f.path("local/npm-cache/_cacache/content-v2/sha512/aa/bb"),
        "rewritten, longer",
    )
    .unwrap();
    let op = engine
        .execute_caches(&p.id, &[npm], now(), Mode::Guided, &[])
        .unwrap();
    assert_eq!((op.held, op.skipped), (0, 1));
    assert!(added.exists());
    assert_eq!(reasons(&engine, op.id)[0].1, Some(Reason::Changed));
}

#[test]
fn links_inside_a_cache_are_not_followed() {
    let f = cache_fixture("cache-link");
    let outside = f.old("outside/precious.txt", "keep me");
    f.junction("local/npm-cache/_cacache/escape", "outside");
    let engine = f.engine();
    let p = engine.preview_caches(now(), locations(&f), &[]).unwrap();
    let npm = p.caches.iter().find(|c| c.program == "npm").unwrap();
    assert_eq!((npm.files, npm.links), (1, 1));
    let op = engine
        .execute_caches(
            &p.id,
            std::slice::from_ref(&npm.id),
            now(),
            Mode::Guided,
            &[],
        )
        .unwrap();
    assert_eq!(op.held, 1);
    assert!(outside.exists());
    // Deleting for good needs the exact count, as for temp files.
    assert!(engine.delete_held(op.id, 2, Mode::Guided).is_err());
    let gone = engine.delete_held(op.id, 1, Mode::Guided).unwrap();
    assert_eq!(gone.deleted, 1);
    assert!(outside.exists());
}
