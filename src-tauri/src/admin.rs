//! Administrator actions (docs/elevation-plan.md). The main app never runs elevated: for each
//! approved action it starts `system-vitals-admin.exe` through the Windows administrator prompt.
//! The helper performs one allowlisted action, checks the request itself, sends its answer
//! through a named pipe that only the helper's own process may use, and exits.
use crate::remediation::{
    Locations, MachineError, MachineKey, MachineWriter, apply_machine_switch,
};
use serde::{Deserialize, Serialize};

pub const HELPER_EXE: &str = "system-vitals-admin.exe";
const PIPE_PREFIX: &str = r"\\.\pipe\system-vitals-";
/// Longest the app waits for the prompt to be answered and the action to finish.
const HELPER_TIMEOUT_MS: u32 = 120_000;
const MAX_ANSWER_BYTES: usize = 1 << 20;

/// The only things the helper does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Read start-up timing from the Diagnostics-Performance log.
    BootTiming,
    /// Set or remove one machine-wide startup switch.
    SetSwitch {
        key: MachineKey,
        name: String,
        data: Option<Vec<u8>>,
    },
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || s.len() > 4096 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

/// A valid pipe name: the fixed prefix and 16 hex digits.
pub fn valid_pipe(name: &str) -> bool {
    name.strip_prefix(PIPE_PREFIX)
        .is_some_and(|id| id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

impl Request {
    /// Command-line arguments: plain tokens only (names are hex), so nothing needs quoting.
    pub fn to_args(&self, pipe: &str) -> Vec<String> {
        match self {
            Request::BootTiming => vec!["boot-timing".into(), pipe.into()],
            Request::SetSwitch { key, name, data } => vec![
                "set-switch".into(),
                key.as_str().into(),
                hex(name.as_bytes()),
                data.as_deref().map_or_else(|| "delete".into(), hex),
                pipe.into(),
            ],
        }
    }

    /// Parses and checks the helper's arguments; anything unexpected is refused.
    pub fn from_args(args: &[String]) -> Result<(Request, String), String> {
        let bad = || "unrecognised request".to_string();
        let (request, pipe) = match args {
            [action, pipe] if action == "boot-timing" => (Request::BootTiming, pipe),
            [action, key, name, data, pipe] if action == "set-switch" => {
                let key = MachineKey::parse(key).ok_or_else(bad)?;
                let name = String::from_utf8(unhex(name).ok_or_else(bad)?).map_err(|_| bad())?;
                if name.is_empty() || name.chars().any(char::is_control) {
                    return Err(bad());
                }
                let data = match data.as_str() {
                    "delete" => None,
                    d => Some(unhex(d).ok_or_else(bad)?),
                };
                (Request::SetSwitch { key, name, data }, pipe)
            }
            _ => return Err(bad()),
        };
        if !valid_pipe(pipe) {
            return Err(bad());
        }
        Ok((request, pipe.clone()))
    }
}

/// One start of Windows, from Diagnostics-Performance event 100.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct BootRecord {
    pub at_ms: i64,
    /// From switching on until the desktop is usable, as Windows measures it.
    pub boot_ms: i64,
    /// Until the desktop appears.
    pub main_path_ms: Option<i64>,
    /// From the desktop until the system is idle.
    pub post_boot_ms: Option<i64>,
}

/// Something Windows reported as slowing a start (events 101-110).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct BootDelay {
    pub at_ms: i64,
    /// "application", "driver", "service", ... from the event ID.
    pub kind: String,
    /// The name Windows recorded (untrusted text: display only).
    pub name: String,
    pub total_ms: Option<i64>,
    pub degradation_ms: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct BootTiming {
    /// Newest first.
    pub boots: Vec<BootRecord>,
    pub delays: Vec<BootDelay>,
    pub read_ms: i64,
}

/// What the helper sends back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub ok: bool,
    pub message: String,
    pub boot: Option<BootTiming>,
}

fn delay_kind(id: u32) -> &'static str {
    match id {
        101 => "application",
        102 => "driver",
        103 => "service",
        104 => "disk cache",
        105 => "device",
        106 => "background optimisation",
        107 => "application",
        108 => "configuration",
        109 => "device",
        110 => "session",
        _ => "other",
    }
}

/// Turns Diagnostics-Performance events into start-up records. Pure, for tests.
pub fn boot_timing_from(events: &[crate::eventlog::Event], now_ms: i64) -> BootTiming {
    let num = |e: &crate::eventlog::Event, f: &str| e.field(f, usize::MAX)?.parse::<i64>().ok();
    let mut t = BootTiming {
        read_ms: now_ms,
        ..Default::default()
    };
    for e in events {
        match e.id {
            100 => {
                if let Some(boot_ms) = num(e, "BootTime").filter(|v| *v > 0) {
                    t.boots.push(BootRecord {
                        at_ms: e.time_ms,
                        boot_ms,
                        main_path_ms: num(e, "MainPathBootTime"),
                        post_boot_ms: num(e, "BootPostBootTime"),
                    });
                }
            }
            101..=110 => t.delays.push(BootDelay {
                at_ms: e.time_ms,
                kind: delay_kind(e.id).into(),
                name: e
                    .field("FriendlyName", usize::MAX)
                    .or_else(|| e.field("Name", usize::MAX))
                    .unwrap_or("unknown")
                    .chars()
                    .take(200)
                    .collect(),
                total_ms: num(e, "TotalTime"),
                degradation_ms: num(e, "DegradationTime"),
            }),
            _ => {}
        }
    }
    t.boots.sort_by_key(|b| std::cmp::Reverse(b.at_ms));
    t.delays.sort_by_key(|d| std::cmp::Reverse(d.at_ms));
    t
}

/// Runs a request inside the helper (already elevated).
pub fn perform(request: &Request, now_ms: i64) -> Answer {
    match request {
        Request::BootTiming => {
            let xpath = "*[System[(EventID>=100 and EventID<=110)]]";
            match crate::eventlog::query(
                "Microsoft-Windows-Diagnostics-Performance/Operational",
                xpath,
                500,
            ) {
                Ok(events) => Answer {
                    ok: true,
                    message: format!("{} events read", events.len()),
                    boot: Some(boot_timing_from(&events, now_ms)),
                },
                Err(e) => Answer {
                    ok: false,
                    message: format!("could not read the start-up log: {e}"),
                    boot: None,
                },
            }
        }
        Request::SetSwitch { key, name, data } => {
            match apply_machine_switch(&Locations::system(), *key, name, data.as_deref()) {
                Ok(()) => Answer {
                    ok: true,
                    message: "switch written".into(),
                    boot: None,
                },
                Err(e) => Answer {
                    ok: false,
                    message: e,
                    boot: None,
                },
            }
        }
    }
}

/// Why an administrator action did not complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdminError {
    Declined,
    Failed(String),
}

impl std::fmt::Display for AdminError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AdminError::Declined => write!(
                f,
                "the Windows administrator prompt was declined; nothing was changed"
            ),
            AdminError::Failed(m) => write!(f, "{m}"),
        }
    }
}

/// Whether the helper can be used, and how far it can be trusted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct HelperStatus {
    pub available: bool,
    /// Installed under Program Files, where only administrators can replace it.
    pub protected_location: bool,
    /// The app and the helper carry the same valid signature.
    pub signed: bool,
    pub problem: Option<String>,
}

#[cfg(windows)]
pub use win::{helper_status, run};

/// Writes machine-wide startup switches through the helper.
pub struct HelperWriter;

impl MachineWriter for HelperWriter {
    fn set(&self, key: MachineKey, name: &str, data: Option<&[u8]>) -> Result<(), MachineError> {
        #[cfg(windows)]
        {
            let request = Request::SetSwitch {
                key,
                name: name.into(),
                data: data.map(<[u8]>::to_vec),
            };
            match run(&request) {
                Ok(a) if a.ok => Ok(()),
                Ok(a) => Err(MachineError::Failed(a.message)),
                Err(AdminError::Declined) => Err(MachineError::Declined),
                Err(AdminError::Failed(m)) => Err(MachineError::Failed(m)),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (key, name, data);
            Err(MachineError::Failed("not supported".into()))
        }
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::signature::{SignatureInfo, SignatureStatus};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows::Win32::Foundation::*;
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::Pipes::*;
    use windows::Win32::System::Threading::*;
    use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::PCWSTR;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn helper_path() -> Option<PathBuf> {
        Some(std::env::current_exe().ok()?.parent()?.join(HELPER_EXE))
    }

    fn under_program_files(p: &Path) -> bool {
        let p = p.to_string_lossy().to_lowercase();
        ["ProgramFiles", "ProgramFiles(x86)"].iter().any(|v| {
            std::env::var(v).is_ok_and(|root| {
                let root = root.to_lowercase();
                p.starts_with(&format!("{}\\", root.trim_end_matches('\\')))
            })
        })
    }

    fn signature(p: &Path) -> SignatureInfo {
        crate::signature::SignatureCache::new().get_now(p)
    }

    pub fn helper_status() -> HelperStatus {
        let Some(path) = helper_path() else {
            return HelperStatus {
                available: false,
                protected_location: false,
                signed: false,
                problem: Some("the app's own location could not be read".into()),
            };
        };
        if !path.is_file() {
            return HelperStatus {
                available: false,
                protected_location: false,
                signed: false,
                problem: Some(format!(
                    "{HELPER_EXE} is not installed next to System Vitals"
                )),
            };
        }
        let app = std::env::current_exe().map(|p| signature(&p)).ok();
        let helper = signature(&path);
        let app_signed = app
            .as_ref()
            .is_some_and(|s| s.status == SignatureStatus::Trusted);
        let same = app_signed
            && helper.status == SignatureStatus::Trusted
            && helper.publisher == app.as_ref().and_then(|a| a.publisher.clone());
        // A signed app refuses a helper that is not signed by the same publisher.
        let problem = (app_signed && !same).then(|| {
            "the administrator helper is not signed by the same publisher as the app".into()
        });
        HelperStatus {
            available: problem.is_none(),
            protected_location: under_program_files(&path),
            signed: same,
            problem,
        }
    }

    struct Handle(HANDLE);
    // SAFETY: a pipe handle may be used from another thread; each is closed once, by Drop.
    unsafe impl Send for Handle {}
    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: owned handle, closed once.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    fn pipe_name() -> String {
        let mut bytes = [0u8; 8];
        // Unpredictable enough for a name another program must not guess in advance; the
        // client's process ID is checked anyway.
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()) as u64
            ^ (u64::from(std::process::id()) << 32);
        bytes.copy_from_slice(&seed.to_le_bytes());
        format!("{PIPE_PREFIX}{}", hex(&bytes))
    }

    /// Runs one request in the helper, through the Windows administrator prompt.
    pub fn run(request: &Request) -> Result<Answer, AdminError> {
        crate::com::keep_apartment_alive();
        let status = helper_status();
        if !status.available {
            return Err(AdminError::Failed(status.problem.unwrap_or_default()));
        }
        let helper = helper_path().ok_or_else(|| AdminError::Failed("no helper path".into()))?;
        let pipe = pipe_name();
        let pw = wide(&pipe);
        // SAFETY: valid name; the handle is owned by `Handle`.
        let server = unsafe {
            CreateNamedPipeW(
                PCWSTR(pw.as_ptr()),
                PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                0,
                MAX_ANSWER_BYTES as u32,
                0,
                None,
            )
        };
        if server.is_invalid() {
            return Err(AdminError::Failed(
                "could not create the answer pipe".into(),
            ));
        }
        let server = Handle(server);
        let helper_pid = Arc::new(AtomicU32::new(0));
        let reader = {
            let pid = Arc::clone(&helper_pid);
            std::thread::spawn(move || -> Result<Vec<u8>, String> {
                let server = server;
                // SAFETY: `server` is a valid pipe handle owned by this thread.
                unsafe {
                    if let Err(e) = ConnectNamedPipe(server.0, None)
                        && e.code() != ERROR_PIPE_CONNECTED.to_hresult()
                    {
                        return Err("the helper did not connect".into());
                    }
                    let mut client = 0u32;
                    GetNamedPipeClientProcessId(server.0, &mut client)
                        .map_err(|_| "unknown client".to_string())?;
                    // Wait briefly for the launcher to record the helper's process ID.
                    for _ in 0..50 {
                        if pid.load(Ordering::SeqCst) != 0 {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    if client != pid.load(Ordering::SeqCst) {
                        return Err("the answer did not come from the helper".into());
                    }
                    let mut out = Vec::new();
                    let mut buf = [0u8; 8192];
                    loop {
                        let mut n = 0u32;
                        match ReadFile(server.0, Some(&mut buf), Some(&mut n), None) {
                            Ok(()) if n > 0 => out.extend_from_slice(&buf[..n as usize]),
                            _ => break,
                        }
                        if out.len() > MAX_ANSWER_BYTES {
                            return Err("answer too large".into());
                        }
                    }
                    Ok(out)
                }
            })
        };

        let file = wide(&helper.to_string_lossy());
        let params = wide(&request.to_args(&pipe).join(" "));
        let verb = wide("runas");
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(params.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        let started = std::time::Instant::now();
        // SAFETY: `info` and the strings it points to outlive the call.
        let launched = unsafe { ShellExecuteExW(&mut info) };
        let unblock = || {
            // Ends a ConnectNamedPipe that no helper will satisfy.
            // SAFETY: opening and closing our own pipe as a client.
            unsafe {
                if let Ok(h) = CreateFileW(
                    PCWSTR(pw.as_ptr()),
                    FILE_GENERIC_WRITE.0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    None,
                ) {
                    let _ = CloseHandle(h);
                }
            }
        };
        if let Err(e) = launched {
            unblock();
            let _ = reader.join();
            return Err(if e.code() == ERROR_CANCELLED.to_hresult() {
                AdminError::Declined
            } else {
                AdminError::Failed(format!("the helper could not be started: {}", e.message()))
            });
        }
        let process = Handle(info.hProcess);
        // SAFETY: valid process handle from ShellExecuteExW.
        let pid = unsafe { GetProcessId(process.0) };
        helper_pid.store(pid, Ordering::SeqCst);
        // SAFETY: valid process handle.
        let waited = unsafe { WaitForSingleObject(process.0, HELPER_TIMEOUT_MS) };
        if waited != WAIT_OBJECT_0 {
            unblock();
            let _ = reader.join();
            return Err(AdminError::Failed(
                "the helper did not finish in time".into(),
            ));
        }
        // The helper has exited; if it never connected, release the reader.
        std::thread::sleep(std::time::Duration::from_millis(100));
        if !reader.is_finished() {
            unblock();
        }
        let bytes = reader
            .join()
            .map_err(|_| AdminError::Failed("the answer could not be read".into()))?
            .map_err(AdminError::Failed)?;
        let answer: Answer = serde_json::from_slice(&bytes)
            .map_err(|_| AdminError::Failed("the helper gave no answer".into()))?;
        log::info!(
            "administrator action finished: ok {}, {} ms",
            answer.ok,
            started.elapsed().as_millis()
        );
        Ok(answer)
    }
}

/// Sends the answer from inside the helper.
#[cfg(windows)]
pub fn send_answer(pipe: &str, answer: &Answer) -> Result<(), String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Storage::FileSystem::*;
    use windows::core::PCWSTR;
    if !valid_pipe(pipe) {
        return Err("bad pipe name".into());
    }
    let bytes = serde_json::to_vec(answer).map_err(|e| e.to_string())?;
    let name: Vec<u16> = pipe.encode_utf16().chain(Some(0)).collect();
    // SAFETY: the handle is closed below; the buffer outlives the write.
    unsafe {
        let h = CreateFileW(
            PCWSTR(name.as_ptr()),
            FILE_GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            // A pipe only: never follow a path to a file.
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
        .map_err(|e| e.message())?;
        let mut written = 0u32;
        let r = WriteFile(h, Some(&bytes), Some(&mut written), None);
        let _ = FlushFileBuffers(h);
        let _ = CloseHandle(h);
        r.map_err(|e| e.message())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eventlog::Event;

    const PIPE: &str = r"\\.\pipe\system-vitals-0123456789abcdef";

    #[test]
    fn requests_round_trip_through_arguments() {
        for r in [
            Request::BootTiming,
            Request::SetSwitch {
                key: MachineKey::Run32,
                name: "Vendor Tray \"quoted\" & more".into(),
                data: Some(vec![3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]),
            },
            Request::SetSwitch {
                key: MachineKey::StartupFolder,
                name: "App.lnk".into(),
                data: None,
            },
        ] {
            let args = r.to_args(PIPE);
            assert!(
                args.iter().all(|a| !a.contains(' ') && !a.contains('"')),
                "{args:?}"
            );
            assert_eq!(Request::from_args(&args).unwrap(), (r, PIPE.to_string()));
        }
    }

    #[test]
    fn anything_unexpected_is_refused() {
        let ok = Request::SetSwitch {
            key: MachineKey::Run,
            name: "A".into(),
            data: None,
        }
        .to_args(PIPE);
        let with = |i: usize, v: &str| {
            let mut a = ok.clone();
            a[i] = v.into();
            a
        };
        for args in [
            vec![],
            vec!["run-anything".into(), PIPE.into()],
            with(1, "services"),
            with(2, "zz"),
            with(2, ""),
            with(2, &hex(b"bad\nname")),
            with(3, "abc"),
            with(4, r"\\.\pipe\other-0123456789abcdef"),
            with(4, r"C:\Windows\System32\config\SAM"),
            vec!["boot-timing".into(), r"\\.\pipe\system-vitals-short".into()],
        ] {
            assert!(Request::from_args(&args).is_err(), "{args:?}");
        }
    }

    fn event(id: u32, at: i64, data: &[(&str, &str)]) -> Event {
        Event {
            id,
            time_ms: at,
            data: data
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
        }
    }

    #[test]
    fn boot_events_become_records_newest_first() {
        let t = boot_timing_from(
            &[
                event(
                    100,
                    1,
                    &[
                        ("BootTime", "41000"),
                        ("MainPathBootTime", "21000"),
                        ("BootPostBootTime", "20000"),
                    ],
                ),
                event(100, 2, &[("BootTime", "38000")]),
                event(
                    103,
                    2,
                    &[
                        ("FriendlyName", "Vendor Update Service"),
                        ("TotalTime", "9000"),
                        ("DegradationTime", "6000"),
                    ],
                ),
                event(100, 3, &[("BootTime", "0")]),
            ],
            99,
        );
        assert_eq!(t.boots.len(), 2);
        assert_eq!(
            (
                t.boots[0].at_ms,
                t.boots[0].boot_ms,
                t.boots[0].main_path_ms
            ),
            (2, 38_000, None)
        );
        assert_eq!(t.boots[1].post_boot_ms, Some(20_000));
        assert_eq!(t.delays[0].kind, "service");
        assert_eq!(t.delays[0].name, "Vendor Update Service");
        assert_eq!(t.delays[0].degradation_ms, Some(6000));
    }
}
