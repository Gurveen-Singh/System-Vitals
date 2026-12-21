//! Startup items, sign-in timing and unexpected shutdowns: data and rules.
//! Collection from Windows lives in `startup_collect.rs`.
use crate::engine::{Thresholds, fix};
use crate::model::*;
use crate::signature::SignatureInfo;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum StartupSource {
    RunKeyUser,
    RunKeyMachine,
    StartupFolderUser,
    StartupFolderAllUsers,
    ScheduledTask,
    Service,
}

/// Task Manager's on/off switch for an item (the `StartupApproved` registry value): an odd
/// first byte means turned off; no entry means on.
pub fn switch_is_on(data: Option<&[u8]>) -> bool {
    data.and_then(|d| d.first()).is_none_or(|b| b & 1 == 0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum StartupTrigger {
    SignIn,
    StartUp,
    Automatic,
    AutomaticDelayed,
}

/// What a running startup program has cost since it started. Every figure is `None` when
/// the process is shared with other services (its cost cannot be assigned to one item).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct RunningInfo {
    pub processes: u32,
    pub mem_bytes: Option<u64>,
    /// CPU time used by its processes since they started.
    pub cpu_seconds: Option<f64>,
    /// That CPU time as an average share of the whole processor since the earliest start.
    pub avg_cpu_percent: Option<f64>,
    /// Bytes read since they started. Windows counts all I/O here, including network and pipes.
    pub read_bytes: Option<u64>,
    /// When the earliest of its processes started.
    pub started_ms: Option<i64>,
}

impl RunningInfo {
    /// Running inside a process shared with other services.
    pub fn shared() -> Self {
        Self {
            processes: 1,
            mem_bytes: None,
            cpu_seconds: None,
            avg_cpu_percent: None,
            read_bytes: None,
            started_ms: None,
        }
    }
}

/// A startup program counts as heavy from these figures, once it has run long enough that
/// its own start-up work does not dominate the average.
const HEAVY_MEMORY_BYTES: u64 = 500 << 20;
const HEAVY_AVG_CPU_PERCENT: f64 = 5.0;
const HEAVY_MIN_RUNTIME_MS: i64 = 10 * 60_000;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct StartupItem {
    pub source: StartupSource,
    pub trigger: StartupTrigger,
    pub name: String,
    pub command: String,
    pub exe_path: Option<String>,
    pub enabled: bool,
    pub signature: SignatureInfo,
    /// Signed by Microsoft, or (without a readable file) a task in the Microsoft folder.
    pub microsoft: bool,
    pub running: Option<RunningInfo>,
}

impl StartupItem {
    /// An enabled non-Microsoft program launched at sign-in or start-up. Services are
    /// excluded: many are drivers' companions that the hardware needs.
    pub fn is_third_party_launch(&self) -> bool {
        self.enabled && !self.microsoft && self.source != StartupSource::Service
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct SignIn {
    pub at_ms: i64,
    /// From sign-in until Windows starts launching startup programs.
    pub startup_after_ms: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct StartupReport {
    pub collected_ms: i64,
    pub items: Vec<StartupItem>,
    /// Newest first, last 30 days.
    pub sign_ins: Vec<SignIn>,
    /// Operating system start times, newest first, last 30 days.
    pub boots: Vec<i64>,
    /// Starts that followed an unclean shutdown, newest first, last 30 days.
    pub unexpected_shutdowns: Vec<i64>,
    /// Sources that could not be read, with the reason.
    pub problems: Vec<String>,
}

/// A sign-in counts as measured only if startup programs began within this time.
const SIGN_IN_LIMIT_MS: i64 = 10 * 60_000;

/// Pairs each sign-in with the first startup-program launch that follows it.
pub fn pair_sign_ins(sign_ins: &[i64], launches: &[i64]) -> Vec<SignIn> {
    let mut sign_ins = sign_ins.to_vec();
    let mut launches = launches.to_vec();
    sign_ins.sort_unstable();
    launches.sort_unstable();
    let mut out: Vec<SignIn> = sign_ins
        .iter()
        .enumerate()
        .map(|(i, &at)| {
            let next = sign_ins.get(i + 1).copied().unwrap_or(i64::MAX);
            let startup_after_ms = launches
                .iter()
                .find(|&&l| l >= at && l < next)
                .map(|l| l - at)
                .filter(|d| *d <= SIGN_IN_LIMIT_MS);
            SignIn {
                at_ms: at,
                startup_after_ms,
            }
        })
        .collect();
    out.reverse();
    out
}

fn median(mut v: Vec<i64>) -> i64 {
    v.sort_unstable();
    (v[(v.len() - 1) / 2] + v[v.len() / 2]) / 2
}

pub fn findings(r: &StartupReport, t: &Thresholds) -> Vec<Finding> {
    let mut out = Vec::new();
    let launched: Vec<&StartupItem> = r
        .items
        .iter()
        .filter(|i| i.is_third_party_launch())
        .collect();

    let measured: Vec<i64> = r
        .sign_ins
        .iter()
        .filter_map(|s| s.startup_after_ms)
        .take(5)
        .collect();
    if measured.len() >= 3 {
        let typical = median(measured.clone());
        if typical as f64 > t.signin_slow_secs * 1000.0 {
            let recent: Vec<String> = measured
                .iter()
                .map(|d| format!("{:.0} s", *d as f64 / 1000.0))
                .collect();
            out.push(Finding {
                id: "STARTUP-SIGNIN-001".into(),
                category: Category::Startup,
                title: "Signing in takes a long time".into(),
                description: "Time from signing in until Windows begins starting your startup programs.".into(),
                evidence: vec![
                    format!("Median of the last {} sign-ins: {:.0} s (limit {:.0} s)", measured.len(), typical as f64 / 1000.0, t.signin_slow_secs),
                    format!("Most recent first: {}", recent.join(", ")),
                    format!("{} enabled non-Microsoft startup programs", launched.len()),
                ],
                hypothesis: "Work done before the desktop is ready: loading your profile, sign-in scripts and services starting.".into(),
                alternatives: vec![
                    "A slow or busy disk during sign-in".into(),
                    "Network or work account sign-in delays".into(),
                    "Updates finishing after a restart".into(),
                ],
                confidence: (0.6 + 0.05 * measured.len() as f64).min(0.85),
                severity: Severity::Moderate,
                affected_processes: vec![],
                fixes: vec![fix(FixClass::Moderate, "Turn off startup programs you do not need in Task Manager > Startup apps", "Those programs no longer open by themselves; nothing is uninstalled", false, true, true)],
                estimated_impact: "Depends on the cause; not quantified".into(),
                verification: "Median of the next sign-ins below the limit".into(),
            });
        }
    }

    if launched.len() >= t.startup_items_many {
        let running: Vec<&&StartupItem> = launched.iter().filter(|i| i.running.is_some()).collect();
        let memory: u64 = running.iter().filter_map(|i| i.running?.mem_bytes).sum();
        out.push(Finding {
            id: "STARTUP-MANY-001".into(),
            category: Category::Startup,
            title: "Many programs start automatically".into(),
            description: "Each one adds work when you sign in and may keep running in the background.".into(),
            evidence: vec![
                format!("{} enabled non-Microsoft programs start at sign-in or start-up (limit {})", launched.len(), t.startup_items_many),
                format!("{} of them are running now, using {:.0} MB", running.len(), memory as f64 / 1_048_576.0),
            ],
            hypothesis: "Programs added themselves to startup when installed or updated.".into(),
            alternatives: vec!["You rely on these programs being open (sync, chat, hardware tools)".into()],
            confidence: 0.9,
            severity: if launched.len() >= 2 * t.startup_items_many { Severity::Moderate } else { Severity::Low },
            affected_processes: launched.iter().map(|i| i.name.clone()).collect(),
            fixes: vec![fix(FixClass::Moderate, "Turn off the ones you do not need at sign-in in Task Manager > Startup apps", "Those programs no longer open by themselves; nothing is uninstalled", false, true, true)],
            estimated_impact: "Faster sign-in and less background memory; not quantified".into(),
            verification: "Fewer enabled startup programs; compare sign-in times afterwards".into(),
        });
    }

    let heavy: Vec<(&StartupItem, RunningInfo)> = launched
        .iter()
        .filter_map(|i| Some((*i, i.running?)))
        .filter(|(_, run)| {
            let long_enough = run
                .started_ms
                .is_some_and(|s| r.collected_ms - s >= HEAVY_MIN_RUNTIME_MS);
            run.mem_bytes.is_some_and(|m| m >= HEAVY_MEMORY_BYTES)
                || (long_enough
                    && run
                        .avg_cpu_percent
                        .is_some_and(|c| c >= HEAVY_AVG_CPU_PERCENT))
        })
        .collect();
    if !heavy.is_empty() {
        let evidence = heavy
            .iter()
            .map(|(i, run)| {
                let mut parts = Vec::new();
                if let Some(m) = run.mem_bytes {
                    parts.push(format!("{:.0} MB in use", m as f64 / 1_048_576.0));
                }
                if let Some(c) = run.avg_cpu_percent {
                    parts.push(format!(
                        "{c:.1}% of the processor on average since it started"
                    ));
                }
                format!("{}: {}", i.name, parts.join(", "))
            })
            .collect();
        out.push(Finding {
            id: "STARTUP-HEAVY-001".into(),
            category: Category::Startup,
            title: if heavy.len() == 1 {
                format!("{} starts automatically and uses a lot", heavy[0].0.name)
            } else {
                format!("{} programs that start automatically use a lot", heavy.len())
            },
            description: "These programs start at sign-in and keep using memory or processor time in the background.".into(),
            evidence,
            hypothesis: "Programs that stay open from sign-in cost memory and processor time even when not in use.".into(),
            alternatives: vec!["You use these programs all day, so starting them yourself would cost the same".into()],
            confidence: 0.85,
            severity: Severity::Low,
            affected_processes: heavy.iter().map(|(i, _)| i.name.clone()).collect(),
            fixes: vec![fix(
                FixClass::Safe,
                "If you do not need one of these at sign-in, turn it off on the Startup page (your own programs) or in Task Manager > Startup apps",
                "The program no longer opens by itself; nothing is uninstalled",
                false,
                false,
                true,
            )],
            estimated_impact: "Frees the memory and processor time listed while the program is not open".into(),
            verification: "The program is no longer running after the next sign-in".into(),
        });
    }

    let n = r.unexpected_shutdowns.len();
    if n > 0 {
        out.push(Finding {
            id: "STAB-SHUTDOWN-001".into(),
            category: Category::Stability,
            title: "Windows did not shut down cleanly".into(),
            description: "Windows recorded that it restarted without a normal shutdown first.".into(),
            evidence: vec![format!("{n} unexpected shutdown{} in the last 30 days (Kernel-Power event 41)", if n == 1 { "" } else { "s" })],
            hypothesis: "Power was lost, or the computer stopped responding and was switched off.".into(),
            alternatives: vec![
                "Holding the power button to force a shutdown".into(),
                "The battery ran out".into(),
                "A crash (blue screen) or overheating".into(),
            ],
            confidence: 0.9,
            severity: if n >= 3 { Severity::Moderate } else { Severity::Low },
            affected_processes: vec![],
            fixes: vec![
                fix(FixClass::Advanced, "If you did not force these shutdowns, check Reliability Monitor around those times", "None: it only shows history", false, false, true),
                fix(FixClass::Hardware, "If it keeps happening without a cause, check the battery, charger and cooling", "None", false, false, true),
            ],
            estimated_impact: "Unclean shutdowns can lose unsaved work and occasionally damage files".into(),
            verification: "No new unexpected shutdowns".into(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signature::SignatureStatus;

    fn item(name: &str, source: StartupSource, enabled: bool, microsoft: bool) -> StartupItem {
        StartupItem {
            source,
            trigger: StartupTrigger::SignIn,
            name: name.into(),
            command: String::new(),
            exe_path: None,
            enabled,
            signature: SignatureInfo::of(SignatureStatus::Unavailable),
            microsoft,
            running: Some(RunningInfo {
                processes: 1,
                mem_bytes: Some(100 << 20),
                cpu_seconds: Some(10.0),
                avg_cpu_percent: Some(0.1),
                read_bytes: Some(1 << 20),
                started_ms: Some(0),
            }),
        }
    }

    fn ids(r: &StartupReport) -> Vec<String> {
        findings(r, &Thresholds::default())
            .into_iter()
            .map(|f| f.id)
            .collect()
    }

    #[test]
    fn sign_ins_are_paired_with_the_next_launch_only() {
        // Second sign-in has no launch before the third; the last launch is too late.
        let s = pair_sign_ins(
            &[0, 100_000, 200_000, 300_000],
            &[20_000, 210_000, 300_000 + SIGN_IN_LIMIT_MS + 1],
        );
        let got: Vec<_> = s.iter().map(|x| (x.at_ms, x.startup_after_ms)).collect();
        assert_eq!(
            got,
            vec![
                (300_000, None),
                (200_000, Some(10_000)),
                (100_000, None),
                (0, Some(20_000))
            ]
        );
    }

    #[test]
    fn slow_sign_in_needs_three_measurements_above_the_limit() {
        let mut r = StartupReport {
            sign_ins: pair_sign_ins(&[0, 1_000_000], &[45_000, 1_045_000]),
            ..Default::default()
        };
        assert!(ids(&r).is_empty());
        r.sign_ins = pair_sign_ins(&[0, 1_000_000, 2_000_000], &[45_000, 1_008_000, 2_045_000]);
        assert_eq!(ids(&r), vec!["STARTUP-SIGNIN-001"]);
        r.sign_ins = pair_sign_ins(&[0, 1_000_000, 2_000_000], &[45_000, 1_008_000, 2_009_000]);
        assert!(ids(&r).is_empty());
    }

    #[test]
    fn only_enabled_third_party_programs_count_as_many() {
        let mut items: Vec<StartupItem> = (0..7)
            .map(|i| item(&format!("app{i}"), StartupSource::RunKeyUser, true, false))
            .collect();
        items.push(item("off", StartupSource::RunKeyUser, false, false));
        items.push(item("ms", StartupSource::ScheduledTask, true, true));
        items.push(item("svc", StartupSource::Service, true, false));
        let mut r = StartupReport {
            items,
            ..Default::default()
        };
        assert!(ids(&r).is_empty());
        r.items
            .push(item("app7", StartupSource::StartupFolderUser, true, false));
        let f = findings(&r, &Thresholds::default());
        assert_eq!(f[0].id, "STARTUP-MANY-001");
        assert_eq!(f[0].severity, Severity::Low);
        assert_eq!(f[0].affected_processes.len(), 8);
        assert!(f[0].evidence[1].contains("800 MB"));
    }

    #[test]
    fn heavy_startup_programs_are_named_with_their_cost() {
        let mut r = StartupReport {
            collected_ms: 60 * 60_000,
            ..Default::default()
        };
        let mut chat = item("Chat", StartupSource::RunKeyUser, true, false);
        chat.running.as_mut().unwrap().mem_bytes = Some(600 << 20);
        let mut busy = item("Sync", StartupSource::RunKeyUser, true, false);
        busy.running.as_mut().unwrap().avg_cpu_percent = Some(7.5);
        let mut ms = item("Office", StartupSource::RunKeyUser, true, true);
        ms.running.as_mut().unwrap().mem_bytes = Some(900 << 20);
        r.items = vec![
            chat,
            busy,
            ms,
            item("Light", StartupSource::RunKeyUser, true, false),
        ];
        let f = findings(&r, &Thresholds::default());
        let heavy = f.iter().find(|f| f.id == "STARTUP-HEAVY-001").unwrap();
        // Microsoft items and light programs are not named.
        assert_eq!(heavy.affected_processes, vec!["Chat", "Sync"]);
        assert!(heavy.evidence[0].contains("600 MB"));
        assert!(heavy.evidence[1].contains("7.5%"));
    }

    #[test]
    fn a_busy_start_is_not_counted_until_it_has_run_a_while() {
        let mut busy = item("Sync", StartupSource::RunKeyUser, true, false);
        let run = busy.running.as_mut().unwrap();
        run.avg_cpu_percent = Some(30.0);
        run.started_ms = Some(0);
        let r = StartupReport {
            collected_ms: 2 * 60_000,
            items: vec![busy],
            ..Default::default()
        };
        assert!(!ids(&r).contains(&"STARTUP-HEAVY-001".to_string()));
    }

    #[test]
    fn unexpected_shutdowns_are_a_stability_finding() {
        let mut r = StartupReport {
            unexpected_shutdowns: vec![1],
            ..Default::default()
        };
        let f = findings(&r, &Thresholds::default());
        assert_eq!(
            (f[0].category, f[0].severity),
            (Category::Stability, Severity::Low)
        );
        r.unexpected_shutdowns = vec![1, 2, 3];
        assert_eq!(
            findings(&r, &Thresholds::default())[0].severity,
            Severity::Moderate
        );
    }
}
