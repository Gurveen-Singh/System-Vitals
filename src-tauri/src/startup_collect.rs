//! Reads startup items, sign-in events and unexpected shutdowns from Windows. Read-only.
use crate::eventlog;
use crate::ownership;
use crate::signature::{SignatureCache, SignatureInfo, SignatureStatus};
use crate::startup::*;
use std::collections::HashMap;
use std::path::Path;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const DAY_MS: i64 = 86_400_000;
const HISTORY_DAYS: i64 = 30;

/// An item as found, before its file is identified.
pub struct RawItem {
    pub source: StartupSource,
    pub trigger: StartupTrigger,
    pub name: String,
    pub command: String,
    /// Executable already known (shortcut target, task action).
    pub exe_hint: Option<String>,
    pub enabled: bool,
    /// For services: whether it is running now.
    pub service_running: Option<bool>,
    /// For tasks: stored in the \Microsoft\ task folder.
    pub in_microsoft_folder: bool,
}

pub fn collect(signatures: &SignatureCache) -> StartupReport {
    let mut problems = Vec::new();
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let mut raw = Vec::new();
    #[cfg(windows)]
    {
        let _com = win::Com::init();
        raw.extend(win::run_keys(&mut problems));
        raw.extend(win::startup_folders(&mut problems));
        raw.extend(win::scheduled_tasks(&mut problems));
        raw.extend(win::auto_services(&mut problems));
    }
    let running = running_programs();
    let items = raw
        .into_iter()
        .map(|r| identify(r, &root, signatures, &running))
        .collect();

    let since = format!(
        "TimeCreated[timediff(@SystemTime) <= {}]",
        HISTORY_DAYS * DAY_MS
    );
    let mut times = |channel: &str, filter: &str, label: &str| -> Vec<i64> {
        let xpath = format!("*[System[{filter} and {since}]]");
        match eventlog::query(channel, &xpath, 2000) {
            Ok(events) => events.into_iter().map(|e| e.time_ms).collect(),
            Err(e) => {
                problems.push(format!("{label}: {e}"));
                Vec::new()
            }
        }
    };
    let boots = times(
        "System",
        "Provider[@Name='Microsoft-Windows-Kernel-General'] and EventID=12",
        "Start-up history",
    );
    let unexpected_shutdowns = times(
        "System",
        "Provider[@Name='Microsoft-Windows-Kernel-Power'] and EventID=41",
        "Shutdown history",
    );
    let sign_ins = times(
        "Microsoft-Windows-User Profile Service/Operational",
        "EventID=1",
        "Sign-in history",
    );
    let launches = times(
        "Microsoft-Windows-Shell-Core/Operational",
        "EventID=9705",
        "Startup program launches",
    );
    let mut sign_ins = pair_sign_ins(&sign_ins, &launches);
    sign_ins.truncate(50);

    StartupReport {
        collected_ms: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64),
        items,
        sign_ins,
        boots,
        unexpected_shutdowns,
        problems,
    }
}

fn identify(
    r: RawItem,
    root: &str,
    signatures: &SignatureCache,
    running: &HashMap<String, Running>,
) -> StartupItem {
    let exe_path = r
        .exe_hint
        .map(|p| expand_env(&p))
        .or_else(|| executable(&r.command, root));
    let signature = exe_path.as_deref().map_or_else(
        || SignatureInfo::of(SignatureStatus::Unavailable),
        |p| signatures.get_now(Path::new(p)),
    );
    let microsoft = signature.status == SignatureStatus::Trusted
        && signature
            .publisher
            .as_deref()
            .is_some_and(|p| p.starts_with("Microsoft"))
        || (exe_path.is_none() && r.in_microsoft_folder);
    let now_s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let cores = std::thread::available_parallelism().map_or(1.0, |n| n.get() as f64);
    let found = exe_path
        .as_deref()
        .and_then(|p| running.get(&p.to_lowercase()))
        .map(|r| r.info(now_s, cores));
    let shared_host = exe_path
        .as_deref()
        .is_some_and(|p| p.to_lowercase().ends_with(r"\svchost.exe"));
    let running = match r.service_running {
        Some(false) => None,
        // A shared host's memory belongs to many services.
        Some(true) if shared_host => Some(RunningInfo::shared()),
        Some(true) => found.or(Some(RunningInfo::shared())),
        None => found,
    };
    StartupItem {
        source: r.source,
        trigger: r.trigger,
        name: r.name,
        command: r.command,
        exe_path,
        enabled: r.enabled,
        signature,
        microsoft,
        running,
    }
}

/// The executable a command line starts, if it can be found.
pub fn executable(command: &str, root: &str) -> Option<String> {
    let expanded = expand_env(command);
    ownership::service_executable(&expanded, root).or_else(|| {
        // A bare file name, such as "SecurityHealthSystray.exe", is looked up in System32.
        let first = expanded
            .trim()
            .trim_matches('"')
            .split_whitespace()
            .next()?;
        let candidate = format!(r"{}\System32\{first}", root.trim_end_matches('\\'));
        (!first.contains('\\')
            && first.to_lowercase().ends_with(".exe")
            && Path::new(&candidate).is_file())
        .then_some(candidate)
    })
}

fn expand_env(s: &str) -> String {
    #[cfg(windows)]
    {
        win::expand_env(s)
    }
    #[cfg(not(windows))]
    {
        s.to_string()
    }
}

/// The processes of one executable, combined.
#[derive(Default, Clone, Copy)]
struct Running {
    count: u32,
    mem: u64,
    cpu_ms: u64,
    read: u64,
    /// Earliest start, seconds since 1970.
    started_s: Option<u64>,
}

impl Running {
    fn info(&self, now_s: u64, cores: f64) -> RunningInfo {
        let avg = self.started_s.and_then(|s| {
            let secs = now_s.checked_sub(s)? as f64;
            (secs > 0.0).then(|| (self.cpu_ms as f64 / 1000.0 / secs / cores * 100.0).min(100.0))
        });
        RunningInfo {
            processes: self.count,
            mem_bytes: Some(self.mem),
            cpu_seconds: Some(self.cpu_ms as f64 / 1000.0),
            avg_cpu_percent: avg,
            read_bytes: Some(self.read),
            started_ms: self.started_s.map(|s| s as i64 * 1000),
        }
    }
}

/// Running processes by lower-case executable path.
fn running_programs() -> HashMap<String, Running> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_memory()
            .with_cpu()
            .with_disk_usage()
            .with_exe(UpdateKind::OnlyIfNotSet),
    );
    let mut out: HashMap<String, Running> = HashMap::new();
    for p in sys.processes().values() {
        if let Some(exe) = p.exe() {
            let e = out.entry(exe.to_string_lossy().to_lowercase()).or_default();
            e.count += 1;
            e.mem += p.memory();
            e.cpu_ms += p.accumulated_cpu_time();
            e.read += p.disk_usage().total_read_bytes;
            let start = p.start_time();
            if start > 0 {
                e.started_s = Some(e.started_s.map_or(start, |s| s.min(start)));
            }
        }
    }
    out
}

#[cfg(windows)]
mod win {
    use super::RawItem;
    use crate::startup::{StartupSource, StartupTrigger};
    use crate::winreg::{text, values};
    use std::collections::HashMap;
    use windows::Win32::System::Com::*;
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    use windows::Win32::System::Registry::*;
    use windows::Win32::System::Services::*;
    use windows::Win32::System::TaskScheduler::*;
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{BSTR, Interface, PCWSTR};

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// COM for this thread; uninitialized on drop when this call initialized it.
    pub struct Com(bool);

    impl Com {
        pub fn init() -> Self {
            // Must come first: uninitializing below must never tear the apartment down.
            crate::com::keep_apartment_alive();
            // SAFETY: balanced by CoUninitialize in Drop when it succeeded.
            Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: matches the successful CoInitializeEx above.
                unsafe { CoUninitialize() };
            }
        }
    }

    pub fn expand_env(s: &str) -> String {
        let src = wide(s);
        // SAFETY: the first call sizes the buffer, the second fills it.
        unsafe {
            let n = ExpandEnvironmentStringsW(PCWSTR(src.as_ptr()), None);
            if n == 0 {
                return s.to_string();
            }
            let mut buf = vec![0u16; n as usize];
            let n = ExpandEnvironmentStringsW(PCWSTR(src.as_ptr()), Some(&mut buf));
            if n == 0 || n as usize > buf.len() {
                return s.to_string();
            }
            String::from_utf16_lossy(&buf[..n as usize - 1])
        }
    }

    /// Task Manager's on/off switches. An odd first byte means turned off; no entry means on.
    fn approval(root: HKEY, which: &str) -> HashMap<String, bool> {
        values(root, &format!("{APPROVED}{which}"))
            .unwrap_or_default()
            .into_iter()
            .map(|(name, _, data)| {
                (
                    name.to_lowercase(),
                    crate::startup::switch_is_on(Some(&data)),
                )
            })
            .collect()
    }

    pub fn run_keys(problems: &mut Vec<String>) -> Vec<RawItem> {
        let keys = [
            (HKEY_CURRENT_USER, RUN, StartupSource::RunKeyUser, "Run"),
            (HKEY_LOCAL_MACHINE, RUN, StartupSource::RunKeyMachine, "Run"),
            (
                HKEY_LOCAL_MACHINE,
                RUN_32,
                StartupSource::RunKeyMachine,
                "Run32",
            ),
        ];
        let mut out = Vec::new();
        for (root, path, source, approved) in keys {
            let on = approval(root, approved);
            match values(root, path) {
                Ok(v) => out.extend(
                    v.into_iter()
                        .filter(|(_, kind, _)| *kind == REG_SZ.0 || *kind == REG_EXPAND_SZ.0)
                        .map(|(name, _, data)| RawItem {
                            enabled: on.get(&name.to_lowercase()).copied().unwrap_or(true),
                            source,
                            trigger: StartupTrigger::SignIn,
                            command: text(&data),
                            name,
                            exe_hint: None,
                            service_running: None,
                            in_microsoft_folder: false,
                        }),
                ),
                Err(e) => problems.push(format!("Startup registry key {path}: error {}", e.0)),
            }
        }
        out
    }

    pub fn startup_folders(problems: &mut Vec<String>) -> Vec<RawItem> {
        let folders = [
            (
                "APPDATA",
                HKEY_CURRENT_USER,
                StartupSource::StartupFolderUser,
            ),
            (
                "ProgramData",
                HKEY_LOCAL_MACHINE,
                StartupSource::StartupFolderAllUsers,
            ),
        ];
        let mut out = Vec::new();
        for (var, root, source) in folders {
            let Ok(base) = std::env::var(var) else {
                continue;
            };
            let dir =
                std::path::Path::new(&base).join(r"Microsoft\Windows\Start Menu\Programs\Startup");
            let entries = match std::fs::read_dir(&dir) {
                Ok(e) => e,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    problems.push(format!("Startup folder {}: {e}", dir.display()));
                    continue;
                }
            };
            let on = approval(root, "StartupFolder");
            for entry in entries.flatten() {
                let file = entry.file_name().to_string_lossy().into_owned();
                if file.eq_ignore_ascii_case("desktop.ini") {
                    continue;
                }
                let path = entry.path().to_string_lossy().into_owned();
                let (command, exe_hint) = if file.to_lowercase().ends_with(".lnk") {
                    match resolve_shortcut(&path) {
                        Some((target, args)) => (
                            format!("\"{target}\" {args}").trim().to_string(),
                            Some(target),
                        ),
                        None => (path.clone(), None),
                    }
                } else {
                    let exe = file.to_lowercase().ends_with(".exe").then(|| path.clone());
                    (path.clone(), exe)
                };
                out.push(RawItem {
                    source,
                    trigger: StartupTrigger::SignIn,
                    enabled: on.get(&file.to_lowercase()).copied().unwrap_or(true),
                    name: file.trim_end_matches(".lnk").to_string(),
                    command,
                    exe_hint,
                    service_running: None,
                    in_microsoft_folder: false,
                });
            }
        }
        out
    }

    /// Target and arguments of a shortcut file.
    pub fn resolve_shortcut(path: &str) -> Option<(String, String)> {
        let p = wide(path);
        // SAFETY: COM is initialized by the caller; buffers are sized by their slices.
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            link.cast::<IPersistFile>()
                .ok()?
                .Load(PCWSTR(p.as_ptr()), STGM_READ)
                .ok()?;
            let mut target = [0u16; 1024];
            link.GetPath(&mut target, std::ptr::null_mut(), 0).ok()?;
            let mut args = [0u16; 1024];
            let _ = link.GetArguments(&mut args);
            let s = |b: &[u16]| {
                String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
            };
            let target = s(&target);
            (!target.is_empty()).then(|| (target, s(&args)))
        }
    }

    pub fn scheduled_tasks(problems: &mut Vec<String>) -> Vec<RawItem> {
        let mut out = Vec::new();
        let mut unreadable = 0;
        // SAFETY: COM is initialized by the caller; all interfaces are released on drop.
        let result: windows::core::Result<()> = unsafe {
            (|| {
                let service: ITaskService =
                    CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
                let none = VARIANT::default();
                service.Connect(&none, &none, &none, &none)?;
                let root = service.GetFolder(&BSTR::from("\\"))?;
                walk(&root, &mut out, &mut unreadable);
                Ok(())
            })()
        };
        if let Err(e) = result {
            problems.push(format!("Scheduled tasks: {}", e.message()));
        } else if unreadable > 0 {
            problems.push(format!("Scheduled tasks: {unreadable} folders or tasks could not be read without administrator rights"));
        }
        out
    }

    /// SAFETY: COM must be initialized.
    unsafe fn walk(folder: &ITaskFolder, out: &mut Vec<RawItem>, unreadable: &mut u32) {
        unsafe {
            match folder.GetTasks(TASK_ENUM_HIDDEN.0) {
                Ok(tasks) => {
                    for i in 1..=tasks.Count().unwrap_or(0) {
                        match tasks.get_Item(&VARIANT::from(i)).and_then(|t| task(&t)) {
                            Ok(Some(item)) => out.push(item),
                            Ok(None) => {}
                            Err(_) => *unreadable += 1,
                        }
                    }
                }
                Err(_) => *unreadable += 1,
            }
            if let Ok(folders) = folder.GetFolders(0) {
                for i in 1..=folders.Count().unwrap_or(0) {
                    if let Ok(sub) = folders.get_Item(&VARIANT::from(i)) {
                        walk(&sub, out, unreadable);
                    }
                }
            }
        }
    }

    /// A task with a sign-in or start-up trigger, or `None` for other tasks.
    unsafe fn task(t: &IRegisteredTask) -> windows::core::Result<Option<RawItem>> {
        unsafe {
            let definition = t.Definition()?;
            let triggers = definition.Triggers()?;
            let mut count = 0;
            triggers.Count(&mut count)?;
            let mut trigger = None;
            for i in 1..=count {
                let mut kind = TASK_TRIGGER_TYPE2::default();
                triggers.get_Item(i)?.Type(&mut kind)?;
                if kind == TASK_TRIGGER_BOOT {
                    trigger = Some(StartupTrigger::StartUp);
                } else if kind == TASK_TRIGGER_LOGON && trigger.is_none() {
                    trigger = Some(StartupTrigger::SignIn);
                }
            }
            let Some(trigger) = trigger else {
                return Ok(None);
            };
            let actions = definition.Actions()?;
            let mut count = 0;
            actions.Count(&mut count)?;
            let mut command = String::from("(not a program: a built-in Windows action)");
            let mut exe_hint = None;
            for i in 1..=count {
                let action = actions.get_Item(i)?;
                let mut kind = TASK_ACTION_TYPE::default();
                action.Type(&mut kind)?;
                if kind == TASK_ACTION_EXEC {
                    let exec: IExecAction = action.cast()?;
                    let (mut path, mut args) = (BSTR::new(), BSTR::new());
                    exec.Path(&mut path)?;
                    let _ = exec.Arguments(&mut args);
                    let path = path.to_string().trim_matches('"').to_string();
                    command = format!("\"{path}\" {args}").trim().to_string();
                    exe_hint = Some(path);
                    break;
                }
            }
            let name = t.Path()?.to_string();
            Ok(Some(RawItem {
                source: StartupSource::ScheduledTask,
                trigger,
                enabled: t.Enabled()?.as_bool(),
                in_microsoft_folder: name.to_lowercase().starts_with(r"\microsoft\"),
                name,
                command,
                exe_hint,
                service_running: None,
            }))
        }
    }

    pub fn auto_services(problems: &mut Vec<String>) -> Vec<RawItem> {
        let mut out = Vec::new();
        // SAFETY: handles are closed below; buffers are u64-aligned, sized from the API,
        // and their string pointers are read while the buffers are alive.
        unsafe {
            let manager = match OpenSCManagerW(
                PCWSTR::null(),
                PCWSTR::null(),
                SC_MANAGER_ENUMERATE_SERVICE | SC_MANAGER_CONNECT,
            ) {
                Ok(m) => m,
                Err(e) => {
                    problems.push(format!("Services: {}", e.message()));
                    return out;
                }
            };
            let mut services = Vec::new();
            let mut resume = 0u32;
            let mut buf = vec![0u64; 32 * 1024];
            loop {
                let (mut needed, mut count) = (0u32, 0u32);
                let bytes =
                    std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), buf.len() * 8);
                let result = EnumServicesStatusExW(
                    manager,
                    SC_ENUM_PROCESS_INFO,
                    SERVICE_WIN32,
                    SERVICE_STATE_ALL,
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
                    if let (Ok(name), Ok(display)) =
                        (e.lpServiceName.to_string(), e.lpDisplayName.to_string())
                    {
                        services.push((
                            name,
                            display,
                            e.ServiceStatusProcess.dwCurrentState == SERVICE_RUNNING,
                        ));
                    }
                }
                if result.is_ok() || count == 0 || resume == 0 {
                    break;
                }
            }
            for (name, display, running) in services {
                let w = wide(&name);
                let Ok(service) = OpenServiceW(manager, PCWSTR(w.as_ptr()), SERVICE_QUERY_CONFIG)
                else {
                    continue;
                };
                let mut needed = 0u32;
                let _ = QueryServiceConfigW(service, None, 0, &mut needed);
                let mut config_buf = vec![0u64; (needed as usize).div_ceil(8).max(1)];
                let config = config_buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
                if needed > 0
                    && QueryServiceConfigW(service, Some(config), needed, &mut needed).is_ok()
                    && (*config).dwStartType == SERVICE_AUTO_START
                {
                    let mut delayed = [0u32; 1];
                    let bytes =
                        std::slice::from_raw_parts_mut(delayed.as_mut_ptr().cast::<u8>(), 4);
                    let is_delayed = QueryServiceConfig2W(
                        service,
                        SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
                        Some(bytes),
                        &mut needed,
                    )
                    .is_ok()
                        && delayed[0] != 0;
                    out.push(RawItem {
                        source: StartupSource::Service,
                        trigger: if is_delayed {
                            StartupTrigger::AutomaticDelayed
                        } else {
                            StartupTrigger::Automatic
                        },
                        name: display,
                        command: (*config).lpBinaryPathName.to_string().unwrap_or_default(),
                        exe_hint: None,
                        enabled: true,
                        service_running: Some(running),
                        in_microsoft_folder: false,
                    });
                }
                let _ = CloseServiceHandle(service);
            }
            let _ = CloseServiceHandle(manager);
        }
        out
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn commands_are_resolved_to_files() {
        let root = std::env::var("SystemRoot").unwrap();
        let notepad = format!(r"{root}\System32\notepad.exe");
        assert_eq!(
            executable(r"%windir%\System32\notepad.exe /a", &root).as_deref(),
            Some(notepad.as_str())
        );
        assert_eq!(
            executable("notepad.exe", &root).as_deref(),
            Some(notepad.as_str())
        );
        assert_eq!(executable("not-a-real-program.exe", &root), None);
    }

    #[test]
    fn shortcuts_are_resolved() {
        use windows::Win32::System::Com::*;
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
        use windows::core::{HSTRING, Interface};
        let com = win::Com::init();
        let root = std::env::var("SystemRoot").unwrap();
        let target = format!(r"{root}\System32\notepad.exe");
        let lnk = std::env::temp_dir().join(format!("sv-test-{}.lnk", std::process::id()));
        // SAFETY: COM is initialized above.
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(&HSTRING::from(target.as_str())).unwrap();
            link.SetArguments(&HSTRING::from("/x")).unwrap();
            link.cast::<IPersistFile>()
                .unwrap()
                .Save(&HSTRING::from(lnk.to_string_lossy().as_ref()), true)
                .unwrap();
        }
        let got = win::resolve_shortcut(&lnk.to_string_lossy());
        let _ = std::fs::remove_file(&lnk);
        // Windows paths are case-insensitive, and %SystemRoot% may be upper case.
        let (path, args) = got.unwrap();
        assert!(path.eq_ignore_ascii_case(&target), "{path} vs {target}");
        assert_eq!(args, "/x");

        // Releasing COM must not unload the libraries it loaded: unloading urlmon while it
        // was still in use crashed the process.
        drop(com);
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetModuleHandleW(name: *const u16) -> *mut std::ffi::c_void;
        }
        let urlmon: Vec<u16> = "urlmon.dll".encode_utf16().chain(Some(0)).collect();
        // SAFETY: a null-terminated name; the handle is only compared with null.
        assert!(!unsafe { GetModuleHandleW(urlmon.as_ptr()) }.is_null());
    }

    /// Prints what this machine starts automatically.
    #[test]
    #[ignore = "diagnostic report"]
    fn startup_report() {
        let started = std::time::Instant::now();
        let r = collect(&SignatureCache::new());
        println!("collected in {:?}", started.elapsed());
        println!("problems: {:?}", r.problems);
        println!(
            "boots: {}, unexpected: {}, sign-ins: {:?}",
            r.boots.len(),
            r.unexpected_shutdowns.len(),
            r.sign_ins
                .iter()
                .take(6)
                .map(|s| s.startup_after_ms)
                .collect::<Vec<_>>()
        );
        let mut counts = std::collections::BTreeMap::new();
        for i in &r.items {
            *counts
                .entry(format!(
                    "{:?} microsoft={} enabled={}",
                    i.source, i.microsoft, i.enabled
                ))
                .or_insert(0) += 1;
        }
        counts.iter().for_each(|(k, v)| println!("{v:4}  {k}"));
        for i in r.items.iter().filter(|i| !i.microsoft) {
            println!(
                "{:?} {:?} enabled={} {} | {:?} | {:?} | {:?}",
                i.source,
                i.trigger,
                i.enabled,
                i.name,
                i.exe_path,
                i.signature.publisher,
                i.running
            );
        }
    }
}
