//! Turning a startup program off, and back on.
//!
//! This uses the per-user switch that Task Manager's Startup tab uses (the `StartupApproved`
//! registry keys). It deletes nothing: the program stays installed, its Run entry or shortcut
//! is untouched, and a program that is already running keeps running. The signed-in user's
//! items are switched directly; items for all users need administrator rights, so their
//! switch is written by the administrator helper (`MachineWriter`, docs/elevation-plan.md).
//!
//! The previous state of the switch is saved before it is changed, so turning back on restores
//! it exactly, including "no entry".
use super::journal::{from_text, to_text};
use super::{HandlerInfo, lock, require_guided};
use crate::settings::Mode;
use crate::startup::{StartupSource, switch_is_on};
use crate::winreg::{self, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::RwLock;
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;
use windows::core::PCWSTR;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_RUN: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const APPROVED_FOLDER: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";
const STARTUP_FOLDER: &str = r"Microsoft\Windows\Start Menu\Programs\Startup";
const RUN_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_RUN_32: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32";
const HANDLER: &str = "startupItemOff";
/// Earlier switch values put back by the helper are at most this long (Windows writes 12).
const MAX_SWITCH_BYTES: usize = 64;

/// Which registry hive a switch lives in. Tests use the current user's hive for both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Root {
    CurrentUser,
    LocalMachine,
}

impl Root {
    fn hkey(self) -> HKEY {
        match self {
            Root::CurrentUser => HKEY_CURRENT_USER,
            Root::LocalMachine => HKEY_LOCAL_MACHINE,
        }
    }
}

/// The three machine-wide switches. The administrator helper accepts only these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MachineKey {
    Run,
    Run32,
    StartupFolder,
}

impl MachineKey {
    pub fn as_str(self) -> &'static str {
        match self {
            MachineKey::Run => "run",
            MachineKey::Run32 => "run32",
            MachineKey::StartupFolder => "folder",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "run" => Some(MachineKey::Run),
            "run32" => Some(MachineKey::Run32),
            "folder" => Some(MachineKey::StartupFolder),
            _ => None,
        }
    }
}

/// Why a machine-wide switch could not be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MachineError {
    /// The owner said no to the Windows administrator prompt.
    Declined,
    Failed(String),
}

/// Writes machine-wide switches. The real one starts the administrator helper; nothing is
/// written without the Windows prompt being accepted.
pub trait MachineWriter: Send + Sync {
    /// Sets (`Some`) or removes (`None`) the switch `name` of `key`.
    fn set(&self, key: MachineKey, name: &str, data: Option<&[u8]>) -> Result<(), MachineError>;
}

/// Used until the app installs the helper-backed writer.
struct NoMachineWriter;

impl MachineWriter for NoMachineWriter {
    fn set(&self, _: MachineKey, _: &str, _: Option<&[u8]>) -> Result<(), MachineError> {
        Err(MachineError::Failed(
            "the administrator helper is not available".into(),
        ))
    }
}

pub const STARTUP_ITEM_OFF_ALL_USERS: HandlerInfo = HandlerInfo {
    id: "startupItemOffAllUsers",
    title: "Turn off a startup program for all users",
    changes: "Tells Windows not to start this program when anyone signs in (the switch on Task Manager's Startup tab). Windows asks for administrator permission. Nothing is deleted or uninstalled, and a program that is already running keeps running.",
    undoable: true,
    requires_admin: true,
};

pub const STARTUP_ITEM_OFF: HandlerInfo = HandlerInfo {
    id: HANDLER,
    title: "Turn off a startup program",
    changes: "Tells Windows not to start this program when you sign in (the switch on Task Manager's Startup tab). Nothing is deleted or uninstalled, and a program that is already running keeps running.",
    undoable: true,
    requires_admin: false,
};

/// Where the switches and the items live. Tests point it at throwaway keys and folders.
#[derive(Clone)]
pub struct Locations {
    run: String,
    approved_run: String,
    approved_folder: String,
    startup_folder: Option<PathBuf>,
    machine_root: Root,
    machine_run: String,
    machine_run32: String,
    machine_approved_run: String,
    machine_approved_run32: String,
    machine_approved_folder: String,
    machine_folder: Option<PathBuf>,
}

impl Locations {
    pub fn system() -> Self {
        Self {
            run: RUN.into(),
            approved_run: APPROVED_RUN.into(),
            approved_folder: APPROVED_FOLDER.into(),
            startup_folder: std::env::var_os("APPDATA")
                .map(|a| PathBuf::from(a).join(STARTUP_FOLDER)),
            machine_root: Root::LocalMachine,
            machine_run: RUN.into(),
            machine_run32: RUN_32.into(),
            machine_approved_run: APPROVED_RUN.into(),
            machine_approved_run32: APPROVED_RUN_32.into(),
            machine_approved_folder: APPROVED_FOLDER.into(),
            machine_folder: std::env::var_os("ProgramData")
                .map(|a| PathBuf::from(a).join(STARTUP_FOLDER)),
        }
    }

    fn machine_approved(&self, key: MachineKey) -> &str {
        match key {
            MachineKey::Run => &self.machine_approved_run,
            MachineKey::Run32 => &self.machine_approved_run32,
            MachineKey::StartupFolder => &self.machine_approved_folder,
        }
    }

    #[cfg(test)]
    pub fn under(key: &str, folder: PathBuf) -> Self {
        Self {
            run: format!(r"{key}\Run"),
            approved_run: format!(r"{key}\ApprovedRun"),
            approved_folder: format!(r"{key}\ApprovedFolder"),
            machine_folder: Some(folder.with_file_name("machine-startup")),
            startup_folder: Some(folder),
            machine_root: Root::CurrentUser,
            machine_run: format!(r"{key}\Machine\Run"),
            machine_run32: format!(r"{key}\Machine\Run32"),
            machine_approved_run: format!(r"{key}\Machine\ApprovedRun"),
            machine_approved_run32: format!(r"{key}\Machine\ApprovedRun32"),
            machine_approved_folder: format!(r"{key}\Machine\ApprovedFolder"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum ChangeStatus {
    /// Written to the record before the switch is touched.
    Pending,
    TurnedOff,
    TurnedOn,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum ChangeReason {
    AccessDenied,
    Interrupted,
    /// The switch did not read back as written.
    NotVerified,
    /// The Windows administrator prompt was declined.
    Declined,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct StartupPreview {
    pub handler: HandlerInfo,
    pub source: StartupSource,
    pub name: String,
    /// The command, or the shortcut's path, that Windows would no longer start.
    pub details: String,
    /// Identifies what was reviewed; the change is refused if it no longer matches.
    pub fingerprint: String,
}

/// Measurements taken when a program was turned off, to compare with after the next sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct StartupBefore {
    /// Whether the program was running then.
    pub running: bool,
    pub mem_bytes: Option<u64>,
    pub avg_cpu_percent: Option<f64>,
    /// Median time from sign-in to startup programs, over the last measured sign-ins.
    pub sign_in_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct StartupChange {
    pub id: i64,
    pub created_ms: i64,
    pub source: StartupSource,
    pub name: String,
    pub status: ChangeStatus,
    pub reason: Option<ChangeReason>,
    /// `None` for changes made before measurements were recorded.
    pub before: Option<StartupBefore>,
}

pub struct StartupChanges {
    conn: Mutex<Connection>,
    at: Locations,
    machine: RwLock<Box<dyn MachineWriter>>,
    /// Held while a change is made: one at a time.
    busy: Mutex<()>,
}

fn db(e: rusqlite::Error) -> String {
    format!("the change record could not be written or read: {e}")
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn reason_of(e: WIN32_ERROR) -> ChangeReason {
    if e == ERROR_ACCESS_DENIED {
        ChangeReason::AccessDenied
    } else {
        ChangeReason::Failed
    }
}

fn explain(reason: ChangeReason) -> &'static str {
    match reason {
        ChangeReason::AccessDenied => "Windows denied access to the switch",
        ChangeReason::Interrupted => "it was interrupted",
        ChangeReason::NotVerified => "the switch did not read back as written",
        ChangeReason::Declined => "the Windows administrator prompt was declined",
        ChangeReason::Failed => "Windows reported an error",
    }
}

/// What Windows itself writes when a program is turned off: 3, then the time as a FILETIME.
fn off_bytes(now_ms: i64) -> Vec<u8> {
    let ticks = (now_ms.max(0) as u64) * 10_000 + 116_444_736_000_000_000;
    let mut v = vec![3, 0, 0, 0];
    v.extend_from_slice(&ticks.to_le_bytes());
    v
}

#[cfg(test)]
fn write_value(path: &str, name: &str, data: &[u8]) -> Result<(), WIN32_ERROR> {
    write_value_in(Root::CurrentUser, path, name, data)
}

fn write_value_in(root: Root, path: &str, name: &str, data: &[u8]) -> Result<(), WIN32_ERROR> {
    let (p, n) = (wide(path), wide(name));
    let mut key = HKEY::default();
    // SAFETY: the buffers outlive the calls; the key is closed before returning.
    unsafe {
        let r = RegCreateKeyExW(
            root.hkey(),
            PCWSTR(p.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            None,
            &mut key,
            None,
        );
        if r != ERROR_SUCCESS {
            return Err(r);
        }
        let r = RegSetValueExW(key, PCWSTR(n.as_ptr()), None, REG_BINARY, Some(data));
        let _ = RegCloseKey(key);
        if r != ERROR_SUCCESS {
            return Err(r);
        }
    }
    Ok(())
}

/// Removes a value; a value or key that is not there counts as done.
fn delete_value_in(root: Root, path: &str, name: &str) -> Result<(), WIN32_ERROR> {
    let (p, n) = (wide(path), wide(name));
    let mut key = HKEY::default();
    // SAFETY: the buffers outlive the calls; the key is closed before returning.
    unsafe {
        let r = RegOpenKeyExW(
            root.hkey(),
            PCWSTR(p.as_ptr()),
            None,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            &mut key,
        );
        if r == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if r != ERROR_SUCCESS {
            return Err(r);
        }
        let r = RegDeleteValueW(key, PCWSTR(n.as_ptr()));
        let _ = RegCloseKey(key);
        if r != ERROR_SUCCESS && r != ERROR_FILE_NOT_FOUND {
            return Err(r);
        }
    }
    Ok(())
}

/// The switch as stored, or `None` if there is no entry for the name.
#[cfg(test)]
fn read_switch(path: &str, name: &str) -> Result<Option<Vec<u8>>, String> {
    read_switch_in(Root::CurrentUser, path, name)
}

fn read_switch_in(root: Root, path: &str, name: &str) -> Result<Option<Vec<u8>>, String> {
    let all = winreg::values(root.hkey(), path)
        .map_err(|e| format!("could not read the startup switches (error {})", e.0))?;
    Ok(all
        .into_iter()
        .find(|(n, _, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, _, data)| data))
}

/// An item as it is right now.
struct Found {
    /// Name of its entry in the switch key.
    switch_name: String,
    root: Root,
    switch_path: String,
    /// Set for items for all users, whose switch the helper writes.
    machine_key: Option<MachineKey>,
    details: String,
    fingerprint: String,
}

impl StartupChanges {
    pub fn open(db_path: &Path, at: Locations) -> Result<Self, String> {
        let conn = Connection::open(db_path).map_err(db)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=FULL;
             CREATE TABLE IF NOT EXISTS startup_changes (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               created_ms INTEGER NOT NULL,
               source TEXT NOT NULL,
               name TEXT NOT NULL,
               switch_name TEXT NOT NULL,
               previous BLOB,
               written BLOB NOT NULL,
               status TEXT NOT NULL,
               reason TEXT
             );",
        )
        .map_err(db)?;
        // Added later: records made before have no measurements.
        let has_before: bool = conn
            .prepare(
                "SELECT 1 FROM pragma_table_info('startup_changes') WHERE name = 'before_json'",
            )
            .and_then(|mut st| st.exists([]))
            .map_err(db)?;
        if !has_before {
            conn.execute_batch("ALTER TABLE startup_changes ADD COLUMN before_json TEXT")
                .map_err(db)?;
        }
        // Added with items for all users: which machine-wide switch (run, run32, folder).
        let has_key: bool = conn
            .prepare("SELECT 1 FROM pragma_table_info('startup_changes') WHERE name = 'switch_key'")
            .and_then(|mut st| st.exists([]))
            .map_err(db)?;
        if !has_key {
            conn.execute_batch("ALTER TABLE startup_changes ADD COLUMN switch_key TEXT")
                .map_err(db)?;
        }
        let s = Self {
            conn: Mutex::new(conn),
            at,
            machine: RwLock::new(Box::new(NoMachineWriter)),
            busy: Mutex::new(()),
        };
        s.reconcile()?;
        Ok(s)
    }

    /// Where an item's switch lives: (hive, key path, machine key for the helper).
    fn switch_of(
        &self,
        source: StartupSource,
        machine_key: Option<MachineKey>,
    ) -> Option<(Root, String, Option<MachineKey>)> {
        match (source, machine_key) {
            (StartupSource::RunKeyUser, _) => {
                Some((Root::CurrentUser, self.at.approved_run.clone(), None))
            }
            (StartupSource::StartupFolderUser, _) => {
                Some((Root::CurrentUser, self.at.approved_folder.clone(), None))
            }
            (StartupSource::RunKeyMachine | StartupSource::StartupFolderAllUsers, Some(k)) => {
                Some((
                    self.at.machine_root,
                    self.at.machine_approved(k).into(),
                    Some(k),
                ))
            }
            _ => None,
        }
    }

    /// The Run entry named `name` in `path` of `root`: (value name, command), if exactly one.
    fn run_entry(root: Root, path: &str, name: &str) -> Result<Option<(String, String)>, String> {
        let all = winreg::values(root.hkey(), path)
            .map_err(|e| format!("could not read the Run key (error {})", e.0))?;
        let mut hits = all.into_iter().filter(|(n, kind, _)| {
            n.eq_ignore_ascii_case(name) && (*kind == REG_SZ.0 || *kind == REG_EXPAND_SZ.0)
        });
        let Some((value, _, data)) = hits.next() else {
            return Ok(None);
        };
        if hits.next().is_some() {
            return Err("More than one entry has that name; nothing was changed.".into());
        }
        Ok(Some((value, winreg::text(&data))))
    }

    /// The shortcut named `name` in a Startup folder: (file name, path, fingerprint).
    fn folder_entry(
        folder: Option<&PathBuf>,
        name: &str,
    ) -> Result<(String, String, String), String> {
        let folder = folder.ok_or("The Startup folder could not be located.")?;
        let entries = std::fs::read_dir(folder)
            .map_err(|e| format!("could not read the Startup folder: {e}"))?;
        let mut hits: Vec<_> = entries
            .flatten()
            .filter(|e| {
                let file = e.file_name().to_string_lossy().into_owned();
                file.trim_end_matches(".lnk").eq_ignore_ascii_case(name)
                    && e.file_type().is_ok_and(|t| t.is_file())
            })
            .collect();
        let entry = hits.pop().ok_or("That startup entry no longer exists.")?;
        if !hits.is_empty() {
            return Err("More than one entry has that name; nothing was changed.".into());
        }
        let meta = entry
            .metadata()
            .map_err(|e| format!("could not read the shortcut: {e}"))?;
        let path = entry.path().to_string_lossy().into_owned();
        let modified = super::files_time_ms(meta.modified()).unwrap_or(0);
        let fingerprint = format!("folder:{path}|{}|{modified}", meta.len());
        Ok((
            entry.file_name().to_string_lossy().into_owned(),
            path,
            fingerprint,
        ))
    }

    /// The item named `name` of this source, as it is now.
    fn find(&self, source: StartupSource, name: &str) -> Result<Found, String> {
        match source {
            StartupSource::RunKeyUser => {
                let (value, command) = Self::run_entry(Root::CurrentUser, &self.at.run, name)?
                    .ok_or("That startup entry no longer exists.")?;
                Ok(Found {
                    switch_name: value,
                    root: Root::CurrentUser,
                    switch_path: self.at.approved_run.clone(),
                    machine_key: None,
                    fingerprint: format!("run:{command}"),
                    details: command,
                })
            }
            StartupSource::StartupFolderUser => {
                let (file, path, fingerprint) =
                    Self::folder_entry(self.at.startup_folder.as_ref(), name)?;
                Ok(Found {
                    switch_name: file,
                    root: Root::CurrentUser,
                    switch_path: self.at.approved_folder.clone(),
                    machine_key: None,
                    fingerprint,
                    details: path,
                })
            }
            StartupSource::RunKeyMachine => {
                let root = self.at.machine_root;
                let in64 = Self::run_entry(root, &self.at.machine_run, name)?;
                let in32 = Self::run_entry(root, &self.at.machine_run32, name)?;
                let (key, (value, command)) = match (in64, in32) {
                    (Some(e), None) => (MachineKey::Run, e),
                    (None, Some(e)) => (MachineKey::Run32, e),
                    (Some(_), Some(_)) => {
                        return Err(
                            "More than one entry has that name; nothing was changed.".into()
                        );
                    }
                    (None, None) => return Err("That startup entry no longer exists.".into()),
                };
                Ok(Found {
                    switch_name: value,
                    root,
                    switch_path: self.at.machine_approved(key).into(),
                    machine_key: Some(key),
                    fingerprint: format!("{}:{command}", key.as_str()),
                    details: command,
                })
            }
            StartupSource::StartupFolderAllUsers => {
                let (file, path, fingerprint) =
                    Self::folder_entry(self.at.machine_folder.as_ref(), name)?;
                Ok(Found {
                    switch_name: file,
                    root: self.at.machine_root,
                    switch_path: self.at.machine_approved_folder.clone(),
                    machine_key: Some(MachineKey::StartupFolder),
                    fingerprint,
                    details: path,
                })
            }
            StartupSource::ScheduledTask | StartupSource::Service => {
                Err("Scheduled tasks and services cannot be changed from System Vitals yet.".into())
            }
        }
    }

    /// Writes (`Some`) or removes (`None`) a switch: directly for the user's own items, through
    /// the administrator helper for items for all users.
    fn write(
        &self,
        root: Root,
        path: &str,
        machine_key: Option<MachineKey>,
        name: &str,
        data: Option<&[u8]>,
    ) -> Result<(), ChangeReason> {
        match machine_key {
            Some(key) => {
                let writer = self.machine.read().unwrap_or_else(|e| e.into_inner());
                writer.set(key, name, data).map_err(|e| match e {
                    MachineError::Declined => ChangeReason::Declined,
                    MachineError::Failed(msg) => {
                        log::warn!("administrator helper: {}", msg.len());
                        ChangeReason::Failed
                    }
                })
            }
            None => match data {
                Some(d) => write_value_in(root, path, name, d),
                None => delete_value_in(root, path, name),
            }
            .map_err(reason_of),
        }
    }

    /// Replaces the writer for machine-wide switches (the app installs the helper-backed one).
    pub fn set_machine_writer(&self, w: Box<dyn MachineWriter>) {
        *self.machine.write().unwrap_or_else(|e| e.into_inner()) = w;
    }

    /// Shows what turning the item off would change. Changes nothing.
    pub fn preview(&self, source: StartupSource, name: &str) -> Result<StartupPreview, String> {
        let found = self.find(source, name)?;
        if !switch_is_on(
            read_switch_in(found.root, &found.switch_path, &found.switch_name)?.as_deref(),
        ) {
            return Err("That program is already turned off.".into());
        }
        Ok(StartupPreview {
            handler: if found.machine_key.is_some() {
                STARTUP_ITEM_OFF_ALL_USERS
            } else {
                STARTUP_ITEM_OFF
            },
            source,
            name: name.into(),
            details: found.details,
            fingerprint: found.fingerprint,
        })
    }

    /// Turns the item off, if it is still what was reviewed. Needs Guided mode.
    pub fn turn_off(
        &self,
        source: StartupSource,
        name: &str,
        fingerprint: &str,
        now_ms: i64,
        mode: Mode,
    ) -> Result<StartupChange, String> {
        require_guided(mode)?;
        let _busy = lock(&self.busy);
        let found = self.find(source, name)?;
        if found.fingerprint != fingerprint {
            return Err(
                "That entry changed after you reviewed it. Review it again; nothing was changed."
                    .into(),
            );
        }
        let previous = read_switch_in(found.root, &found.switch_path, &found.switch_name)?;
        if !switch_is_on(previous.as_deref()) {
            return Err("That program is already turned off.".into());
        }
        let written = off_bytes(now_ms);
        let id = self.begin(
            now_ms,
            source,
            name,
            &found.switch_name,
            found.machine_key,
            previous.as_deref(),
            &written,
        )?;
        let wrote = self.write(
            found.root,
            &found.switch_path,
            found.machine_key,
            &found.switch_name,
            Some(&written),
        );
        let verified = wrote.is_ok()
            && matches!(
                read_switch_in(found.root, &found.switch_path, &found.switch_name),
                Ok(Some(ref now)) if *now == written && !switch_is_on(Some(now.as_slice()))
            );
        if verified {
            self.set_status(id, ChangeStatus::TurnedOff, None)?;
            log::info!("a startup program was turned off");
            return self.change(id);
        }
        // Written but not as expected: put the earlier state back before reporting.
        if wrote.is_ok() {
            let _ = self.write(
                found.root,
                &found.switch_path,
                found.machine_key,
                &found.switch_name,
                previous.as_deref(),
            );
        }
        let reason = wrote.err().unwrap_or(ChangeReason::NotVerified);
        self.set_status(id, ChangeStatus::Failed, Some(reason))?;
        log::warn!("turning a startup program off failed");
        Err(format!(
            "Could not turn it off: {}. Nothing was changed.",
            explain(reason)
        ))
    }

    /// Turns a program back on by restoring the switch to what it was. Allowed in any mode.
    pub fn turn_on(&self, id: i64) -> Result<StartupChange, String> {
        let _busy = lock(&self.busy);
        let row = self.row(id)?;
        if row.status != ChangeStatus::TurnedOff {
            return Err("That program is not recorded as turned off by System Vitals.".into());
        }
        let Some((root, path, machine_key)) = self.switch_of(row.source, row.machine_key) else {
            return Err("That kind of item can no longer be changed.".into());
        };
        let current = read_switch_in(root, &path, &row.switch_name)?;
        // Someone already turned it on (for example in Task Manager): nothing is written.
        if switch_is_on(current.as_deref()) {
            self.set_status(id, ChangeStatus::TurnedOn, None)?;
            return self.change(id);
        }
        if let Err(reason) = self.write(
            root,
            &path,
            machine_key,
            &row.switch_name,
            row.previous.as_deref(),
        ) {
            return Err(format!("Could not turn it back on: {}.", explain(reason)));
        }
        let now = read_switch_in(root, &path, &row.switch_name)?;
        if !switch_is_on(now.as_deref()) {
            return Err(format!(
                "Could not turn it back on: {}.",
                explain(ChangeReason::NotVerified)
            ));
        }
        self.set_status(id, ChangeStatus::TurnedOn, None)?;
        log::info!("a startup program was turned back on");
        self.change(id)
    }

    /// Stores what was measured when the program was turned off.
    pub fn record_before(&self, id: i64, before: &StartupBefore) -> Result<(), String> {
        let json = serde_json::to_string(before).map_err(|e| e.to_string())?;
        lock(&self.conn)
            .execute(
                "UPDATE startup_changes SET before_json = ?2 WHERE id = ?1",
                params![id, json],
            )
            .map_err(db)?;
        Ok(())
    }

    pub fn list(&self) -> Result<Vec<StartupChange>, String> {
        let conn = lock(&self.conn);
        let mut stmt = conn
            .prepare("SELECT id FROM startup_changes ORDER BY id DESC")
            .map_err(db)?;
        let ids: Vec<i64> = stmt
            .query_map([], |r| r.get(0))
            .map_err(db)?
            .collect::<rusqlite::Result<_>>()
            .map_err(db)?;
        drop(stmt);
        drop(conn);
        ids.into_iter().map(|id| self.change(id)).collect()
    }

    /// After an interruption the record may lag behind the registry; the registry decides.
    fn reconcile(&self) -> Result<(), String> {
        let ids: Vec<i64> = {
            let conn = lock(&self.conn);
            let mut stmt = conn
                .prepare("SELECT id FROM startup_changes WHERE status = ?1")
                .map_err(db)?;
            stmt.query_map([to_text(&ChangeStatus::Pending)], |r| r.get(0))
                .map_err(db)?
                .collect::<rusqlite::Result<_>>()
                .map_err(db)?
        };
        for id in ids {
            let row = self.row(id)?;
            let now = self
                .switch_of(row.source, row.machine_key)
                .and_then(|(root, p, _)| read_switch_in(root, &p, &row.switch_name).ok().flatten());
            if now.as_deref() == Some(row.written.as_slice()) {
                self.set_status(id, ChangeStatus::TurnedOff, None)?;
            } else {
                self.set_status(id, ChangeStatus::Failed, Some(ChangeReason::Interrupted))?;
            }
        }
        Ok(())
    }

    // One record's fields, written together before anything changes.
    #[allow(clippy::too_many_arguments)]
    fn begin(
        &self,
        now_ms: i64,
        source: StartupSource,
        name: &str,
        switch_name: &str,
        machine_key: Option<MachineKey>,
        previous: Option<&[u8]>,
        written: &[u8],
    ) -> Result<i64, String> {
        let conn = lock(&self.conn);
        conn.execute(
            "INSERT INTO startup_changes
               (created_ms, source, name, switch_name, previous, written, status, switch_key)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                now_ms,
                to_text(&source),
                name,
                switch_name,
                previous,
                written,
                to_text(&ChangeStatus::Pending),
                machine_key.map(MachineKey::as_str)
            ],
        )
        .map_err(db)?;
        Ok(conn.last_insert_rowid())
    }

    fn set_status(
        &self,
        id: i64,
        status: ChangeStatus,
        reason: Option<ChangeReason>,
    ) -> Result<(), String> {
        lock(&self.conn)
            .execute(
                "UPDATE startup_changes SET status = ?2, reason = ?3 WHERE id = ?1",
                params![id, to_text(&status), reason.as_ref().map(to_text)],
            )
            .map_err(db)?;
        Ok(())
    }

    fn row(&self, id: i64) -> Result<Row, String> {
        lock(&self.conn)
            .query_row(
                "SELECT id, created_ms, source, name, switch_name, previous, written, status, reason,
                        before_json, switch_key
                 FROM startup_changes WHERE id = ?1",
                [id],
                |r| {
                    Ok(Row {
                        id: r.get(0)?,
                        created_ms: r.get(1)?,
                        source: from_text(r.get(2)?).unwrap_or(StartupSource::RunKeyUser),
                        name: r.get(3)?,
                        switch_name: r.get(4)?,
                        previous: r.get(5)?,
                        written: r.get(6)?,
                        status: from_text(r.get(7)?).unwrap_or(ChangeStatus::Failed),
                        reason: r.get::<_, Option<String>>(8)?.and_then(from_text),
                        before: r
                            .get::<_, Option<String>>(9)?
                            .and_then(|j| serde_json::from_str(&j).ok()),
                        machine_key: r
                            .get::<_, Option<String>>(10)?
                            .as_deref()
                            .and_then(MachineKey::parse),
                    })
                },
            )
            .map_err(db)
    }

    fn change(&self, id: i64) -> Result<StartupChange, String> {
        let r = self.row(id)?;
        Ok(StartupChange {
            id: r.id,
            created_ms: r.created_ms,
            source: r.source,
            name: r.name,
            status: r.status,
            reason: r.reason,
            before: r.before,
        })
    }
}

struct Row {
    id: i64,
    created_ms: i64,
    source: StartupSource,
    name: String,
    switch_name: String,
    previous: Option<Vec<u8>>,
    written: Vec<u8>,
    status: ChangeStatus,
    reason: Option<ChangeReason>,
    before: Option<StartupBefore>,
    machine_key: Option<MachineKey>,
}

/// What the administrator helper does for a machine-wide switch, after checking the request
/// itself: the switch must belong to an existing startup entry for all users, and the value
/// must look like a switch. Nothing else can be written through it.
pub fn apply_machine_switch(
    at: &Locations,
    key: MachineKey,
    name: &str,
    data: Option<&[u8]>,
) -> Result<(), String> {
    if let Some(d) = data
        && (d.is_empty() || d.len() > MAX_SWITCH_BYTES)
    {
        return Err("not a startup switch value".into());
    }
    let root = at.machine_root;
    let exists = match key {
        MachineKey::Run => {
            StartupChanges::run_entry(root, &at.machine_run, name)?.is_some_and(|(v, _)| v == name)
        }
        MachineKey::Run32 => StartupChanges::run_entry(root, &at.machine_run32, name)?
            .is_some_and(|(v, _)| v == name),
        MachineKey::StartupFolder => at
            .machine_folder
            .as_ref()
            .is_some_and(|f| !name.contains(['\\', '/']) && f.join(name).is_file()),
    };
    if !exists {
        return Err("no startup entry for all users has that name".into());
    }
    let path = at.machine_approved(key);
    match data {
        Some(d) => write_value_in(root, path, name, d),
        None => delete_value_in(root, path, name),
    }
    .map_err(|e| format!("Windows error {}", e.0))
}

#[cfg(test)]
mod tests;
