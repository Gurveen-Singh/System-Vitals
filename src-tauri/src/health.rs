//! Windows health from the event logs: crashes, failures and errors. Data and rules.
//! Collection lives in `health_collect.rs`. Subjects and details come from event data written
//! by other programs; they are untrusted text for display only.
use crate::engine::{Thresholds, fix};
use crate::model::*;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum HealthKind {
    AppCrash,
    AppHang,
    BlueScreen,
    ServiceFailedToStart,
    ServiceCrashed,
    DriverFailed,
    HardwareError,
    DiskError,
    FileSystemError,
    UpdateFailed,
    /// Microsoft Store app updates: retried automatically, shown but not diagnosed.
    StoreAppUpdateFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct HealthEvent {
    pub kind: HealthKind,
    pub time_ms: i64,
    /// Program, service, driver, device or update concerned.
    pub subject: String,
    pub detail: String,
    /// For updates: installed successfully afterwards.
    pub resolved: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct WindowsHealth {
    pub collected_ms: i64,
    /// Newest first, last 30 days.
    pub events: Vec<HealthEvent>,
    /// `None` when it could not be determined.
    pub restart_pending: Option<bool>,
    pub problems: Vec<String>,
}

/// Plain-language meaning of common Windows Update error codes.
pub fn update_error_meaning(code: &str) -> Option<&'static str> {
    Some(match code.to_lowercase().as_str() {
        "0x80073d02" => "files were in use: the app was open during the update",
        "0x80070005" => "access was denied",
        "0x800f0922" => {
            "the update could not finish, often for lack of space in a system partition"
        }
        "0x80070002" | "0x80070003" => "files were missing from the downloaded update",
        "0x80240034" => "the download failed",
        _ => return None,
    })
}

/// Store updates are titled with a 12-character product ID, e.g. "9N0DX20HK701-Microsoft.WindowsTerminal".
pub fn is_store_app_update(title: &str) -> bool {
    let id = title.split('-').next().unwrap_or("");
    id.len() == 12
        && id.starts_with('9')
        && id.chars().all(|c| c.is_ascii_alphanumeric())
        && title.len() > 13
}

fn group<'a>(
    h: &'a WindowsHealth,
    kinds: &[HealthKind],
) -> BTreeMap<&'a str, Vec<&'a HealthEvent>> {
    let mut m: BTreeMap<&str, Vec<&HealthEvent>> = BTreeMap::new();
    for e in h.events.iter().filter(|e| kinds.contains(&e.kind)) {
        m.entry(e.subject.as_str()).or_default().push(e);
    }
    m
}

fn listing(m: &BTreeMap<&str, Vec<&HealthEvent>>) -> Vec<String> {
    m.iter()
        .map(|(subject, events)| match events[0].detail.as_str() {
            "" => format!("{subject}: {} time(s)", events.len()),
            detail => format!("{subject}: {} time(s), latest: {detail}", events.len()),
        })
        .take(8)
        .collect()
}

fn id_part(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .take(40)
        .collect()
}

pub fn findings(h: &WindowsHealth, t: &Thresholds) -> Vec<Finding> {
    use HealthKind::*;
    let mut out = Vec::new();

    for (app, events) in group(h, &[AppCrash, AppHang]) {
        if events.len() < t.app_crashes_many {
            continue;
        }
        let hangs = events.iter().filter(|e| e.kind == AppHang).count();
        out.push(Finding {
            id: format!("HEALTH-CRASH-{}", id_part(app)),
            category: Category::Stability,
            title: format!("{app} keeps crashing or freezing"),
            description: "Windows recorded this program stopping unexpectedly several times."
                .into(),
            evidence: vec![
                format!(
                    "{} crashes and {hangs} freezes in the last 30 days (limit {})",
                    events.len() - hangs,
                    t.app_crashes_many
                ),
                format!(
                    "Most recent: {}",
                    if events[0].detail.is_empty() {
                        "no details recorded"
                    } else {
                        &events[0].detail
                    }
                ),
            ],
            hypothesis: "A fault in the program, an incompatible add-on, or damaged program files."
                .into(),
            alternatives: vec!["A driver or system problem affecting this program".into()],
            confidence: 0.85,
            severity: if events.len() >= 3 * t.app_crashes_many {
                Severity::High
            } else {
                Severity::Moderate
            },
            affected_processes: vec![app.to_string()],
            fixes: vec![fix(
                FixClass::Moderate,
                "Update the program, or repair or reinstall it",
                "Settings inside the program may be reset",
                false,
                false,
                true,
            )],
            estimated_impact: "Fewer interruptions and lost work if the cause is in the program"
                .into(),
            verification: "No new crashes of this program".into(),
        });
    }

    let blue: Vec<&HealthEvent> = h.events.iter().filter(|e| e.kind == BlueScreen).collect();
    if !blue.is_empty() {
        out.push(Finding {
            id: "HEALTH-BSOD-001".into(),
            category: Category::Stability,
            title: "Windows stopped with a blue screen".into(),
            description: "Windows hit an error it could not recover from and restarted.".into(),
            evidence: vec![
                format!("{} blue screen(s) in the last 30 days", blue.len()),
                format!("Most recent: {}", if blue[0].detail.is_empty() { "no details recorded" } else { &blue[0].detail }),
            ],
            hypothesis: "Usually a faulty or outdated driver; sometimes failing memory, storage or overheating.".into(),
            alternatives: vec!["Hardware fault (memory, disk)".into(), "Overheating or power problems".into()],
            confidence: 0.9,
            severity: Severity::High,
            affected_processes: vec![],
            fixes: vec![
                fix(FixClass::Advanced, "Install driver updates from Windows Update or the computer maker", "A new driver can occasionally cause new problems; Windows can roll it back", true, true, true),
                fix(FixClass::Hardware, "If it continues, test the memory and disk", "None", true, true, true),
            ],
            estimated_impact: "Prevents further crashes and lost work if the cause is fixed".into(),
            verification: "No new blue screens".into(),
        });
    }

    let services = group(h, &[ServiceFailedToStart, ServiceCrashed]);
    let repeated: BTreeMap<&str, Vec<&HealthEvent>> =
        services.into_iter().filter(|(_, e)| e.len() >= 2).collect();
    if !repeated.is_empty() {
        let total: usize = repeated.values().map(Vec::len).sum();
        out.push(Finding {
            id: "HEALTH-SERVICE-001".into(),
            category: Category::Stability,
            title: "Windows services keep failing".into(),
            description: "Background services failed to start or stopped unexpectedly more than once.".into(),
            evidence: listing(&repeated),
            hypothesis: "A misconfigured or broken service, often left behind by an uninstalled program or a driver.".into(),
            alternatives: vec!["A service that depends on hardware that is not connected".into()],
            confidence: 0.8,
            severity: if total >= 10 { Severity::Moderate } else { Severity::Low },
            affected_processes: repeated.keys().map(|s| s.to_string()).collect(),
            fixes: vec![fix(FixClass::Advanced, "Update or reinstall the program the service belongs to", "Changing service settings by hand can stop features working", true, false, true)],
            estimated_impact: "Fewer background errors; usually little effect on speed".into(),
            verification: "No new failures of these services".into(),
        });
    }

    let drivers = group(h, &[DriverFailed]);
    if !drivers.is_empty() {
        out.push(Finding {
            id: "HEALTH-DRIVER-001".into(),
            category: Category::Drivers,
            title: "Some drivers failed to load".into(),
            description: "Windows could not start drivers for one or more devices.".into(),
            evidence: listing(&drivers),
            hypothesis: "A driver missing, damaged or incompatible with this version of Windows."
                .into(),
            alternatives: vec!["A device that is no longer connected".into()],
            confidence: 0.75,
            severity: Severity::Low,
            affected_processes: drivers.keys().map(|s| s.to_string()).collect(),
            fixes: vec![fix(
                FixClass::Advanced,
                "Get drivers from Windows Update or the device or computer maker",
                "Only install drivers from those sources",
                true,
                true,
                true,
            )],
            estimated_impact: "The device works again if the driver is fixed".into(),
            verification: "No new driver load failures".into(),
        });
    }

    let disk: Vec<&HealthEvent> = h
        .events
        .iter()
        .filter(|e| matches!(e.kind, DiskError | FileSystemError))
        .collect();
    if !disk.is_empty() {
        let corrupt = disk
            .iter()
            .any(|e| e.kind == FileSystemError || e.detail.contains("bad block"));
        out.push(Finding {
            id: "HEALTH-DISK-001".into(),
            category: Category::Storage,
            title: "Windows reported disk errors".into(),
            description:
                "Reading or writing the disk failed, or the file system was found damaged.".into(),
            evidence: listing(&group(h, &[DiskError, FileSystemError])),
            hypothesis: if corrupt {
                "The disk may be failing, or the file system is damaged.".into()
            } else {
                "Temporary disk or cable problems, or a disk starting to fail.".into()
            },
            alternatives: vec![
                "A loose cable or an unplugged external drive".into(),
                "A sudden power loss during writing".into(),
            ],
            confidence: 0.85,
            severity: if corrupt {
                Severity::High
            } else {
                Severity::Moderate
            },
            affected_processes: vec![],
            fixes: vec![
                fix(
                    FixClass::Safe,
                    "Back up important files now",
                    "None",
                    false,
                    false,
                    true,
                ),
                fix(
                    FixClass::Advanced,
                    "Check the disk with CHKDSK",
                    "May need a restart and take a long time; do not interrupt it",
                    true,
                    true,
                    false,
                ),
                fix(
                    FixClass::Hardware,
                    "Replace the disk if errors continue",
                    "None",
                    false,
                    false,
                    true,
                ),
            ],
            estimated_impact: "Protects your data; a failing disk also slows the computer".into(),
            verification: "No new disk errors".into(),
        });
    }

    let hardware: Vec<&HealthEvent> = h
        .events
        .iter()
        .filter(|e| e.kind == HardwareError)
        .collect();
    if !hardware.is_empty() {
        out.push(Finding {
            id: "HEALTH-HARDWARE-001".into(),
            category: Category::Stability,
            title: "The hardware reported errors".into(),
            description:
                "The processor, memory or a connected device reported an error to Windows.".into(),
            evidence: vec![format!(
                "{} hardware error report(s) in the last 30 days",
                hardware.len()
            )],
            hypothesis: "A hardware component or its connection is unreliable.".into(),
            alternatives: vec![
                "A driver reporting a recoverable error".into(),
                "Overheating".into(),
            ],
            confidence: 0.7,
            severity: Severity::Moderate,
            affected_processes: vec![],
            fixes: vec![fix(
                FixClass::Hardware,
                "Have the hardware checked if errors continue or other problems appear",
                "None",
                false,
                false,
                true,
            )],
            estimated_impact: "Unknown until the component is identified".into(),
            verification: "No new hardware error reports".into(),
        });
    }

    let updates = group(h, &[UpdateFailed]);
    let unresolved: BTreeMap<&str, Vec<&HealthEvent>> = updates
        .into_iter()
        .filter(|(_, e)| !e[0].resolved)
        .collect();
    if !unresolved.is_empty() {
        out.push(Finding {
            id: "HEALTH-UPDATE-001".into(),
            category: Category::Stability,
            title: "Windows updates failed to install".into(),
            description: "These updates failed and have not installed successfully since.".into(),
            evidence: listing(&unresolved),
            hypothesis:
                "Not enough free space, an interrupted download, or damaged update components."
                    .into(),
            alternatives: vec!["The update was replaced by a newer one".into()],
            confidence: 0.8,
            severity: Severity::Moderate,
            affected_processes: vec![],
            fixes: vec![
                fix(
                    FixClass::Moderate,
                    "Restart, then check for updates again in Settings > Windows Update",
                    "None",
                    false,
                    true,
                    true,
                ),
                fix(
                    FixClass::Advanced,
                    "Run the Windows Update troubleshooter",
                    "None",
                    true,
                    false,
                    true,
                ),
            ],
            estimated_impact: "Security fixes and improvements get installed".into(),
            verification: "The updates show as installed".into(),
        });
    }

    if h.restart_pending == Some(true) {
        out.push(Finding {
            id: "HEALTH-RESTART-001".into(),
            category: Category::Stability,
            title: "A restart is waiting to finish updates".into(),
            description: "Windows has installed updates that only take effect after a restart."
                .into(),
            evidence: vec![
                "Windows Update or component servicing reports a pending restart".into(),
            ],
            hypothesis: "Updates were installed since the last restart.".into(),
            alternatives: vec![],
            confidence: 0.9,
            severity: Severity::Low,
            affected_processes: vec![],
            fixes: vec![fix(
                FixClass::Safe,
                "Restart when convenient",
                "Save your work first",
                false,
                true,
                true,
            )],
            estimated_impact: "Completes updates; can resolve slowness from half-applied updates"
                .into(),
            verification: "No restart pending".into(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use HealthKind::*;

    fn ev(kind: HealthKind, subject: &str, detail: &str) -> HealthEvent {
        HealthEvent {
            kind,
            time_ms: 1,
            subject: subject.into(),
            detail: detail.into(),
            resolved: false,
        }
    }

    fn ids(h: &WindowsHealth) -> Vec<String> {
        findings(h, &Thresholds::default())
            .into_iter()
            .map(|f| f.id)
            .collect()
    }

    #[test]
    fn a_healthy_log_has_no_findings() {
        let h = WindowsHealth {
            events: vec![
                ev(AppCrash, "once.exe", ""),
                ev(
                    StoreAppUpdateFailed,
                    "9N0DX20HK701-Microsoft.WindowsTerminal",
                    "",
                ),
            ],
            restart_pending: Some(false),
            ..Default::default()
        };
        assert!(ids(&h).is_empty());
    }

    #[test]
    fn repeated_crashes_are_reported_per_program() {
        let mut events = vec![ev(AppCrash, "a.exe", "exception c0000005"); 2];
        events.push(ev(AppHang, "a.exe", ""));
        events.push(ev(AppCrash, "b.exe", ""));
        let f = findings(
            &WindowsHealth {
                events,
                ..Default::default()
            },
            &Thresholds::default(),
        );
        assert_eq!(f.len(), 1);
        assert_eq!(
            (f[0].id.as_str(), f[0].severity),
            ("HEALTH-CRASH-A_EXE", Severity::Moderate)
        );
        assert!(f[0].evidence[0].starts_with("2 crashes and 1 freezes"));
    }

    #[test]
    fn serious_events_are_reported() {
        let h = WindowsHealth {
            events: vec![
                ev(BlueScreen, "Windows", "0x0000009f"),
                ev(DriverFailed, "XyzDriver", ""),
                ev(FileSystemError, "C:", "file system damaged"),
                ev(HardwareError, "processor", ""),
                ev(ServiceCrashed, "Svc", ""),
                ev(ServiceFailedToStart, "Svc", ""),
            ],
            restart_pending: Some(true),
            ..Default::default()
        };
        let f = findings(&h, &Thresholds::default());
        let got: Vec<(&str, Severity)> = f.iter().map(|x| (x.id.as_str(), x.severity)).collect();
        assert_eq!(
            got,
            vec![
                ("HEALTH-BSOD-001", Severity::High),
                ("HEALTH-SERVICE-001", Severity::Low),
                ("HEALTH-DRIVER-001", Severity::Low),
                ("HEALTH-DISK-001", Severity::High),
                ("HEALTH-HARDWARE-001", Severity::Moderate),
                ("HEALTH-RESTART-001", Severity::Low),
            ]
        );
    }

    #[test]
    fn only_unresolved_windows_updates_count() {
        let mut done = ev(UpdateFailed, "2026-11 Cumulative Update (KB5000001)", "");
        done.resolved = true;
        let h = WindowsHealth {
            events: vec![done.clone()],
            ..Default::default()
        };
        assert!(ids(&h).is_empty());
        let h = WindowsHealth {
            events: vec![
                ev(
                    UpdateFailed,
                    "2026-12 Cumulative Update (KB5000002)",
                    "0x800f0922",
                ),
                done,
            ],
            ..Default::default()
        };
        let f = findings(&h, &Thresholds::default());
        assert_eq!(f[0].id, "HEALTH-UPDATE-001");
        assert_eq!(f[0].evidence.len(), 1);
    }

    #[test]
    fn store_updates_are_recognised() {
        assert!(is_store_app_update(
            "9N0DX20HK701-Microsoft.WindowsTerminal"
        ));
        assert!(is_store_app_update("9PLM9XGG6VKS-OpenAI.Codex"));
        assert!(!is_store_app_update(
            "2026-12 Cumulative Update for Windows 11 (KB5000002)"
        ));
        assert!(!is_store_app_update("9N0DX20HK701"));
    }

    #[test]
    fn update_codes_are_explained() {
        assert!(
            update_error_meaning("0x80073D02")
                .unwrap()
                .contains("in use")
        );
        assert_eq!(update_error_meaning("0x12345678"), None);
    }
}
