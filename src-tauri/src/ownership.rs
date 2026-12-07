//! Read-only lookups of what a process id owns: Windows services and visible windows.
use std::collections::{HashMap, HashSet};

#[cfg(not(windows))]
pub fn services_by_pid() -> HashMap<u32, Vec<String>> {
    HashMap::new()
}

#[cfg(not(windows))]
pub fn pids_with_windows() -> HashSet<u32> {
    HashSet::new()
}

#[cfg(not(windows))]
pub fn service_command_line(_name: &str) -> Option<String> {
    None
}

#[cfg(windows)]
pub use win::{pids_with_windows, service_command_line, services_by_pid};

/// The executable named by a service command line, e.g. `"C:\a b\s.exe" -k`.
/// `None` unless it resolves to an absolute path ending in `.exe`.
pub fn service_executable(command_line: &str, system_root: &str) -> Option<String> {
    let line = command_line.trim();
    let raw = match line.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        // Unquoted paths may contain spaces; the program ends at the first ".exe".
        None => &line[..line.to_ascii_lowercase().find(".exe")? + 4],
    };
    let root = system_root.trim_end_matches('\\');
    let lower = raw.to_ascii_lowercase();
    let path = ["%systemroot%\\", "%windir%\\", "\\systemroot\\"]
        .iter()
        .find(|p| lower.starts_with(*p))
        .map(|p| format!("{root}\\{}", &raw[p.len()..]))
        .or_else(|| {
            lower
                .starts_with("system32\\")
                .then(|| format!("{root}\\{raw}"))
        })
        .unwrap_or_else(|| raw.strip_prefix("\\??\\").unwrap_or(raw).to_string());
    let absolute = path.as_bytes().get(1..3) == Some(b":\\");
    (absolute && path.to_ascii_lowercase().ends_with(".exe")).then_some(path)
}

#[cfg(windows)]
mod win {
    use super::*;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::System::Services::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible,
    };
    use windows::core::{BOOL, PCWSTR};

    /// Running Win32 services grouped by hosting process. Empty if enumeration is denied.
    pub fn services_by_pid() -> HashMap<u32, Vec<String>> {
        let mut out: HashMap<u32, Vec<String>> = HashMap::new();
        // SAFETY: the buffer is u64-aligned, its length is passed with it, and the returned
        // entries (with their string pointers) are read only while the buffer is alive.
        unsafe {
            let Ok(manager) =
                OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE)
            else {
                return out;
            };
            let mut resume = 0u32;
            let mut buf = vec![0u64; 32 * 1024]; // 256 KiB, the documented maximum
            loop {
                let (mut needed, mut count) = (0u32, 0u32);
                let bytes =
                    std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), buf.len() * 8);
                let result = EnumServicesStatusExW(
                    manager,
                    SC_ENUM_PROCESS_INFO,
                    SERVICE_WIN32,
                    SERVICE_ACTIVE,
                    Some(bytes),
                    &mut needed,
                    &mut count,
                    Some(&mut resume),
                    PCWSTR::null(),
                );
                let entries = std::slice::from_raw_parts(
                    buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
                    count as usize,
                );
                for e in entries {
                    if let Ok(name) = e.lpServiceName.to_string() {
                        out.entry(e.ServiceStatusProcess.dwProcessId)
                            .or_default()
                            .push(name);
                    }
                }
                // An error with a non-zero resume handle means more entries remain.
                if result.is_ok() || count == 0 || resume == 0 {
                    break;
                }
            }
            let _ = CloseServiceHandle(manager);
        }
        out
    }

    /// The command line a service is configured to run. Readable without elevation for
    /// most services.
    pub fn service_command_line(name: &str) -> Option<String> {
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        // SAFETY: handles are closed below; the buffer is u64-aligned, sized by the first
        // call, and its string pointers are read while it is alive.
        unsafe {
            let manager =
                OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT).ok()?;
            let result = OpenServiceW(manager, PCWSTR(wide.as_ptr()), SERVICE_QUERY_CONFIG)
                .ok()
                .and_then(|service| {
                    let mut needed = 0u32;
                    let _ = QueryServiceConfigW(service, None, 0, &mut needed);
                    let mut buf = vec![0u64; (needed as usize).div_ceil(8).max(1)];
                    let config = buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
                    let line = (needed > 0
                        && QueryServiceConfigW(service, Some(config), needed, &mut needed).is_ok())
                    .then(|| (*config).lpBinaryPathName.to_string().ok())
                    .flatten();
                    let _ = CloseServiceHandle(service);
                    line
                });
            let _ = CloseServiceHandle(manager);
            result
        }
    }

    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: lparam is the `&mut HashSet` passed to EnumWindows below.
        unsafe {
            if IsWindowVisible(hwnd).as_bool() && GetWindowTextLengthW(hwnd) > 0 {
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                (*(lparam.0 as *mut HashSet<u32>)).insert(pid);
            }
        }
        true.into()
    }

    /// Processes owning at least one visible, titled top-level window in this session.
    pub fn pids_with_windows() -> HashSet<u32> {
        let mut set = HashSet::new();
        // SAFETY: the set outlives the synchronous enumeration.
        unsafe {
            let _ = EnumWindows(Some(collect), LPARAM((&raw mut set) as isize));
        }
        set
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn service_command_lines_are_parsed() {
        let root = r"C:\Windows";
        let exe = |line| service_executable(line, root);
        assert_eq!(
            exe(r"%SystemRoot%\system32\svchost.exe -k netsvcs -p").as_deref(),
            Some(r"C:\Windows\system32\svchost.exe")
        );
        assert_eq!(
            exe(r#""C:\Program Files\A B\s.exe" --run"#).as_deref(),
            Some(r"C:\Program Files\A B\s.exe")
        );
        assert_eq!(
            exe(r"C:\Program Files\A B\s.EXE /svc").as_deref(),
            Some(r"C:\Program Files\A B\s.EXE")
        );
        assert_eq!(exe(r"System32\drivers\x.sys"), None);
        assert_eq!(exe("relative.exe"), None);
        assert_eq!(exe(""), None);
    }

    #[test]
    fn a_configured_service_path_can_be_read() {
        let line = service_command_line("RpcSs").unwrap();
        assert!(line.to_lowercase().contains("svchost.exe"), "{line}");
    }

    #[test]
    fn running_services_are_mapped_to_processes() {
        let map = services_by_pid();
        // The RPC service is always running on Windows.
        assert!(
            map.values()
                .flatten()
                .any(|s| s.eq_ignore_ascii_case("RpcSs"))
        );
    }
}
