//! Reads the power source, plan, power mode and battery capacity. Unprivileged and read-only.
use crate::power::{
    BatteryHealth, PowerMode, PowerPlan, PowerState, mode_from_guid, plan_from_guid,
};

#[cfg(windows)]
pub use win::{battery_health, power_state};

#[cfg(not(windows))]
pub fn power_state() -> Option<PowerState> {
    None
}

#[cfg(not(windows))]
pub fn battery_health() -> Option<BatteryHealth> {
    None
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::winreg::{HKEY_LOCAL_MACHINE, text, values};
    use windows::Win32::Devices::DeviceAndDriverInstallation::*;
    use windows::Win32::Foundation::*;
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Power::*;
    use windows::core::{GUID, PCWSTR};

    const POWER_SCHEMES: &str = r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";

    /// The plan Windows reports as active.
    fn active_plan() -> PowerPlan {
        let mut guid: *mut GUID = std::ptr::null_mut();
        // SAFETY: on success Windows allocates the GUID; it is freed with LocalFree below.
        let r = unsafe { PowerGetActiveScheme(None, &mut guid) };
        if r != ERROR_SUCCESS || guid.is_null() {
            return PowerPlan::Unknown;
        }
        // SAFETY: `guid` points to a GUID allocated by PowerGetActiveScheme.
        let value = unsafe { *guid };
        // SAFETY: PowerGetActiveScheme documents freeing the result with LocalFree.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(guid.cast())));
        }
        plan_from_guid(&format!("{value:?}"))
    }

    /// The power mode slider for the given source, from the registry Windows keeps it in.
    fn mode(on_battery: bool) -> PowerMode {
        let name = if on_battery {
            "ActiveOverlayDcPowerScheme"
        } else {
            "ActiveOverlayAcPowerScheme"
        };
        match values(HKEY_LOCAL_MACHINE, POWER_SCHEMES) {
            Ok(v) => v
                .into_iter()
                .find(|(n, _, _)| n.eq_ignore_ascii_case(name))
                .map_or(PowerMode::Unknown, |(_, _, data)| {
                    mode_from_guid(&text(&data))
                }),
            Err(_) => PowerMode::Unknown,
        }
    }

    pub fn power_state() -> Option<PowerState> {
        let mut s = SYSTEM_POWER_STATUS::default();
        // SAFETY: `s` is a valid out-parameter.
        unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
        let on_battery = match s.ACLineStatus {
            0 => Some(true),
            1 => Some(false),
            _ => None,
        };
        // 128: no system battery; 255: unknown.
        let has_battery = s.BatteryFlag != 128 && s.BatteryFlag != 255;
        Some(PowerState {
            on_battery,
            has_battery,
            battery_percent: (has_battery && s.BatteryLifePercent <= 100)
                .then_some(f64::from(s.BatteryLifePercent)),
            battery_saver: s.SystemStatusFlag == 1,
            plan: active_plan(),
            mode: on_battery.map_or(PowerMode::Unknown, mode),
        })
    }

    /// Device paths of the batteries Windows knows.
    fn battery_paths() -> Vec<Vec<u16>> {
        let mut len = 0u32;
        // SAFETY: sizes the list; the buffer is filled below with that size.
        unsafe {
            if CM_Get_Device_Interface_List_SizeW(
                &mut len,
                &GUID_DEVCLASS_BATTERY,
                PCWSTR::null(),
                CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
            ) != CR_SUCCESS
                || len <= 1
            {
                return vec![];
            }
            let mut buf = vec![0u16; len as usize];
            if CM_Get_Device_Interface_ListW(
                &GUID_DEVCLASS_BATTERY,
                PCWSTR::null(),
                &mut buf,
                CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
            ) != CR_SUCCESS
            {
                return vec![];
            }
            // A double-NUL-terminated list of paths.
            buf.split(|c| *c == 0)
                .filter(|p| !p.is_empty())
                .map(|p| p.iter().copied().chain(Some(0)).collect())
                .collect()
        }
    }

    fn read_battery(path: &[u16]) -> Option<BatteryHealth> {
        // SAFETY: `path` is NUL-terminated; the handle is closed before returning.
        unsafe {
            let h = CreateFileW(
                PCWSTR(path.as_ptr()),
                (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
            .ok()?;
            let result = (|| {
                let wait = 0u32;
                let mut tag = 0u32;
                let mut got = 0u32;
                DeviceIoControl(
                    h,
                    IOCTL_BATTERY_QUERY_TAG,
                    Some((&wait as *const u32).cast()),
                    4,
                    Some((&mut tag as *mut u32).cast()),
                    4,
                    Some(&mut got),
                    None,
                )
                .ok()?;
                if tag == 0 {
                    return None;
                }
                let query = BATTERY_QUERY_INFORMATION {
                    BatteryTag: tag,
                    InformationLevel: BatteryInformation,
                    AtRate: 0,
                };
                let mut info = BATTERY_INFORMATION::default();
                DeviceIoControl(
                    h,
                    IOCTL_BATTERY_QUERY_INFORMATION,
                    Some((&query as *const BATTERY_QUERY_INFORMATION).cast()),
                    size_of::<BATTERY_QUERY_INFORMATION>() as u32,
                    Some((&mut info as *mut BATTERY_INFORMATION).cast()),
                    size_of::<BATTERY_INFORMATION>() as u32,
                    Some(&mut got),
                    None,
                )
                .ok()?;
                // Some batteries report relative units (Capabilities bit 0x40000000) rather
                // than mWh; the ratio still holds, but the figures are not mWh.
                (info.DesignedCapacity > 0 && info.FullChargedCapacity > 0).then_some(
                    BatteryHealth {
                        design_mwh: info.DesignedCapacity,
                        full_charge_mwh: info.FullChargedCapacity,
                        cycle_count: (info.CycleCount > 0).then_some(info.CycleCount),
                    },
                )
            })();
            let _ = CloseHandle(h);
            result
        }
    }

    /// The first battery's capacity figures; `None` without a battery or when unreadable.
    pub fn battery_health() -> Option<BatteryHealth> {
        battery_paths().iter().find_map(|p| read_battery(p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_state_is_read() {
        let p = power_state().expect("GetSystemPowerStatus works on every Windows machine");
        if let Some(pct) = p.battery_percent {
            assert!((0.0..=100.0).contains(&pct));
        }
        assert_ne!(p.plan, PowerPlan::Unknown);
    }

    #[test]
    fn battery_figures_are_consistent_when_present() {
        if let Some(b) = battery_health() {
            assert!(b.design_mwh > 0 && b.full_charge_mwh > 0);
            let pct = b.percent_of_design().unwrap();
            assert!(pct > 5.0 && pct < 150.0, "{pct}");
        }
    }

    #[test]
    #[ignore = "diagnostic report"]
    fn power_report() {
        println!("{:#?}", power_state());
        println!("{:#?}", battery_health());
        if let Some(b) = battery_health() {
            println!("{:.0}% of design", b.percent_of_design().unwrap());
        }
    }
}
