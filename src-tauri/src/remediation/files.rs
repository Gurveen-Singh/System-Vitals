//! Finding old temporary files and moving them safely. A file is opened with sharing denied,
//! checked through that handle, and renamed through the same handle, so what was checked is
//! what moves. A rename never crosses drives and never overwrites.
use super::{Excluded, PreviewItem, Reason};
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[cfg(windows)]
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

const REPARSE_POINT: u32 = 0x400;

pub fn time_ms(t: io::Result<std::time::SystemTime>) -> Option<i64> {
    Some(t.ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis() as i64)
}

fn is_link(meta: &std::fs::Metadata) -> bool {
    meta.file_attributes() & REPARSE_POINT != 0
}

fn lower(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

/// The signed-in user's temporary folder, asked of Windows. The `TEMP` variable is not used:
/// it can point anywhere.
pub fn known_temp_dir() -> Result<PathBuf, String> {
    Ok(known_local_app_data()?.join("Temp"))
}

/// The signed-in user's local application data folder, asked of Windows.
pub fn known_local_app_data() -> Result<PathBuf, String> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    // SAFETY: the returned string is read once and then freed, as the API requires.
    let local = unsafe {
        let p =
            SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None).map_err(|e| {
                format!(
                    "could not locate the local app data folder: {}",
                    e.message()
                )
            })?;
        let s = p.to_string();
        CoTaskMemFree(Some(p.0.cast()));
        s.map_err(|e| e.to_string())?
    };
    Ok(PathBuf::from(local))
}

/// Executables of running processes.
pub fn running_executables() -> Vec<PathBuf> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
    );
    sys.processes()
        .values()
        .filter_map(|p| p.exe().map(Path::to_path_buf))
        .collect()
}

pub struct Found {
    pub items: Vec<PreviewItem>,
    pub excluded: Excluded,
}

/// Files under `root` whose creation and modification are both before `cutoff_ms`.
/// Files in the folder of a running program are left out. Links are never followed.
pub fn find(root: &Path, cutoff_ms: i64, running: &[PathBuf], limit: usize) -> Found {
    let root_text = lower(root);
    let inside = |p: &str| p.len() > root_text.len() && p.starts_with(&root_text);
    let running_files: HashSet<String> = running
        .iter()
        .map(|p| lower(p))
        .filter(|p| inside(p))
        .collect();
    // A running program directly in the temp folder protects only itself, not the whole folder.
    let running_dirs: HashSet<String> = running
        .iter()
        .filter_map(|p| p.parent().map(lower))
        .filter(|d| inside(d))
        .collect();

    let mut found = Found {
        items: Vec::new(),
        excluded: Excluded::default(),
    };
    let mut stack = vec![(root.to_path_buf(), false)];
    while let Some((dir, beside_program)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            found.excluded.unreadable += 1;
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                found.excluded.unreadable += 1;
                continue;
            };
            let path = entry.path();
            if is_link(&meta) {
                found.excluded.links += 1;
            } else if meta.is_dir() {
                let beside = beside_program || running_dirs.contains(&lower(&path));
                stack.push((path, beside));
            } else {
                let (Some(created_ms), Some(modified_ms), Some(text)) = (
                    time_ms(meta.created()),
                    time_ms(meta.modified()),
                    path.to_str(),
                ) else {
                    found.excluded.unreadable += 1;
                    continue;
                };
                if created_ms.max(modified_ms) >= cutoff_ms {
                    found.excluded.too_new += 1;
                } else if beside_program || running_files.contains(&lower(&path)) {
                    found.excluded.used_by_programs += 1;
                } else if found.items.len() >= limit {
                    found.excluded.over_limit += 1;
                } else {
                    found.items.push(PreviewItem {
                        path: text.to_string(),
                        bytes: meta.len(),
                        created_ms,
                        modified_ms,
                    });
                }
            }
        }
    }
    found
        .items
        .sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
    found
}

fn reason(e: &io::Error) -> Reason {
    match e.raw_os_error() {
        // ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND
        Some(2 | 3) => Reason::Missing,
        // ERROR_ACCESS_DENIED
        Some(5) => Reason::AccessDenied,
        // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION
        Some(32 | 33) => Reason::InUse,
        // ERROR_FILE_EXISTS, ERROR_ALREADY_EXISTS
        Some(80 | 183) => Reason::Conflict,
        _ => Reason::Failed,
    }
}

/// Opens a file for moving: fails if anything else has it open, and opens a link itself
/// rather than its target.
fn open_exclusive(path: &Path) -> Result<File, Reason> {
    use windows::Win32::Storage::FileSystem::{
        DELETE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    };
    OpenOptions::new()
        .access_mode(DELETE.0 | FILE_READ_ATTRIBUTES.0)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .map_err(|e| reason(&e))
}

/// Where an open handle really is, with links in the path resolved.
fn final_path(file: &File) -> Result<String, Reason> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{FILE_NAME_NORMALIZED, GetFinalPathNameByHandleW};
    let mut buf = vec![0u16; 1024];
    loop {
        // SAFETY: the handle is open for the call and the buffer length is passed with it.
        let n = unsafe {
            GetFinalPathNameByHandleW(HANDLE(file.as_raw_handle()), &mut buf, FILE_NAME_NORMALIZED)
        } as usize;
        if n == 0 {
            return Err(Reason::Failed);
        }
        if n < buf.len() {
            return Ok(String::from_utf16_lossy(&buf[..n]).to_lowercase());
        }
        buf.resize(n + 1, 0);
    }
}

/// The resolved path of a folder, for checking that files really are inside it.
pub fn folder_final_path(dir: &Path) -> Result<String, Reason> {
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES};
    let handle = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(dir)
        .map_err(|e| reason(&e))?;
    final_path(&handle)
}

fn within(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder.trim_end_matches('\\'))
        .is_some_and(|rest| rest.starts_with('\\'))
}

/// Renames the open file to `to`, on the same drive, never replacing anything.
fn rename_handle(file: &File, to: &Path) -> Result<(), Reason> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FILE_RENAME_INFO, FileRenameInfo, SetFileInformationByHandle,
    };
    let name: Vec<u16> = to.as_os_str().encode_wide().collect();
    let bytes = size_of::<FILE_RENAME_INFO>() + name.len() * 2;
    // u64 elements give the alignment the structure needs; all zero means "do not replace".
    let mut buf = vec![0u64; bytes.div_ceil(8)];
    let info = buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: the buffer is large enough for the header and the name, which is written inside it.
    let result = unsafe {
        (*info).FileNameLength = (name.len() * 2) as u32;
        let target = (&raw mut (*info).FileName).cast::<u16>();
        std::ptr::copy_nonoverlapping(name.as_ptr(), target, name.len());
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileRenameInfo,
            info.cast(),
            bytes as u32,
        )
    };
    result.map_err(|e| reason(&io::Error::from_raw_os_error(e.code().0 & 0xFFFF)))
}

/// Moves a previewed file into the holding folder, only if it is still the file that was
/// previewed, is still old enough and is really inside the temp folder.
pub fn move_to_holding(
    item: &PreviewItem,
    root_final: &str,
    cutoff_ms: i64,
    to: &Path,
) -> Result<(), Reason> {
    let file = open_exclusive(Path::new(&item.path))?;
    let meta = file.metadata().map_err(|e| reason(&e))?;
    let unchanged = !is_link(&meta)
        && meta.is_file()
        && meta.len() == item.bytes
        && time_ms(meta.created()) == Some(item.created_ms)
        && time_ms(meta.modified()) == Some(item.modified_ms)
        && item.created_ms.max(item.modified_ms) < cutoff_ms;
    if !unchanged {
        return Err(Reason::Changed);
    }
    if !within(&final_path(&file)?, root_final) {
        return Err(Reason::OutsideFolder);
    }
    rename_handle(&file, to)
}

/// Puts a held file back. Never overwrites, and only into the temp folder.
pub fn restore(held: &Path, original: &Path, root: &Path) -> Result<(), Reason> {
    let relative = original
        .strip_prefix(root)
        .map_err(|_| Reason::OutsideFolder)?;
    if relative
        .components()
        .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(Reason::OutsideFolder);
    }
    let parent = original.parent().ok_or(Reason::OutsideFolder)?;
    // Recreate missing folders one level at a time, refusing to pass through a link.
    let mut current = root.to_path_buf();
    for part in parent
        .strip_prefix(root)
        .map_err(|_| Reason::OutsideFolder)?
        .components()
    {
        current.push(part);
        match std::fs::symlink_metadata(&current) {
            Ok(m) if m.is_dir() && !is_link(&m) => {}
            Ok(_) => return Err(Reason::Conflict),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                std::fs::create_dir(&current).map_err(|e| reason(&e))?;
            }
            Err(e) => return Err(reason(&e)),
        }
    }
    let file = open_exclusive(held)?;
    rename_handle(&file, original)
}

/// Permanently deletes one held file. Only called with the owner's approval.
pub fn delete_held(held: &Path) -> Result<(), Reason> {
    match std::fs::remove_file(held) {
        Err(e) if e.raw_os_error() == Some(5) => {
            // Read-only files refuse deletion until the flag is cleared.
            let meta = std::fs::metadata(held).map_err(|e| reason(&e))?;
            let mut permissions = meta.permissions();
            // Windows only: clears the read-only attribute, nothing else.
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            std::fs::set_permissions(held, permissions).map_err(|e| reason(&e))?;
            std::fs::remove_file(held).map_err(|e| reason(&e))
        }
        other => other.map_err(|e| reason(&e)),
    }
}
