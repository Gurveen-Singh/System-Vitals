//! Volumes and the physical disks behind them: model, bus and whether it is a hard disk.
//! Queries use handles opened without read or write access, which needs no administrator rights.
use serde::Serialize;
use sysinfo::Disks;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum Media {
    Ssd,
    Hdd,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    /// e.g. "C:\"
    pub mount: String,
    pub file_system: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub removable: bool,
    pub system: bool,
    pub media: Media,
    /// e.g. "NVMe", "SATA", "USB"; `None` if it could not be read.
    pub bus: Option<String>,
    pub model: Option<String>,
}

pub fn bus_name(code: i32) -> Option<&'static str> {
    Some(match code {
        1 => "SCSI",
        3 => "ATA",
        7 => "USB",
        8 => "RAID",
        10 => "SAS",
        11 => "SATA",
        12 => "SD card",
        13 => "MMC",
        14 => "Virtual",
        15 => "Virtual (file-backed)",
        17 => "NVMe",
        18 => "Storage Spaces",
        _ => return None,
    })
}

pub fn list() -> Vec<Drive> {
    let system = std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".into())
        .to_uppercase();
    let disks = Disks::new_with_refreshed_list();
    let mut out: Vec<Drive> = disks
        .list()
        .iter()
        .map(|d| {
            let mount = d.mount_point().to_string_lossy().into_owned();
            let physical = physical(&mount);
            Drive {
                system: mount.to_uppercase().starts_with(&system),
                file_system: d.file_system().to_string_lossy().into_owned(),
                total_bytes: d.total_space(),
                free_bytes: d.available_space(),
                removable: d.is_removable(),
                media: physical.as_ref().map_or(Media::Unknown, |p| p.media),
                bus: physical.as_ref().and_then(|p| p.bus.clone()),
                model: physical.and_then(|p| p.model),
                mount,
            }
        })
        .collect();
    out.sort_by(|a, b| b.system.cmp(&a.system).then(a.mount.cmp(&b.mount)));
    out
}

struct Physical {
    media: Media,
    bus: Option<String>,
    model: Option<String>,
}

#[cfg(not(windows))]
fn physical(_mount: &str) -> Option<Physical> {
    None
}

#[cfg(windows)]
fn physical(mount: &str) -> Option<Physical> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::*;
    use windows::core::HSTRING;

    // SAFETY: zero-access handles are closed before returning; every output buffer is
    // u64-aligned and passed with its size, and read only within the size returned.
    unsafe fn open(path: &str) -> Option<HANDLE> {
        unsafe {
            CreateFileW(
                &HSTRING::from(path),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
            .ok()
        }
    }
    unsafe fn query(device: HANDLE, id: STORAGE_PROPERTY_ID, out: &mut [u64]) -> Option<u32> {
        let q = STORAGE_PROPERTY_QUERY {
            PropertyId: id,
            QueryType: PropertyStandardQuery,
            ..Default::default()
        };
        let mut got = 0u32;
        unsafe {
            DeviceIoControl(
                device,
                IOCTL_STORAGE_QUERY_PROPERTY,
                Some((&raw const q).cast()),
                size_of::<STORAGE_PROPERTY_QUERY>() as u32,
                Some(out.as_mut_ptr().cast()),
                (out.len() * 8) as u32,
                Some(&mut got),
                None,
            )
            .ok()?;
        }
        Some(got)
    }

    let letter = mount.trim_end_matches('\\');
    if letter.len() != 2 || !letter.ends_with(':') {
        return None;
    }
    unsafe {
        let volume = open(&format!(r"\\.\{letter}"))?;
        let mut extents = [0u64; 16];
        // Without an OVERLAPPED structure the returned-bytes pointer is required.
        let mut returned = 0u32;
        let ok = DeviceIoControl(
            volume,
            IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
            None,
            0,
            Some(extents.as_mut_ptr().cast()),
            (extents.len() * 8) as u32,
            Some(&mut returned),
            None,
        )
        .is_ok()
            && returned as usize >= size_of::<VOLUME_DISK_EXTENTS>();
        let _ = CloseHandle(volume);
        let ext = &*extents.as_ptr().cast::<VOLUME_DISK_EXTENTS>();
        // Volumes spanning several disks are not described by one disk.
        if !ok || ext.NumberOfDiskExtents != 1 {
            return None;
        }
        let disk = open(&format!(r"\\.\PhysicalDrive{}", ext.Extents[0].DiskNumber))?;

        let mut seek = [0u64; 2];
        let media = match query(disk, StorageDeviceSeekPenaltyProperty, &mut seek) {
            Some(n) if n as usize >= size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() => {
                if (*seek.as_ptr().cast::<DEVICE_SEEK_PENALTY_DESCRIPTOR>()).IncursSeekPenalty {
                    Media::Hdd
                } else {
                    Media::Ssd
                }
            }
            _ => Media::Unknown,
        };

        let mut desc = [0u64; 128];
        let (mut bus, mut model) = (None, None);
        if let Some(n) = query(disk, StorageDeviceProperty, &mut desc)
            && n as usize >= size_of::<STORAGE_DEVICE_DESCRIPTOR>()
        {
            let d = &*desc.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>();
            bus = bus_name(d.BusType.0).map(String::from);
            let bytes = std::slice::from_raw_parts(desc.as_ptr().cast::<u8>(), n as usize);
            let text = |offset: u32| -> Option<String> {
                let start = offset as usize;
                if start == 0 || start >= bytes.len() {
                    return None;
                }
                let end = bytes[start..]
                    .iter()
                    .position(|b| *b == 0)
                    .map_or(bytes.len(), |p| start + p);
                let s = String::from_utf8_lossy(&bytes[start..end])
                    .trim()
                    .to_string();
                (!s.is_empty()).then_some(s)
            };
            model = match (text(d.VendorIdOffset), text(d.ProductIdOffset)) {
                (Some(v), Some(p)) if !p.starts_with(&v) => Some(format!("{v} {p}")),
                (_, Some(p)) => Some(p),
                (v, None) => v,
            };
        }
        let _ = CloseHandle(disk);
        Some(Physical { media, bus, model })
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn the_system_drive_is_listed_first_with_its_disk() {
        let drives = list();
        println!("{drives:#?}");
        let c = &drives[0];
        assert!(c.system);
        assert!(c.total_bytes > 0 && c.free_bytes <= c.total_bytes);
        assert_ne!(c.media, Media::Unknown, "seek penalty query failed");
        assert!(c.bus.is_some() && c.model.is_some());
    }
}
