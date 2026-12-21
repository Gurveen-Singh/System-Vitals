//! Safety tests. They use a throwaway registry key under the current user and a throwaway
//! folder; the real Run and StartupApproved keys are never opened for writing.
use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);
const NOW: i64 = 1_800_000_000_000;

struct Fx {
    key: String,
    base: PathBuf,
    // Declared before the guard: fields drop in order, so the database is closed before
    // its folder is removed.
    changes: StartupChanges,
    _guard: Guard,
}

/// Removes the throwaway key and folder after the test.
struct Guard {
    key: String,
    base: PathBuf,
}

impl Fx {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let id = format!("sv-test-{}-{n}", std::process::id());
        let key = format!(r"Software\{id}");
        let base = std::env::temp_dir().join(format!("sv-fix-{}-startup-{n}", std::process::id()));
        std::fs::create_dir_all(base.join("startup")).unwrap();
        std::fs::create_dir_all(base.join("machine-startup")).unwrap();
        let at = Locations::under(&key, base.join("startup"));
        let changes = StartupChanges::open(&base.join("ops.db"), at).unwrap();
        let _guard = Guard {
            key: key.clone(),
            base: base.clone(),
        };
        Self {
            key,
            base,
            changes,
            _guard,
        }
    }

    fn run(&self) -> String {
        format!(r"{}\Run", self.key)
    }
    fn approved_run(&self) -> String {
        format!(r"{}\ApprovedRun", self.key)
    }
    fn approved_folder(&self) -> String {
        format!(r"{}\ApprovedFolder", self.key)
    }

    fn add_run(&self, name: &str, command: &str) {
        self.add_string(&self.run(), name, command);
    }

    /// A Run entry for all users (a throwaway key standing in for HKLM).
    fn add_machine_run(&self, which: &str, name: &str, command: &str) {
        self.add_string(&format!(r"{}\Machine\{which}", self.key), name, command);
    }

    fn machine_switch(&self, which: &str, name: &str) -> Option<Vec<u8>> {
        read_switch(&format!(r"{}\Machine\{which}", self.key), name).unwrap()
    }

    fn add_string(&self, key: &str, name: &str, command: &str) {
        let (p, n) = (wide(key), wide(name));
        let data: Vec<u8> = wide(command).iter().flat_map(|u| u.to_le_bytes()).collect();
        let mut key = HKEY::default();
        // SAFETY: buffers outlive the calls; the key is closed.
        unsafe {
            let r = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(p.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut key,
                None,
            );
            assert_eq!(r, ERROR_SUCCESS);
            let r = RegSetValueExW(key, PCWSTR(n.as_ptr()), None, REG_SZ, Some(&data));
            let _ = RegCloseKey(key);
            assert_eq!(r, ERROR_SUCCESS);
        }
    }

    fn add_shortcut(&self, file: &str) -> PathBuf {
        let p = self.base.join("startup").join(file);
        std::fs::write(&p, b"shortcut stand-in").unwrap();
        p
    }

    fn run_switch(&self, name: &str) -> Option<Vec<u8>> {
        read_switch(&self.approved_run(), name).unwrap()
    }
    fn folder_switch(&self, name: &str) -> Option<Vec<u8>> {
        read_switch(&self.approved_folder(), name).unwrap()
    }

    fn off(&self, name: &str) -> Result<StartupChange, String> {
        let p = self.changes.preview(StartupSource::RunKeyUser, name)?;
        self.changes.turn_off(
            StartupSource::RunKeyUser,
            name,
            &p.fingerprint,
            NOW,
            Mode::Guided,
        )
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let p = wide(&self.key);
        // SAFETY: the buffer outlives the call; the key is this test's own.
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(p.as_ptr()));
        }
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

#[test]
fn turning_off_writes_windows_own_switch_and_records_the_old_one() {
    let fx = Fx::new();
    fx.add_run("Helper", r"C:\Tools\helper.exe --tray");
    let other = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    write_value(&fx.approved_run(), "Other", &other).unwrap();

    let change = fx.off("Helper").unwrap();
    assert_eq!(change.status, ChangeStatus::TurnedOff);
    let now = fx.run_switch("Helper").unwrap();
    assert_eq!(now, off_bytes(NOW));
    assert_eq!(now.len(), 12);
    assert!(!switch_is_on(Some(&now)));
    // Nothing else changed: the Run entry and other programs' switches.
    assert_eq!(fx.run_switch("Other").unwrap(), other);
    let run = winreg::values(HKEY_CURRENT_USER, &fx.run()).unwrap();
    assert_eq!(run.len(), 1);
    assert_eq!(winreg::text(&run[0].2), r"C:\Tools\helper.exe --tray");
}

#[test]
fn analyze_only_changes_nothing() {
    let fx = Fx::new();
    fx.add_run("Helper", "helper.exe");
    let p = fx
        .changes
        .preview(StartupSource::RunKeyUser, "Helper")
        .unwrap();
    let r = fx.changes.turn_off(
        StartupSource::RunKeyUser,
        "Helper",
        &p.fingerprint,
        NOW,
        Mode::AnalyzeOnly,
    );
    assert!(r.unwrap_err().contains("Analyze Only"));
    assert_eq!(fx.run_switch("Helper"), None);
    assert!(fx.changes.list().unwrap().is_empty());
}

#[test]
fn a_changed_command_after_review_is_refused() {
    let fx = Fx::new();
    fx.add_run("Helper", "helper.exe");
    let p = fx
        .changes
        .preview(StartupSource::RunKeyUser, "Helper")
        .unwrap();
    fx.add_run("Helper", "something-else.exe");
    let r = fx.changes.turn_off(
        StartupSource::RunKeyUser,
        "Helper",
        &p.fingerprint,
        NOW,
        Mode::Guided,
    );
    assert!(r.unwrap_err().contains("changed after you reviewed"));
    assert_eq!(fx.run_switch("Helper"), None);
    assert!(fx.changes.list().unwrap().is_empty());
}

#[test]
fn missing_entries_and_items_already_off_are_refused() {
    let fx = Fx::new();
    assert!(
        fx.changes
            .preview(StartupSource::RunKeyUser, "Nope")
            .is_err()
    );
    // Items for all users need the helper; without it nothing is written.
    fx.add_machine_run("Run", "Vendor", "tray.exe");
    let e = fx
        .off_machine(StartupSource::RunKeyMachine, "Vendor")
        .unwrap_err();
    assert!(e.contains("Could not turn it off"), "{e}");
    assert_eq!(fx.machine_switch("ApprovedRun", "Vendor"), None);
    fx.add_run("Helper", "helper.exe");
    fx.off("Helper").unwrap();
    let again = fx.changes.preview(StartupSource::RunKeyUser, "Helper");
    assert!(again.unwrap_err().contains("already turned off"));
    // The failed attempt for all users is in the record too.
    assert_eq!(fx.changes.list().unwrap().len(), 2);
}

#[test]
fn turning_back_on_restores_the_exact_earlier_bytes() {
    let fx = Fx::new();
    fx.add_run("Helper", "helper.exe");
    let earlier = [6, 0, 0, 0, 9, 9, 9, 9, 9, 9, 9, 9];
    write_value(&fx.approved_run(), "Helper", &earlier).unwrap();
    let change = fx.off("Helper").unwrap();
    assert_ne!(fx.run_switch("Helper").unwrap(), earlier);

    let back = fx.changes.turn_on(change.id).unwrap();
    assert_eq!(back.status, ChangeStatus::TurnedOn);
    assert_eq!(fx.run_switch("Helper").unwrap(), earlier);
}

#[test]
fn turning_back_on_removes_the_entry_when_there_was_none() {
    let fx = Fx::new();
    fx.add_run("Helper", "helper.exe");
    let change = fx.off("Helper").unwrap();
    assert!(fx.run_switch("Helper").is_some());
    fx.changes.turn_on(change.id).unwrap();
    assert_eq!(fx.run_switch("Helper"), None);
    // The record cannot be used twice.
    assert!(fx.changes.turn_on(change.id).is_err());
}

#[test]
fn something_turned_on_elsewhere_is_left_alone() {
    let fx = Fx::new();
    fx.add_run("Helper", "helper.exe");
    let change = fx.off("Helper").unwrap();
    // The owner turned it on in Task Manager, which writes its own bytes.
    let theirs = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    write_value(&fx.approved_run(), "Helper", &theirs).unwrap();
    let back = fx.changes.turn_on(change.id).unwrap();
    assert_eq!(back.status, ChangeStatus::TurnedOn);
    assert_eq!(fx.run_switch("Helper").unwrap(), theirs);
}

#[test]
fn startup_folder_items_use_their_own_switch_and_file_name() {
    let fx = Fx::new();
    let file = fx.add_shortcut("Notes App.lnk");
    let p = fx
        .changes
        .preview(StartupSource::StartupFolderUser, "Notes App")
        .unwrap();
    assert_eq!(p.details, file.to_string_lossy());
    fx.changes
        .turn_off(
            StartupSource::StartupFolderUser,
            "Notes App",
            &p.fingerprint,
            NOW,
            Mode::Guided,
        )
        .unwrap();
    // The switch is named after the file, with its extension; the shortcut itself stays.
    assert!(!switch_is_on(fx.folder_switch("Notes App.lnk").as_deref()));
    assert!(file.exists());
    assert_eq!(fx.run_switch("Notes App"), None);
}

#[test]
fn a_shortcut_replaced_after_review_is_refused() {
    let fx = Fx::new();
    let file = fx.add_shortcut("Notes.lnk");
    let p = fx
        .changes
        .preview(StartupSource::StartupFolderUser, "Notes")
        .unwrap();
    std::fs::write(&file, b"a different, longer shortcut").unwrap();
    let r = fx.changes.turn_off(
        StartupSource::StartupFolderUser,
        "Notes",
        &p.fingerprint,
        NOW,
        Mode::Guided,
    );
    assert!(r.is_err());
    assert_eq!(fx.folder_switch("Notes.lnk"), None);
}

#[test]
fn a_run_interrupted_before_the_write_is_recorded_as_failed() {
    let fx = Fx::new();
    fx.add_run("Helper", "helper.exe");
    // The record was written, the process died before the switch was.
    let id = fx
        .changes
        .begin(
            NOW,
            StartupSource::RunKeyUser,
            "Helper",
            "Helper",
            None,
            None,
            &off_bytes(NOW),
        )
        .unwrap();
    let again = StartupChanges::open(&fx.base.join("ops.db"), fx.changes.at.clone()).unwrap();
    let c = again.change(id).unwrap();
    assert_eq!(c.status, ChangeStatus::Failed);
    assert_eq!(c.reason, Some(ChangeReason::Interrupted));
    assert_eq!(fx.run_switch("Helper"), None);
}

#[test]
fn a_run_interrupted_after_the_write_is_recorded_as_off_and_can_be_undone() {
    let fx = Fx::new();
    fx.add_run("Helper", "helper.exe");
    let written = off_bytes(NOW);
    let id = fx
        .changes
        .begin(
            NOW,
            StartupSource::RunKeyUser,
            "Helper",
            "Helper",
            None,
            None,
            &written,
        )
        .unwrap();
    write_value(&fx.approved_run(), "Helper", &written).unwrap();
    let again = StartupChanges::open(&fx.base.join("ops.db"), fx.changes.at.clone()).unwrap();
    assert_eq!(again.change(id).unwrap().status, ChangeStatus::TurnedOff);
    again.turn_on(id).unwrap();
    assert_eq!(fx.run_switch("Helper"), None);
}

#[test]
fn the_off_value_matches_what_the_collector_reads_as_off() {
    // 3 + FILETIME, as Windows writes it; any odd first byte reads as off.
    let v = off_bytes(NOW);
    assert_eq!(&v[..4], &[3, 0, 0, 0]);
    assert!(!switch_is_on(Some(&v)));
    assert!(switch_is_on(Some(&[2, 0, 0, 0])));
    assert!(switch_is_on(Some(&[6, 0, 0, 0])));
    assert!(switch_is_on(None));
    // 2026-12-17 as a FILETIME is after 2020.
    let ticks = u64::from_le_bytes(v[4..12].try_into().unwrap());
    assert!(ticks > 132_000_000_000_000_000);
}

#[test]
fn measurements_from_before_the_change_are_kept_with_it() {
    let fx = Fx::new();
    fx.add_run("Helper", "helper.exe");
    let change = fx.off("Helper").unwrap();
    assert_eq!(change.before, None);
    let before = StartupBefore {
        running: true,
        mem_bytes: Some(300 << 20),
        avg_cpu_percent: Some(2.5),
        sign_in_ms: Some(41_000),
    };
    fx.changes.record_before(change.id, &before).unwrap();
    assert_eq!(fx.changes.list().unwrap()[0].before, Some(before));
    // Still there after reopening, and after turning back on.
    let again = StartupChanges::open(&fx.base.join("ops.db"), fx.changes.at.clone()).unwrap();
    assert_eq!(again.turn_on(change.id).unwrap().before, Some(before));
}

/// Stands in for the administrator helper: runs the helper's own checks and writes against the
/// throwaway keys, or behaves as if the Windows prompt was declined.
struct FakeHelper {
    at: Locations,
    declined: bool,
}

impl MachineWriter for FakeHelper {
    fn set(&self, key: MachineKey, name: &str, data: Option<&[u8]>) -> Result<(), MachineError> {
        if self.declined {
            return Err(MachineError::Declined);
        }
        apply_machine_switch(&self.at, key, name, data).map_err(MachineError::Failed)
    }
}

impl Fx {
    fn with_helper(&self, declined: bool) {
        self.changes.set_machine_writer(Box::new(FakeHelper {
            at: self.changes.at.clone(),
            declined,
        }));
    }

    fn off_machine(&self, source: StartupSource, name: &str) -> Result<StartupChange, String> {
        let p = self.changes.preview(source, name)?;
        assert!(p.handler.requires_admin);
        self.changes
            .turn_off(source, name, &p.fingerprint, NOW, Mode::Guided)
    }
}

#[test]
fn items_for_all_users_go_through_the_helper_and_come_back() {
    let fx = Fx::new();
    fx.with_helper(false);
    fx.add_machine_run("Run", "Vendor", r"C:\Vendor\tray.exe");
    let c = fx
        .off_machine(StartupSource::RunKeyMachine, "Vendor")
        .unwrap();
    assert_eq!(c.status, ChangeStatus::TurnedOff);
    assert_eq!(
        fx.machine_switch("ApprovedRun", "Vendor"),
        Some(off_bytes(NOW))
    );
    // Nothing written to the user's own switches.
    assert_eq!(fx.run_switch("Vendor"), None);
    fx.changes.turn_on(c.id).unwrap();
    assert_eq!(fx.machine_switch("ApprovedRun", "Vendor"), None);
}

#[test]
fn thirty_two_bit_entries_use_their_own_switch() {
    let fx = Fx::new();
    fx.with_helper(false);
    fx.add_machine_run("Run32", "Old", "old.exe");
    fx.off_machine(StartupSource::RunKeyMachine, "Old").unwrap();
    assert!(fx.machine_switch("ApprovedRun32", "Old").is_some());
    assert_eq!(fx.machine_switch("ApprovedRun", "Old"), None);
    // The same name in both keys is ambiguous: refused.
    fx.add_machine_run("Run", "Both", "a.exe");
    fx.add_machine_run("Run32", "Both", "b.exe");
    assert!(
        fx.changes
            .preview(StartupSource::RunKeyMachine, "Both")
            .is_err()
    );
}

#[test]
fn a_declined_prompt_changes_nothing_and_is_recorded() {
    let fx = Fx::new();
    fx.with_helper(true);
    fx.add_machine_run("Run", "Vendor", "tray.exe");
    let e = fx
        .off_machine(StartupSource::RunKeyMachine, "Vendor")
        .unwrap_err();
    assert!(e.contains("declined"), "{e}");
    assert_eq!(fx.machine_switch("ApprovedRun", "Vendor"), None);
    let c = &fx.changes.list().unwrap()[0];
    assert_eq!(
        (c.status, c.reason),
        (ChangeStatus::Failed, Some(ChangeReason::Declined))
    );
}

#[test]
fn all_users_startup_folder_items_use_the_shared_folder() {
    let fx = Fx::new();
    fx.with_helper(false);
    std::fs::write(fx.base.join("machine-startup").join("Updater.lnk"), b"x").unwrap();
    fx.off_machine(StartupSource::StartupFolderAllUsers, "Updater")
        .unwrap();
    assert!(fx.machine_switch("ApprovedFolder", "Updater.lnk").is_some());
}

#[test]
fn the_helper_writes_only_switches_of_real_entries() {
    let fx = Fx::new();
    let at = fx.changes.at.clone();
    fx.add_machine_run("Run", "Vendor", "tray.exe");
    let off = off_bytes(NOW);
    // Not an entry, wrong key, oversized or empty value, a path instead of a file name.
    assert!(apply_machine_switch(&at, MachineKey::Run, "Other", Some(&off)).is_err());
    assert!(apply_machine_switch(&at, MachineKey::Run32, "Vendor", Some(&off)).is_err());
    assert!(apply_machine_switch(&at, MachineKey::Run, "Vendor", Some(&[3; 65])).is_err());
    assert!(apply_machine_switch(&at, MachineKey::Run, "Vendor", Some(&[])).is_err());
    assert!(
        apply_machine_switch(&at, MachineKey::StartupFolder, r"..\ops.db", Some(&off)).is_err()
    );
    assert_eq!(fx.machine_switch("ApprovedRun", "Vendor"), None);
    assert!(apply_machine_switch(&at, MachineKey::Run, "Vendor", Some(&off)).is_ok());
    assert_eq!(fx.machine_switch("ApprovedRun", "Vendor"), Some(off));
}

#[test]
fn tasks_and_services_are_refused() {
    let fx = Fx::new();
    for s in [StartupSource::ScheduledTask, StartupSource::Service] {
        assert!(fx.changes.preview(s, "Anything").is_err());
    }
}
