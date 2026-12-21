//! Fixes that change the system. Every change needs the owner's approval of that specific
//! action: moving files needs an approved preview, and deleting held files needs a second
//! approval naming how many. Nothing is purged automatically. No commands are run.
pub mod caches;
mod files;
mod journal;
mod startup_items;

#[cfg(test)]
mod tests;

pub use files::{
    known_local_app_data, known_temp_dir, running_executables, time_ms as files_time_ms,
};
pub use startup_items::{
    ChangeStatus, Locations, MachineError, MachineKey, MachineWriter, STARTUP_ITEM_OFF,
    StartupBefore, StartupChange, StartupChanges, StartupPreview, apply_machine_switch,
};

use crate::settings::Mode;
use journal::Journal;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

/// A temporary file must have been both created and modified longer ago than this.
pub const MIN_AGE_DAYS: i64 = 15;
const DAY_MS: i64 = 86_400_000;
const PREVIEW_VALID_MS: i64 = 10 * 60_000;
const MAX_ITEMS: usize = 20_000;
/// Item states are saved in batches this large; the file system settles anything in between.
const SAVE_EVERY: usize = 100;
const HANDLER: &str = "oldTempFiles";

/// What a fix does, shown before it can be approved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct HandlerInfo {
    pub id: &'static str,
    pub title: &'static str,
    pub changes: &'static str,
    pub undoable: bool,
    pub requires_admin: bool,
}

pub const OLD_TEMP_FILES: HandlerInfo = HandlerInfo {
    id: HANDLER,
    title: "Move old temporary files to a holding folder",
    changes: "Moves the listed files out of your temporary folder. No space is freed until you delete them for good.",
    undoable: true,
    requires_admin: false,
};

const CACHES_HANDLER: &str = "caches";
/// Package caches hold tens of thousands of small files.
const CACHE_MAX_ITEMS: usize = 200_000;

pub const CACHES: HandlerInfo = HandlerInfo {
    id: CACHES_HANDLER,
    title: "Move browser and package caches to a holding folder",
    changes: "Moves the cached files of the selected caches. The programs download or rebuild them when needed. Cookies, history, passwords and other browser data are not touched. No space is freed until you delete the held files for good.",
    undoable: true,
    requires_admin: false,
};

/// One cache in a review, with totals; the file list stays in the backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct CacheEntry {
    pub id: String,
    pub program: String,
    pub label: String,
    pub path: String,
    pub files: u64,
    pub bytes: u64,
    /// Its program is running, so it cannot be selected.
    pub program_running: bool,
    pub links: u64,
    pub unreadable: u64,
    pub over_limit: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct CachePreview {
    pub id: String,
    pub handler: HandlerInfo,
    pub expires_ms: i64,
    pub caches: Vec<CacheEntry>,
}

/// A cache review with the exact files that may be moved.
struct CacheReview {
    preview: CachePreview,
    files: Vec<(caches::CacheLocation, Vec<PreviewItem>)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct PreviewItem {
    pub path: String,
    pub bytes: u64,
    pub created_ms: i64,
    pub modified_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Excluded {
    pub too_new: u64,
    /// In the folder of a running program.
    pub used_by_programs: u64,
    pub links: u64,
    pub unreadable: u64,
    /// Beyond the number one clean-up handles.
    pub over_limit: u64,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub id: String,
    pub handler: HandlerInfo,
    pub expires_ms: i64,
    pub min_age_days: i64,
    pub folder: String,
    pub items: Vec<PreviewItem>,
    pub total_bytes: u64,
    pub excluded: Excluded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum ItemStatus {
    Pending,
    /// In the holding folder.
    Moved,
    Skipped,
    Restored,
    Deleted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    InUse,
    AccessDenied,
    Changed,
    Missing,
    OutsideFolder,
    /// Something already exists where the file would go.
    Conflict,
    Cancelled,
    Interrupted,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct OperationItem {
    pub id: i64,
    pub operation_id: i64,
    pub path: String,
    pub bytes: u64,
    pub status: ItemStatus,
    /// Why it was skipped, or why the last restore or delete did not happen.
    pub reason: Option<Reason>,
    /// The folder it came from; restore never goes outside it. `None`: the temporary folder.
    pub root: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Operation {
    pub id: i64,
    pub created_ms: i64,
    /// Which fix made it: `oldTempFiles` or `caches`.
    pub handler: String,
    pub held: u64,
    pub held_bytes: u64,
    pub skipped: u64,
    pub restored: u64,
    pub deleted: u64,
    pub deleted_bytes: u64,
}

impl Operation {
    fn summarise(id: i64, created_ms: i64, items: &[OperationItem]) -> Self {
        let mut o = Operation {
            id,
            created_ms,
            ..Default::default()
        };
        for i in items {
            match i.status {
                ItemStatus::Moved => {
                    o.held += 1;
                    o.held_bytes += i.bytes;
                }
                ItemStatus::Skipped | ItemStatus::Pending => o.skipped += 1,
                ItemStatus::Restored => o.restored += 1,
                ItemStatus::Deleted => {
                    o.deleted += 1;
                    o.deleted_bytes += i.bytes;
                }
            }
        }
        o
    }
}

#[derive(Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    pub cancel: AtomicBool,
}

pub struct Engine {
    journal: Mutex<Journal>,
    holding: PathBuf,
    root: PathBuf,
    preview: Mutex<Option<Preview>>,
    cache_review: Mutex<Option<CacheReview>>,
    /// Held while any change is being made: one at a time.
    busy: Mutex<()>,
    pub progress: Progress,
    /// Turning startup programs off and on.
    pub startup: StartupChanges,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn db(e: rusqlite::Error) -> String {
    format!("the clean-up record could not be written or read: {e}")
}

fn require_guided(mode: Mode) -> Result<(), String> {
    match mode {
        Mode::Guided => Ok(()),
        Mode::AnalyzeOnly => Err(
            "System Vitals is in Analyze Only mode. Switch to Guided in Settings to make changes."
                .into(),
        ),
    }
}

impl Engine {
    /// `root` is the folder whose old files may be moved; `data_dir` holds the record and
    /// the holding folder, and must be on the same drive.
    pub fn open(data_dir: &Path, root: PathBuf) -> Result<Self, String> {
        let holding = data_dir.join("holding");
        std::fs::create_dir_all(&holding)
            .map_err(|e| format!("could not create the holding folder: {e}"))?;
        let journal = Journal::open(&data_dir.join("operations.db")).map_err(db)?;
        let startup = StartupChanges::open(&data_dir.join("operations.db"), Locations::system())?;
        let engine = Self {
            journal: Mutex::new(journal),
            holding,
            root,
            preview: Mutex::new(None),
            cache_review: Mutex::new(None),
            busy: Mutex::new(()),
            progress: Progress::default(),
            startup,
        };
        engine.reconcile()?;
        Ok(engine)
    }

    fn operation_dir(&self, operation: i64) -> PathBuf {
        self.holding.join(operation.to_string())
    }

    fn held_path(&self, item: &OperationItem) -> PathBuf {
        self.operation_dir(item.operation_id)
            .join(format!("{}.held", item.id))
    }

    /// After an interruption the record may lag behind the disk; the disk decides.
    fn reconcile(&self) -> Result<(), String> {
        let mut journal = lock(&self.journal);
        let changes: Vec<(i64, ItemStatus, Option<Reason>)> = journal
            .all_items()
            .map_err(db)?
            .iter()
            .filter_map(|i| {
                let held = self.held_path(i).exists();
                let original = Path::new(&i.path).exists();
                match i.status {
                    ItemStatus::Pending if held => Some((i.id, ItemStatus::Moved, None)),
                    ItemStatus::Pending => {
                        Some((i.id, ItemStatus::Skipped, Some(Reason::Interrupted)))
                    }
                    ItemStatus::Moved if !held && original => {
                        Some((i.id, ItemStatus::Restored, None))
                    }
                    _ => None,
                }
            })
            .collect();
        journal.update(&changes).map_err(db)
    }

    /// Lists what a clean-up would move. Changes nothing.
    pub fn preview(&self, now_ms: i64, running: &[PathBuf]) -> Result<Preview, String> {
        let found = files::find(
            &self.root,
            now_ms - MIN_AGE_DAYS * DAY_MS,
            running,
            MAX_ITEMS,
        );
        let preview = Preview {
            id: format!("{now_ms:x}-{:x}", found.items.len()),
            handler: OLD_TEMP_FILES,
            expires_ms: now_ms + PREVIEW_VALID_MS,
            min_age_days: MIN_AGE_DAYS,
            folder: self.root.to_string_lossy().into_owned(),
            total_bytes: found.items.iter().map(|i| i.bytes).sum(),
            items: found.items,
            excluded: found.excluded,
        };
        *lock(&self.preview) = Some(preview.clone());
        Ok(preview)
    }

    fn take_preview(&self, id: &str, now_ms: i64) -> Result<Preview, String> {
        let mut slot = lock(&self.preview);
        match slot.as_ref() {
            Some(p) if p.id == id && now_ms <= p.expires_ms => {
                Ok(slot.take().expect("checked above"))
            }
            Some(p) if p.id == id => {
                Err("This list is more than 10 minutes old. Review the files again.".into())
            }
            _ => Err("This list is no longer current. Review the files again.".into()),
        }
    }

    /// Moves exactly the files of an approved preview into the holding folder.
    pub fn execute(&self, preview_id: &str, now_ms: i64, mode: Mode) -> Result<Operation, String> {
        require_guided(mode)?;
        let _busy = self
            .busy
            .try_lock()
            .map_err(|_| "Another clean-up action is running")?;
        let preview = self.take_preview(preview_id, now_ms)?;
        if preview.items.is_empty() {
            return Err("There is nothing to move.".into());
        }
        let root_final = files::folder_final_path(&self.root)
            .map_err(|_| "The temporary folder could not be opened")?;
        let operation = lock(&self.journal)
            .begin(now_ms, HANDLER, &preview.items, &[])
            .map_err(db)?;
        let records = lock(&self.journal).items(operation).map_err(db)?;
        let dir = self.operation_dir(operation);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("could not create the holding folder: {e}"))?;
        // Identifies the held files even if the database is lost.
        let manifest: Vec<_> = records
            .iter()
            .zip(&preview.items)
            .map(|(r, i)| (r.id, i))
            .collect();
        std::fs::write(
            dir.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
        )
        .map_err(|e| format!("could not write the list of held files: {e}"))?;

        self.progress.total.store(records.len(), Ordering::Relaxed);
        self.progress.done.store(0, Ordering::Relaxed);
        // The cancel flag is cleared by whoever starts the run, not here: a cancel pressed
        // before this point must still count.
        let cutoff = now_ms - MIN_AGE_DAYS * DAY_MS;
        let mut changes = Vec::with_capacity(SAVE_EVERY);
        for (record, item) in records.iter().zip(&preview.items) {
            let outcome = if self.progress.cancel.load(Ordering::Relaxed) {
                Err(Reason::Cancelled)
            } else {
                files::move_to_holding(item, &root_final, cutoff, &self.held_path(record))
            };
            changes.push(match outcome {
                Ok(()) => (record.id, ItemStatus::Moved, None),
                Err(reason) => (record.id, ItemStatus::Skipped, Some(reason)),
            });
            self.progress.done.fetch_add(1, Ordering::Relaxed);
            if changes.len() >= SAVE_EVERY {
                lock(&self.journal).update(&changes).map_err(db)?;
                changes.clear();
            }
        }
        lock(&self.journal).update(&changes).map_err(db)?;
        let done = self.operation(operation)?;
        log::info!(
            "clean-up finished: {} files held, {} skipped",
            done.held,
            done.skipped
        );
        Ok(done)
    }

    fn operation(&self, id: i64) -> Result<Operation, String> {
        self.operations()?
            .into_iter()
            .find(|o| o.id == id)
            .ok_or_else(|| "No such clean-up".into())
    }

    pub fn operations(&self) -> Result<Vec<Operation>, String> {
        lock(&self.journal).operations().map_err(db)
    }

    pub fn items(&self, operation: i64) -> Result<Vec<OperationItem>, String> {
        lock(&self.journal).items(operation).map_err(db)
    }

    /// Puts every held file of an operation back. Allowed in any mode: it undoes a change.
    pub fn restore(&self, operation: i64) -> Result<Operation, String> {
        let _busy = self
            .busy
            .try_lock()
            .map_err(|_| "Another clean-up action is running")?;
        let changes: Vec<_> = self
            .items(operation)?
            .iter()
            .filter(|i| i.status == ItemStatus::Moved)
            .map(|i| {
                match files::restore(
                    &self.held_path(i),
                    Path::new(&i.path),
                    &i.root
                        .as_ref()
                        .map_or_else(|| self.root.clone(), PathBuf::from),
                ) {
                    Ok(()) => (i.id, ItemStatus::Restored, None),
                    Err(reason) => (i.id, ItemStatus::Moved, Some(reason)),
                }
            })
            .collect();
        lock(&self.journal).update(&changes).map_err(db)?;
        let done = self.operation(operation)?;
        log::info!(
            "restore finished: {} restored, {} still held",
            done.restored,
            done.held
        );
        Ok(done)
    }

    /// Permanently deletes the held files of one operation. `approved_files` must equal the
    /// number currently held, so an approval cannot cover files the owner was not shown.
    pub fn delete_held(
        &self,
        operation: i64,
        approved_files: u64,
        mode: Mode,
    ) -> Result<Operation, String> {
        require_guided(mode)?;
        let _busy = self
            .busy
            .try_lock()
            .map_err(|_| "Another clean-up action is running")?;
        let held: Vec<OperationItem> = self
            .items(operation)?
            .into_iter()
            .filter(|i| i.status == ItemStatus::Moved)
            .collect();
        if held.len() as u64 != approved_files {
            return Err(
                "The held files have changed since you approved. Nothing was deleted.".into(),
            );
        }
        let changes: Vec<_> = held
            .iter()
            .map(|i| match files::delete_held(&self.held_path(i)) {
                Ok(()) => (i.id, ItemStatus::Deleted, None),
                Err(reason) => (i.id, ItemStatus::Moved, Some(reason)),
            })
            .collect();
        lock(&self.journal).update(&changes).map_err(db)?;
        let done = self.operation(operation)?;
        log::info!(
            "held files deleted: {} deleted, {} still held",
            done.deleted,
            done.held
        );
        Ok(done)
    }

    /// Lists the caches that exist and what each holds. Changes nothing.
    pub fn preview_caches(
        &self,
        now_ms: i64,
        locations: Vec<caches::CacheLocation>,
        processes: &[(String, String)],
    ) -> Result<CachePreview, String> {
        let mut entries = Vec::new();
        let mut files = Vec::new();
        for loc in locations {
            // No age limit: the program being closed is the safety condition for caches.
            let found = files::find(&loc.path, i64::MAX, &[], CACHE_MAX_ITEMS);
            entries.push(CacheEntry {
                id: loc.id.clone(),
                program: loc.program.name().into(),
                label: loc.label.clone(),
                path: loc.path.to_string_lossy().into_owned(),
                files: found.items.len() as u64,
                bytes: found.items.iter().map(|i| i.bytes).sum(),
                program_running: loc.program.is_running(processes),
                links: found.excluded.links,
                unreadable: found.excluded.unreadable,
                over_limit: found.excluded.over_limit,
            });
            files.push((loc, found.items));
        }
        let preview = CachePreview {
            id: format!("c{now_ms:x}-{:x}", files.len()),
            handler: CACHES,
            expires_ms: now_ms + PREVIEW_VALID_MS,
            caches: entries,
        };
        *lock(&self.cache_review) = Some(CacheReview {
            preview: preview.clone(),
            files,
        });
        Ok(preview)
    }

    /// Moves exactly the files listed for the selected caches of an approved review.
    pub fn execute_caches(
        &self,
        preview_id: &str,
        selected: &[String],
        now_ms: i64,
        mode: Mode,
        processes: &[(String, String)],
    ) -> Result<Operation, String> {
        require_guided(mode)?;
        let _busy = self
            .busy
            .try_lock()
            .map_err(|_| "Another clean-up action is running")?;
        let review = {
            let mut slot = lock(&self.cache_review);
            match slot.as_ref() {
                Some(r) if r.preview.id == preview_id && now_ms <= r.preview.expires_ms => {
                    slot.take().expect("checked above")
                }
                Some(r) if r.preview.id == preview_id => {
                    return Err(
                        "This list is more than 10 minutes old. Review the caches again.".into(),
                    );
                }
                _ => return Err("This list is no longer current. Review the caches again.".into()),
            }
        };
        if selected.is_empty() {
            return Err("No cache was selected.".into());
        }
        let mut chosen = Vec::new();
        for id in selected {
            let Some((loc, items)) = review.files.iter().find(|(l, _)| &l.id == id) else {
                return Err(
                    "A selected cache was not in the list you reviewed. Nothing was moved.".into(),
                );
            };
            // Checked again now: a browser opened since the review must not lose files in use.
            if loc.program.is_running(processes) {
                return Err(format!(
                    "{} is running. Close it and review again; nothing was moved.",
                    loc.program.name()
                ));
            }
            let root_final = files::folder_final_path(&loc.path).map_err(|_| {
                format!(
                    "The {} cache could not be opened. Nothing was moved.",
                    loc.program.name()
                )
            })?;
            chosen.push((loc, items, root_final));
        }
        let items: Vec<PreviewItem> = chosen
            .iter()
            .flat_map(|(_, i, _)| i.iter().cloned())
            .collect();
        if items.is_empty() {
            return Err("The selected caches are empty.".into());
        }
        let roots: Vec<Option<String>> = chosen
            .iter()
            .flat_map(|(l, i, _)| {
                std::iter::repeat_n(Some(l.path.to_string_lossy().into_owned()), i.len())
            })
            .collect();
        let finals: Vec<&str> = chosen
            .iter()
            .flat_map(|(_, i, f)| std::iter::repeat_n(f.as_str(), i.len()))
            .collect();
        let operation = lock(&self.journal)
            .begin(now_ms, CACHES_HANDLER, &items, &roots)
            .map_err(db)?;
        let records = lock(&self.journal).items(operation).map_err(db)?;
        let dir = self.operation_dir(operation);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("could not create the holding folder: {e}"))?;
        let manifest: Vec<_> = records.iter().zip(&items).map(|(r, i)| (r.id, i)).collect();
        std::fs::write(
            dir.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
        )
        .map_err(|e| format!("could not write the list of held files: {e}"))?;

        self.progress.total.store(records.len(), Ordering::Relaxed);
        self.progress.done.store(0, Ordering::Relaxed);
        let mut changes = Vec::with_capacity(SAVE_EVERY);
        for ((record, item), root_final) in records.iter().zip(&items).zip(&finals) {
            let outcome = if self.progress.cancel.load(Ordering::Relaxed) {
                Err(Reason::Cancelled)
            } else {
                files::move_to_holding(item, root_final, i64::MAX, &self.held_path(record))
            };
            changes.push(match outcome {
                Ok(()) => (record.id, ItemStatus::Moved, None),
                Err(reason) => (record.id, ItemStatus::Skipped, Some(reason)),
            });
            self.progress.done.fetch_add(1, Ordering::Relaxed);
            if changes.len() >= SAVE_EVERY {
                lock(&self.journal).update(&changes).map_err(db)?;
                changes.clear();
            }
        }
        lock(&self.journal).update(&changes).map_err(db)?;
        let done = self.operation(operation)?;
        log::info!(
            "cache clean-up finished: {} caches, {} files held, {} skipped",
            chosen.len(),
            done.held,
            done.skipped
        );
        Ok(done)
    }
}
