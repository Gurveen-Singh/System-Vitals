//! Reads Windows health events and the pending-restart state. Read-only.
use crate::eventlog::{self, Event};
use crate::health::*;
use std::collections::HashMap;

const HISTORY_MS: i64 = 30 * 86_400_000;
const MAX_PER_QUERY: usize = 500;

struct Source {
    label: &'static str,
    channel: &'static str,
    provider: &'static str,
    ids: &'static [u32],
    /// Only critical, error and warning entries.
    problems_only: bool,
}

const SOURCES: &[Source] = &[
    Source {
        label: "Program crashes",
        channel: "Application",
        provider: "Application Error",
        ids: &[1000],
        problems_only: false,
    },
    Source {
        label: "Program freezes",
        channel: "Application",
        provider: "Application Hang",
        ids: &[1002],
        problems_only: false,
    },
    Source {
        label: "Blue screens",
        channel: "System",
        provider: "Microsoft-Windows-WER-SystemErrorReporting",
        ids: &[1001],
        problems_only: false,
    },
    Source {
        label: "Service failures",
        channel: "System",
        provider: "Service Control Manager",
        ids: &[7000, 7009, 7011, 7031, 7034],
        problems_only: false,
    },
    Source {
        label: "Driver failures",
        channel: "System",
        provider: "Microsoft-Windows-Kernel-PnP",
        ids: &[219],
        problems_only: false,
    },
    Source {
        label: "Hardware errors",
        channel: "System",
        provider: "Microsoft-Windows-WHEA-Logger",
        ids: &[],
        problems_only: true,
    },
    Source {
        label: "Disk errors",
        channel: "System",
        provider: "disk",
        ids: &[7, 51, 153],
        problems_only: false,
    },
    Source {
        label: "File system errors",
        channel: "System",
        provider: "Microsoft-Windows-Ntfs",
        ids: &[55],
        problems_only: true,
    },
    Source {
        label: "Windows Update",
        channel: "System",
        provider: "Microsoft-Windows-WindowsUpdateClient",
        ids: &[19, 20],
        problems_only: false,
    },
];

fn xpath(s: &Source) -> String {
    let mut parts = vec![format!("Provider[@Name='{}']", s.provider)];
    if !s.ids.is_empty() {
        let ids: Vec<String> = s.ids.iter().map(|i| format!("EventID={i}")).collect();
        parts.push(format!("({})", ids.join(" or ")));
    }
    if s.problems_only {
        parts.push("(Level=1 or Level=2 or Level=3)".into());
    }
    parts.push(format!(
        "TimeCreated[timediff(@SystemTime) <= {HISTORY_MS}]"
    ));
    format!("*[System[{}]]", parts.join(" and "))
}

fn text(v: Option<&str>, fallback: &str) -> String {
    v.unwrap_or(fallback).to_string()
}

/// Turns one event into a health event. `None` for events that are not problems
/// (successful updates are used only to resolve earlier failures).
pub fn convert(provider: &str, e: &Event) -> Option<HealthEvent> {
    use HealthKind::*;
    let (kind, subject, detail) = match (provider, e.id) {
        ("Application Error", _) => {
            let app = text(e.field("AppName", 0), "unknown program");
            let code = text(e.field("ExceptionCode", 6), "unknown");
            let module = e.field("ModuleName", 3).unwrap_or("");
            let detail = if module.is_empty() || module.eq_ignore_ascii_case(&app) {
                format!("exception {code}")
            } else {
                format!("exception {code} in {module}")
            };
            (AppCrash, app, detail)
        }
        ("Application Hang", _) => (
            AppHang,
            text(e.field("", 0), "unknown program"),
            "stopped responding".into(),
        ),
        ("Microsoft-Windows-WER-SystemErrorReporting", _) => {
            (BlueScreen, "Windows".into(), text(e.field("param1", 0), ""))
        }
        ("Service Control Manager", id) => {
            // For 7009 and 7011 the first field is the timeout and the second the service.
            let subject = if matches!(id, 7009 | 7011) {
                e.field("param2", 1)
            } else {
                e.field("param1", 0)
            };
            let (kind, detail) = match id {
                7000 => (
                    ServiceFailedToStart,
                    text(e.field("param2", 1), "failed to start"),
                ),
                7009 | 7011 => (ServiceFailedToStart, "did not respond in time".into()),
                _ => (ServiceCrashed, "stopped unexpectedly".into()),
            };
            (kind, text(subject, "unknown service"), detail)
        }
        ("Microsoft-Windows-Kernel-PnP", _) => (
            DriverFailed,
            text(e.field("DriverName", 0), "unknown driver"),
            text(e.field("Status", 1), ""),
        ),
        ("Microsoft-Windows-WHEA-Logger", id) => {
            (HardwareError, "Hardware".into(), format!("event {id}"))
        }
        ("disk", id) => {
            let detail = match id {
                7 => "bad block",
                51 => "error during paging",
                _ => "read or write had to be retried",
            };
            (DiskError, text(e.field("", 0), "disk"), detail.into())
        }
        ("Microsoft-Windows-Ntfs", _) => (
            FileSystemError,
            text(e.field("DriveName", 0), "a drive"),
            "file system damaged".into(),
        ),
        ("Microsoft-Windows-WindowsUpdateClient", 20) => {
            let title = text(e.field("updateTitle", 4), "unknown update");
            let code = text(e.field("errorCode", 1), "");
            let detail = match update_error_meaning(&code) {
                Some(meaning) => format!("error {code}: {meaning}"),
                None => format!("error {code}"),
            };
            let kind = if is_store_app_update(&title) {
                StoreAppUpdateFailed
            } else {
                UpdateFailed
            };
            (kind, title, detail)
        }
        _ => return None,
    };
    Some(HealthEvent {
        kind,
        time_ms: e.time_ms,
        subject,
        detail,
        resolved: false,
    })
}

pub fn collect() -> WindowsHealth {
    let mut problems = Vec::new();
    let mut events = Vec::new();
    // Latest successful install per update title.
    let mut installed: HashMap<String, i64> = HashMap::new();
    for s in SOURCES {
        match eventlog::query(s.channel, &xpath(s), MAX_PER_QUERY) {
            Ok(found) => {
                for e in &found {
                    if s.provider == "Microsoft-Windows-WindowsUpdateClient" && e.id == 19 {
                        if let Some(title) = e.field("updateTitle", 4) {
                            let latest = installed.entry(title.to_string()).or_default();
                            *latest = (*latest).max(e.time_ms);
                        }
                    } else if let Some(h) = convert(s.provider, e) {
                        events.push(h);
                    }
                }
            }
            Err(e) => problems.push(format!("{}: {e}", s.label)),
        }
    }
    for e in &mut events {
        if matches!(
            e.kind,
            HealthKind::UpdateFailed | HealthKind::StoreAppUpdateFailed
        ) {
            e.resolved = installed.get(&e.subject).is_some_and(|t| *t > e.time_ms);
        }
    }
    events.sort_by_key(|e| std::cmp::Reverse(e.time_ms));
    let restart_pending = restart_pending();
    if restart_pending.is_none() {
        problems.push("Pending restart: could not be read".into());
    }
    WindowsHealth {
        collected_ms: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64),
        events,
        restart_pending,
        problems,
    }
}

/// Uses only the Windows Update and component servicing markers. The often-cited
/// PendingFileRenameOperations value is left out: installers frequently leave it set.
#[cfg(windows)]
fn restart_pending() -> Option<bool> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::*;
    use windows::core::PCWSTR;
    let keys = [
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired",
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending",
    ];
    let mut pending = false;
    for k in keys {
        let w: Vec<u16> = k.encode_utf16().chain(Some(0)).collect();
        let mut key = HKEY::default();
        // SAFETY: an opened key is closed immediately.
        let r = unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(w.as_ptr()),
                None,
                KEY_READ | KEY_WOW64_64KEY,
                &mut key,
            )
        };
        if r == ERROR_SUCCESS {
            pending = true;
            unsafe {
                let _ = RegCloseKey(key);
            }
        } else if r != ERROR_FILE_NOT_FOUND {
            return None;
        }
    }
    Some(pending)
}

#[cfg(not(windows))]
fn restart_pending() -> Option<bool> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: u32, data: &[(&str, &str)]) -> Event {
        Event {
            id,
            time_ms: 5,
            data: data
                .iter()
                .map(|(n, v)| (n.to_string(), v.to_string()))
                .collect(),
        }
    }

    #[test]
    fn events_are_converted_with_the_right_fields() {
        let crash = convert(
            "Application Error",
            &event(
                1000,
                &[
                    ("AppName", "a.exe"),
                    ("ModuleName", "b.dll"),
                    ("ExceptionCode", "c0000005"),
                ],
            ),
        )
        .unwrap();
        assert_eq!(
            (crash.kind, crash.subject.as_str(), crash.detail.as_str()),
            (HealthKind::AppCrash, "a.exe", "exception c0000005 in b.dll")
        );

        let timeout = convert(
            "Service Control Manager",
            &event(7009, &[("param1", "30000"), ("param2", "Print Spooler")]),
        )
        .unwrap();
        assert_eq!(timeout.subject, "Print Spooler");
        let crashed = convert(
            "Service Control Manager",
            &event(7031, &[("param1", "Print Spooler")]),
        )
        .unwrap();
        assert_eq!(crashed.kind, HealthKind::ServiceCrashed);

        let disk = convert("disk", &event(7, &[("", r"\Device\Harddisk0\DR0")])).unwrap();
        assert_eq!(
            (disk.subject.as_str(), disk.detail.as_str()),
            (r"\Device\Harddisk0\DR0", "bad block")
        );

        let store = convert(
            "Microsoft-Windows-WindowsUpdateClient",
            &event(
                20,
                &[
                    ("updateTitle", "9N0DX20HK701-Microsoft.WindowsTerminal"),
                    ("errorCode", "0x80073d02"),
                ],
            ),
        )
        .unwrap();
        assert_eq!(store.kind, HealthKind::StoreAppUpdateFailed);
        assert!(store.detail.contains("app was open"));
        assert!(convert("Microsoft-Windows-WindowsUpdateClient", &event(19, &[])).is_none());
    }

    #[test]
    fn queries_are_limited_to_30_days_and_problem_levels() {
        let q = xpath(&SOURCES[7]);
        assert!(q.contains("Provider[@Name='Microsoft-Windows-Ntfs'] and (EventID=55) and (Level=1 or Level=2 or Level=3)"));
        assert!(q.contains(&format!("timediff(@SystemTime) <= {HISTORY_MS}")));
    }

    /// Prints this machine's Windows health events.
    #[test]
    #[ignore = "diagnostic report"]
    fn health_report() {
        let started = std::time::Instant::now();
        let h = collect();
        println!(
            "collected in {:?}; restart pending: {:?}; problems: {:?}",
            started.elapsed(),
            h.restart_pending,
            h.problems
        );
        for e in &h.events {
            println!(
                "{:?} | {} | {} | resolved={}",
                e.kind, e.subject, e.detail, e.resolved
            );
        }
        for f in findings(&h, &crate::engine::Thresholds::default()) {
            println!("FINDING {} {:?}: {:?}", f.id, f.severity, f.evidence);
        }
    }
}
