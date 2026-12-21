//! Turning a startup program off, and back on.
//!
//! This uses the per-user switch that Task Manager's Startup tab uses (the `StartupApproved`
//! registry keys). It deletes nothing: the program stays installed, its Run entry or shortcut
//! is untouched, and a program that is already running keeps running. Only items of the
//! signed-in user are handled; items for all users need administrator rights.
//!
//! The previous state of the switch is saved before it is changed, so turning back on restores
//! it exactly, including "no entry".
use super::journal::{from_text, to_text};
use super::{HandlerInfo, lock, require_guided};
use crate::settings::Mode;
use crate::startup::{StartupSource, switch_is_on};
use crate::winreg::{self, HKEY_CURRENT_USER};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;
use windows::core::PCWSTR;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_RUN: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const APPROVED_FOLDER: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";
const STARTUP_FOLDER: &str = r"Microsoft\Windows\Start Menu\Programs\Startup";
const HANDLER: &str = "startupItemOff";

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
}

impl Locations {
    pub fn system() -> Self {
        Self {
            run: RUN.into(),
            approved_run: APPROVED_RUN.into(),
            approved_folder: APPROVED_FOLDER.into(),
            startup_folder: std::env::var_os("APPDATA")
                .map(|a| PathBuf::from(a).join(STARTUP_FOLDER)),
        }
    }

    #[cfg(test)]
    pub fn under(key: &str, folder: PathBuf) -> Self {
        Self {
            run: format!(r"{key}\Run"),
            approved_run: format!(r"{key}\ApprovedRun"),
            approved_folder: format!(r"{key}\ApprovedFolder"),
            startup_folder: Some(folder),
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

fn write_value(path: &str, name: &str, data: &[u8]) -> Result<(), WIN32_ERROR> {
    let (p, n) = (wide(path), wide(name));
    let mut key = HKEY::default();
    // SAFETY: the buffers outlive the calls; the key is closed before returning.
    unsafe {
        let r = RegCreateKeyExW(
            HKEY_CURRENT_USER,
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
fn delete_value(path: &str, name: &str) -> Result<(), WIN32_ERROR> {
    let (p, n) = (wide(path), wide(name));
    let mut key = HKEY::default();
    // SAFETY: the buffers outlive the calls; the key is closed before returning.
    unsafe {
        let r = RegOpenKeyExW(
            HKEY_CURRENT_USER,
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
fn read_switch(path: &str, name: &str) -> Result<Option<Vec<u8>>, String> {
    let all = winreg::values(HKEY_CURRENT_USER, path)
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
    switch_path: String,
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
        let s = Self {
            conn: Mutex::new(conn),
            at,
            busy: Mutex::new(()),
        };
        s.reconcile()?;
        Ok(s)
    }

    fn switch_path(&self, source: StartupSource) -> Option<&str> {
        match source {
            StartupSource::RunKeyUser => Some(&self.at.approved_run),
            StartupSource::StartupFolderUser => Some(&self.at.approved_folder),
            _ => None,
        }
    }

    /// The item named `name` of this source, as it is now.
    fn find(&self, source: StartupSource, name: &str) -> Result<Found, String> {
        let Some(switch_path) = self.switch_path(source) else {
            return Err("Only your own startup items can be changed. Items for all users, scheduled tasks and services need administrator rights, which System Vitals does not use yet.".into());
        };
        match source {
            StartupSource::RunKeyUser => {
                let all = winreg::values(HKEY_CURRENT_USER, &self.at.run)
                    .map_err(|e| format!("could not read the Run key (error {})", e.0))?;
                let mut hits = all.into_iter().filter(|(n, kind, _)| {
                    n.eq_ignore_ascii_case(name) && (*kind == REG_SZ.0 || *kind == REG_EXPAND_SZ.0)
                });
                let (value, _, data) = hits.next().ok_or("That startup entry no longer exists.")?;
                if hits.next().is_some() {
                    return Err("More than one entry has that name; nothing was changed.".into());
                }
                let command = winreg::text(&data);
                Ok(Found {
                    switch_name: value,
                    switch_path: switch_path.into(),
                    fingerprint: format!("run:{command}"),
                    details: command,
                })
            }
            StartupSource::StartupFolderUser => {
                let folder = self
                    .at
                    .startup_folder
                    .as_ref()
                    .ok_or("The Startup folder could not be located.")?;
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
                Ok(Found {
                    switch_name: entry.file_name().to_string_lossy().into_owned(),
                    switch_path: switch_path.into(),
                    fingerprint: format!("folder:{path}|{}|{modified}", meta.len()),
                    details: path,
                })
            }
            _ => unreachable!("sources without a switch return above"),
        }
    }

    /// Shows what turning the item off would change. Changes nothing.
    pub fn preview(&self, source: StartupSource, name: &str) -> Result<StartupPreview, String> {
        let found = self.find(source, name)?;
        if !switch_is_on(read_switch(&found.switch_path, &found.switch_name)?.as_deref()) {
            return Err("That program is already turned off.".into());
        }
        Ok(StartupPreview {
            handler: STARTUP_ITEM_OFF,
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
        let previous = read_switch(&found.switch_path, &found.switch_name)?;
        if !switch_is_on(previous.as_deref()) {
            return Err("That program is already turned off.".into());
        }
        let written = off_bytes(now_ms);
        let id = self.begin(
            now_ms,
            source,
            name,
            &found.switch_name,
            previous.as_deref(),
            &written,
        )?;
        let wrote = write_value(&found.switch_path, &found.switch_name, &written);
        let verified = wrote.is_ok()
            && matches!(
                read_switch(&found.switch_path, &found.switch_name),
                Ok(Some(ref now)) if *now == written && !switch_is_on(Some(now.as_slice()))
            );
        if verified {
            self.set_status(id, ChangeStatus::TurnedOff, None)?;
            log::info!("a startup program was turned off");
            return self.change(id);
        }
        // Put the earlier state back before reporting the failure.
        let _ = put_back(&found.switch_path, &found.switch_name, previous.as_deref());
        let reason = match wrote {
            Err(e) => reason_of(e),
            Ok(()) => ChangeReason::NotVerified,
        };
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
        let Some(switch_path) = self.switch_path(row.source).map(String::from) else {
            return Err("That kind of item can no longer be changed.".into());
        };
        let current = read_switch(&switch_path, &row.switch_name)?;
        // Someone already turned it on (for example in Task Manager): nothing is written.
        if switch_is_on(current.as_deref()) {
            self.set_status(id, ChangeStatus::TurnedOn, None)?;
            return self.change(id);
        }
        if let Err(e) = put_back(&switch_path, &row.switch_name, row.previous.as_deref()) {
            return Err(format!(
                "Could not turn it back on: {}.",
                explain(reason_of(e))
            ));
        }
        let now = read_switch(&switch_path, &row.switch_name)?;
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
                .switch_path(row.source)
                .and_then(|p| read_switch(p, &row.switch_name).ok().flatten());
            if now.as_deref() == Some(row.written.as_slice()) {
                self.set_status(id, ChangeStatus::TurnedOff, None)?;
            } else {
                self.set_status(id, ChangeStatus::Failed, Some(ChangeReason::Interrupted))?;
            }
        }
        Ok(())
    }

    fn begin(
        &self,
        now_ms: i64,
        source: StartupSource,
        name: &str,
        switch_name: &str,
        previous: Option<&[u8]>,
        written: &[u8],
    ) -> Result<i64, String> {
        let conn = lock(&self.conn);
        conn.execute(
            "INSERT INTO startup_changes
               (created_ms, source, name, switch_name, previous, written, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                now_ms,
                to_text(&source),
                name,
                switch_name,
                previous,
                written,
                to_text(&ChangeStatus::Pending)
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
                        before_json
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
}

/// Restores a switch to an earlier state: its old bytes, or no entry.
fn put_back(path: &str, name: &str, previous: Option<&[u8]>) -> Result<(), WIN32_ERROR> {
    match previous {
        Some(bytes) => write_value(path, name, bytes),
        None => delete_value(path, name),
    }
}

#[cfg(test)]
mod tests;
