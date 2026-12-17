//! Deterministic diagnostic engine: rules over a window of samples, then scoring.
//! Rules never act on a single snapshot: each requires a sustained fraction of the window.
use crate::baseline::Baseline;
use crate::devenv::{self, DevReport};
use crate::drives::Drive;
use crate::health::{self, WindowsHealth};
use crate::model::*;
use crate::process_rules;
use crate::startup::{self, StartupReport};
use crate::storage::{self, StorageReport};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase", default)]
pub struct Thresholds {
    /// How far back the "sustained" rules look.
    pub window_secs: u64,
    pub min_samples: usize,
    /// Fraction of samples that must breach for a condition to count as sustained.
    pub sustained_fraction: f64,
    pub cpu_high_percent: f64,
    pub cpu_throttle_freq_percent: f64,
    pub cpu_hot_c: f64,
    pub mem_low_available_percent: f64,
    pub hard_faults_high: f64,
    pub disk_busy_percent: f64,
    pub disk_latency_ms: f64,
    pub disk_queue: f64,
    pub free_space_low_percent: f64,
    pub leak_growth_bytes_per_min: f64,
    /// Share of physical memory held by WSL or another virtual machine.
    pub vm_memory_percent: f64,
    /// Share of total CPU used by a single program.
    pub program_cpu_percent: f64,
    /// Median time from sign-in to startup programs launching.
    pub signin_slow_secs: f64,
    /// Enabled non-Microsoft programs started automatically.
    pub startup_items_many: usize,
    /// Crashes or freezes of one program in 30 days.
    pub app_crashes_many: usize,
    /// Reclaimable space worth reporting, in GB.
    pub reclaimable_gb: f64,
    /// Development servers running at once.
    pub dev_servers_many: usize,
    /// Size at which a WSL or Docker virtual disk is reported, in GB.
    pub virtual_disk_large_gb: f64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            window_secs: 300,
            min_samples: 12,
            sustained_fraction: 0.8,
            cpu_high_percent: 85.0,
            cpu_throttle_freq_percent: 70.0,
            cpu_hot_c: 90.0,
            mem_low_available_percent: 10.0,
            hard_faults_high: 200.0,
            disk_busy_percent: 90.0,
            disk_latency_ms: 50.0,
            disk_queue: 4.0,
            free_space_low_percent: 10.0,
            leak_growth_bytes_per_min: 50.0 * 1024.0 * 1024.0,
            vm_memory_percent: 25.0,
            program_cpu_percent: 25.0,
            signin_slow_secs: 30.0,
            startup_items_many: 8,
            app_crashes_many: 3,
            reclaimable_gb: 5.0,
            dev_servers_many: 3,
            virtual_disk_large_gb: 30.0,
        }
    }
}

pub(crate) fn frac<F: Fn(&Sample) -> Option<bool>>(w: &[Sample], f: F) -> Option<(f64, usize)> {
    let vals: Vec<bool> = w.iter().filter_map(&f).collect();
    if vals.is_empty() {
        return None;
    }
    let n = vals.iter().filter(|b| **b).count();
    Some((n as f64 / vals.len() as f64, vals.len()))
}

fn avg(w: &[Sample], f: impl Fn(&Sample) -> Option<f64>) -> Option<f64> {
    let v: Vec<f64> = w.iter().filter_map(f).collect();
    if v.is_empty() {
        None
    } else {
        Some(v.iter().sum::<f64>() / v.len() as f64)
    }
}

/// Top processes by average CPU across the window.
fn top_by_cpu(w: &[Sample], n: usize) -> Vec<(String, f64)> {
    let mut m: HashMap<String, (f64, usize)> = HashMap::new();
    for s in w {
        for p in &s.top_procs {
            let e = m.entry(p.name.clone()).or_insert((0.0, 0));
            e.0 += p.cpu_percent;
            e.1 += 1;
        }
    }
    let mut v: Vec<(String, f64)> = m
        .into_iter()
        .map(|(k, (sum, _))| (k, sum / w.len() as f64))
        .collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v.truncate(n);
    v
}

pub(crate) fn confidence(fraction: f64, n: usize, min: usize) -> f64 {
    // Rises with breach fraction and with sample count beyond the minimum; capped at 0.95.
    let coverage = (n as f64 / (min as f64 * 2.0)).min(1.0);
    (0.4 + 0.4 * fraction + 0.15 * coverage).min(0.95)
}

pub(crate) fn fix(
    class: FixClass,
    summary: &str,
    risk: &str,
    admin: bool,
    restart: bool,
    reversible: bool,
) -> Fix {
    Fix {
        class,
        summary: summary.into(),
        risk: risk.into(),
        requires_admin: admin,
        requires_restart: restart,
        reversible,
        automated: false,
    }
}

/// The samples within `window_secs` of the newest one.
pub fn recent<'a>(w: &'a [Sample], t: &Thresholds) -> &'a [Sample] {
    let Some(last) = w.last() else { return w };
    let cutoff = last.ts_ms - t.window_secs as i64 * 1000;
    let start = w
        .iter()
        .rposition(|s| s.ts_ms < cutoff)
        .map_or(0, |i| i + 1);
    &w[start..]
}

/// `session` is one gap-free run of samples. Saturation rules judge only its recent window,
/// so a new problem is not diluted by an hour of earlier calm. Memory growth is a trend and
/// uses the whole session.
pub fn run_rules(session: &[Sample], t: &Thresholds) -> Vec<Finding> {
    run_rules_with(session, t, None)
}

fn run_rules_with(session: &[Sample], t: &Thresholds, baseline: Option<&Baseline>) -> Vec<Finding> {
    let window = recent(session, t);
    let mut out = sustained_rules(window, t);
    out.extend(memory_growth(session, t));
    if window.len() >= t.min_samples {
        out.extend(process_rules::virtual_machine_memory(window, t));
        out.extend(crate::power::findings(window, t));
        // A saturated processor already names its top consumers.
        let saturated = out
            .iter()
            .any(|f| f.id.starts_with("CPU-SUSTAINED") || f.id.starts_with("CPU-THERMAL"));
        if !saturated {
            out.extend(process_rules::busy_programs(window, t, baseline));
        }
        if let Some(b) = baseline {
            // Last, so that anything already explained is not repeated.
            out.extend(process_rules::unusual_for_this_machine(window, t, b, &out));
        }
    }
    out.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then(b.confidence.total_cmp(&a.confidence))
    });
    out
}

fn sustained_rules(w: &[Sample], t: &Thresholds) -> Vec<Finding> {
    let mut out = Vec::new();
    if w.len() < t.min_samples {
        return out;
    }
    let n = w.len();

    // --- Memory pressure (uses availability + paging, not "used %": cache is reclaimable) ---
    let mem = frac(w, |s| {
        Some(s.mem_available_percent() < t.mem_low_available_percent)
    });
    let paging = frac(w, |s| {
        s.hard_faults_per_sec
            .value()
            .map(|v| v > t.hard_faults_high)
    });
    let disk_busy = frac(w, |s| {
        s.disk_active_percent
            .value()
            .map(|v| v > t.disk_busy_percent)
    });
    let mem_sustained = mem.is_some_and(|(f, _)| f >= t.sustained_fraction);
    let paging_sustained = paging.is_some_and(|(f, _)| f >= t.sustained_fraction);
    let disk_sustained = disk_busy.is_some_and(|(f, _)| f >= t.sustained_fraction);

    if mem_sustained {
        let (f, c) = mem.unwrap();
        let avail = avg(w, |s| Some(s.mem_available_percent())).unwrap_or(0.0);
        let correlated = paging_sustained && disk_sustained;
        let mut evidence = vec![format!(
            "Available memory below {:.0}% in {:.0}% of {} samples (avg {:.1}% available)",
            t.mem_low_available_percent,
            f * 100.0,
            c,
            avail
        )];
        if let Some((pf, _)) = paging {
            evidence.push(format!(
                "Pages read from disk/s above {:.0} in {:.0}% of samples",
                t.hard_faults_high,
                pf * 100.0
            ));
        }
        if let Some((df, _)) = disk_busy {
            evidence.push(format!(
                "Disk active above {:.0}% in {:.0}% of samples",
                t.disk_busy_percent,
                df * 100.0
            ));
        }
        let procs: Vec<String> = {
            let mut m: HashMap<String, f64> = HashMap::new();
            for s in w {
                for p in &s.top_procs {
                    *m.entry(p.name.clone()).or_default() += p.mem_bytes as f64 / n as f64;
                }
            }
            let mut v: Vec<_> = m.into_iter().collect();
            v.sort_by(|a, b| b.1.total_cmp(&a.1));
            v.into_iter().take(5).map(|(k, _)| k).collect()
        };
        out.push(Finding {
            id: "MEM-PRESSURE-001".into(),
            category: Category::Memory,
            title: if correlated { "Insufficient RAM is causing heavy paging and disk load".into() } else { "Sustained memory pressure".into() },
            description: "Available physical memory stays low, so Windows must trim working sets and page.".into(),
            evidence,
            hypothesis: if correlated {
                "Working set exceeds installed RAM; the high disk activity is a symptom of paging, not a failing disk.".into()
            } else {
                "Running workloads need more memory than is comfortably available.".into()
            },
            alternatives: vec!["A single process with a leak (see memory-growth findings)".into(), "WSL/VM memory reservation (VmmemWSL) holding RAM".into()],
            confidence: confidence(f, c, t.min_samples) * if correlated { 1.0 } else { 0.85 },
            severity: if correlated { Severity::High } else { Severity::Moderate },
            affected_processes: procs,
            fixes: vec![
                fix(FixClass::Moderate, "Close or restart the largest memory consumers listed", "Unsaved work in those apps may be lost", false, false, true),
                fix(FixClass::Hardware, "Consider adding RAM if this recurs under normal workload", "None", false, false, true),
            ],
            estimated_impact: "Reduced paging and disk activity if working set shrinks; not quantified before measurement".into(),
            verification: "Available memory above threshold and hard faults/s below threshold over a similar workload window".into(),
        });
    }

    // --- Sustained CPU / thermal throttling ---
    if let Some((f, c)) = frac(w, |s| Some(s.cpu_percent > t.cpu_high_percent))
        && f >= t.sustained_fraction
    {
        let top = top_by_cpu(w, 3);
        let avg_cpu = avg(w, |s| Some(s.cpu_percent)).unwrap_or(0.0);
        let throttled = frac(w, |s| {
            s.cpu_freq_percent
                .value()
                .map(|v| v < t.cpu_throttle_freq_percent)
        })
        .is_some_and(|(x, _)| x >= t.sustained_fraction);
        let hot = frac(w, |s| s.cpu_temp_c.value().map(|v| v > t.cpu_hot_c))
            .is_some_and(|(x, _)| x >= t.sustained_fraction);
        let mut evidence = vec![format!(
            "CPU above {:.0}% in {:.0}% of {} samples (avg {:.1}%)",
            t.cpu_high_percent,
            f * 100.0,
            c,
            avg_cpu
        )];
        for (name, p) in &top {
            evidence.push(format!("{name}: avg {p:.1}% CPU"));
        }
        if throttled {
            evidence.push(format!(
                "Clock stayed below {:.0}% of nominal",
                t.cpu_throttle_freq_percent
            ));
        }
        if hot {
            evidence.push(format!("CPU temperature above {:.0}\u{b0}C", t.cpu_hot_c));
        }
        if matches!(w.last().map(|s| s.cpu_temp_c), Some(Reading::Unsupported)) {
            evidence.push("CPU temperature sensor not supported on this system; thermal cause cannot be confirmed or excluded".into());
        }
        let thermal = throttled && hot;
        out.push(Finding {
                id: if thermal { "CPU-THERMAL-001" } else { "CPU-SUSTAINED-001" }.into(),
                category: if thermal { Category::Thermal } else { Category::Cpu },
                title: if thermal { "CPU is thermally throttling under load".into() } else { "Sustained high CPU utilization".into() },
                description: "CPU stays saturated for most of the observation window.".into(),
                evidence,
                hypothesis: if thermal { "High load plus reduced clocks and high temperature indicates thermal throttling.".into() }
                    else if throttled { "Clocks are reduced during load; this may be power-plan or thermal limiting (temperature unavailable or not high).".into() }
                    else { "One or more workloads are continuously using the CPU.".into() },
                alternatives: vec!["Expected workload (build, render, scan, Windows Update) rather than a fault".into()],
                confidence: confidence(f, c, t.min_samples) * if thermal { 1.0 } else { 0.85 },
                severity: if thermal { Severity::High } else { Severity::Moderate },
                affected_processes: top.into_iter().map(|(n, _)| n).collect(),
                fixes: if thermal {
                    vec![fix(FixClass::Hardware, "Clean vents/fans, improve airflow, check thermal paste", "Opening hardware may void warranty", false, false, true)]
                } else {
                    vec![fix(FixClass::Moderate, "Review the listed processes; close or reschedule if not needed", "Unsaved work may be lost", false, false, true)]
                },
                estimated_impact: "Lower sustained CPU if the listed workloads are reduced".into(),
                verification: "CPU below threshold for most of a comparable window".into(),
            });
    }

    // --- Disk latency / queue without memory pressure => storage-side cause ---
    let lat = frac(w, |s| {
        s.disk_latency_ms.value().map(|v| v > t.disk_latency_ms)
    });
    let queue = frac(w, |s| s.disk_queue_len.value().map(|v| v > t.disk_queue));
    let lat_s = lat.is_some_and(|(f, _)| f >= t.sustained_fraction);
    let q_s = queue.is_some_and(|(f, _)| f >= t.sustained_fraction);
    if (lat_s || q_s) && !mem_sustained {
        let (f, c) = lat.or(queue).unwrap();
        out.push(Finding {
            id: "DISK-LATENCY-001".into(),
            category: Category::Storage,
            title: "Sustained slow disk response".into(),
            description: "Disk latency or queue length is persistently high while memory is not under pressure.".into(),
            evidence: vec![format!("Latency/queue breached in {:.0}% of {} samples", f * 100.0, c)],
            hypothesis: "Storage is saturated by I/O-heavy processes or the device is slow/degrading.".into(),
            alternatives: vec!["Background indexing/antivirus/update activity".into(), "Drive health degradation (check SMART with admin tools)".into()],
            confidence: confidence(f, c, t.min_samples) * 0.8,
            severity: Severity::Moderate,
            affected_processes: vec![],
            fixes: vec![fix(FixClass::Advanced, "Check drive health with CHKDSK/SMART and review I/O-heavy processes", "CHKDSK may require a restart", true, true, true)],
            estimated_impact: "Unknown until the I/O source is identified".into(),
            verification: "Latency and queue length below thresholds over a comparable window".into(),
        });
    }

    // --- Low free space (a single recent reading suffices: it is a state, not a rate) ---
    if let Some(free) = w.last().and_then(|s| s.system_free_percent.value())
        && free < t.free_space_low_percent
    {
        out.push(Finding {
            id: "STOR-LOWSPACE-001".into(),
            category: Category::Storage,
            title: "System drive is nearly full".into(),
            description: "Low free space limits paging, updates and temp file growth.".into(),
            evidence: vec![format!(
                "{free:.1}% free on the system drive (threshold {:.0}%)",
                t.free_space_low_percent
            )],
            hypothesis: "Accumulated files, caches or updates are consuming the system drive."
                .into(),
            alternatives: vec![],
            confidence: 0.95,
            severity: if free < 5.0 {
                Severity::High
            } else {
                Severity::Moderate
            },
            affected_processes: vec![],
            fixes: vec![fix(
                FixClass::Safe,
                "Review verified temporary files and caches with a deletion preview",
                "Personal files are never auto-deleted",
                false,
                false,
                false,
            )],
            estimated_impact:
                "More free space; this alone does not guarantee faster responsiveness".into(),
            verification: "Free space above threshold".into(),
        });
    }

    out
}

/// Memory growth (leak heuristic): least-squares slope of each program's memory.
fn memory_growth(w: &[Sample], t: &Thresholds) -> Vec<Finding> {
    let mut out = Vec::new();
    if w.len() < t.min_samples {
        return out;
    }
    let mut series: HashMap<&str, Vec<(f64, f64)>> = HashMap::new();
    let t0 = w[0].ts_ms;
    for s in w {
        // Many apps run as several same-named processes; fit their combined footprint.
        let mut per_name: HashMap<&str, f64> = HashMap::new();
        for p in &s.top_procs {
            *per_name.entry(p.name.as_str()).or_default() += p.mem_bytes as f64;
        }
        for (name, mem) in per_name {
            series
                .entry(name)
                .or_default()
                .push(((s.ts_ms - t0) as f64 / 60_000.0, mem));
        }
    }
    for (name, pts) in series {
        if pts.len() < t.min_samples {
            continue;
        }
        let span = pts.last().unwrap().0 - pts[0].0;
        if span < 5.0 {
            continue;
        }
        let (slope, r2) = linreg(&pts);
        if slope > t.leak_growth_bytes_per_min && r2 > 0.9 {
            out.push(Finding {
                id: format!("MEM-GROWTH-{}", name.to_uppercase().replace(' ', "_")),
                category: Category::Memory,
                title: format!("{name} memory grows steadily"),
                description: "Memory use rises almost linearly over the window, which is consistent with a leak.".into(),
                evidence: vec![format!("+{:.0} MB/min over {:.0} min (fit R\u{b2}={:.2})", slope / 1048576.0, span, r2)],
                hypothesis: "Possible memory leak; legitimate caching or an active load can look similar.".into(),
                alternatives: vec!["Intentional cache growth after startup".into(), "Ongoing workload (indexing, loading a large project)".into()],
                confidence: (0.5 + 0.4 * r2 * (span / 30.0).min(1.0)).min(0.9),
                severity: Severity::Moderate,
                affected_processes: vec![name.to_string()],
                fixes: vec![fix(FixClass::Moderate, "Restart the application at a safe point; update it if a fix exists", "Unsaved work may be lost", false, false, true)],
                estimated_impact: "Memory returns to baseline after restart if it was a leak".into(),
                verification: "Slope near zero over a comparable window after restart".into(),
            });
        }
    }

    out
}

/// Returns (slope, r_squared).
fn linreg(p: &[(f64, f64)]) -> (f64, f64) {
    let n = p.len() as f64;
    let (sx, sy) = p.iter().fold((0.0, 0.0), |a, (x, y)| (a.0 + x, a.1 + y));
    let (mx, my) = (sx / n, sy / n);
    let sxx: f64 = p.iter().map(|(x, _)| (x - mx).powi(2)).sum();
    let sxy: f64 = p.iter().map(|(x, y)| (x - mx) * (y - my)).sum();
    let syy: f64 = p.iter().map(|(_, y)| (y - my).powi(2)).sum();
    if sxx == 0.0 || syy == 0.0 {
        return (0.0, 0.0);
    }
    (sxy / sxx, (sxy * sxy) / (sxx * syy))
}

/// Category weights are documented in docs/scoring.md.
fn weight(c: Category) -> f64 {
    match c {
        Category::Cpu => 0.18,
        Category::Memory => 0.22,
        Category::Storage => 0.22,
        Category::Thermal => 0.12,
        Category::Startup => 0.08,
        Category::Background => 0.08,
        Category::Stability => 0.10,
        Category::Drivers => 0.05,
        Category::Power => 0.05,
    }
}

const SCORED: [Category; 9] = [
    Category::Cpu,
    Category::Memory,
    Category::Storage,
    Category::Thermal,
    Category::Startup,
    Category::Background,
    Category::Stability,
    Category::Drivers,
    Category::Power,
];

/// Score = 100 minus severity penalty x confidence per finding (floor 0).
/// Categories without collected data are `None` and excluded; weights renormalize.
/// Overall = average of the weighted mean and the worst category, so that one troubled
/// area is not hidden by several healthy ones.
/// `extra` lists categories with data from outside the sample window (startup, stability).
pub fn score(
    w: &[Sample],
    findings: Vec<Finding>,
    t: &Thresholds,
    extra: &[Category],
) -> HealthReport {
    let has_data = |c: Category| -> bool {
        match c {
            Category::Cpu | Category::Memory => !w.is_empty(),
            Category::Storage => w.iter().any(|s| {
                s.disk_active_percent.value().is_some() || s.system_free_percent.value().is_some()
            }),
            Category::Thermal => w
                .iter()
                .any(|s| s.cpu_temp_c.value().is_some() || s.cpu_freq_percent.value().is_some()),
            Category::Power => w.iter().any(|s| s.power.is_some()),
            c if extra.contains(&c) => true,
            _ => false,
        }
    };
    let penalty = |s: Severity| match s {
        Severity::Critical => 60.0,
        Severity::High => 40.0,
        Severity::Moderate => 20.0,
        Severity::Low => 8.0,
        Severity::Informational => 0.0,
    };
    let enough = w.len() >= t.min_samples;
    let categories: Vec<CategoryScore> = SCORED
        .iter()
        .map(|&c| {
            // Startup and stability data do not depend on the sample window.
            let ready = enough || extra.contains(&c);
            let score = (has_data(c) && ready).then(|| {
                let p: f64 = findings
                    .iter()
                    .filter(|f| f.category == c)
                    .map(|f| penalty(f.severity) * f.confidence)
                    .sum();
                (100.0 - p).max(0.0)
            });
            CategoryScore {
                category: c,
                score,
                weight: weight(c),
            }
        })
        .collect();
    let (num, den, worst) = categories
        .iter()
        .filter(|c| c.weight > 0.0)
        .filter_map(|c| c.score.map(|s| (s, c.weight)))
        .fold((0.0, 0.0, 100.0_f64), |(num, den, worst), (s, w)| {
            (num + s * w, den + w, worst.min(s))
        });
    let window_secs = match (w.first(), w.last()) {
        (Some(a), Some(b)) => (b.ts_ms - a.ts_ms) / 1000,
        _ => 0,
    };
    HealthReport {
        // No overall score until the sample window is complete, so it is never based on
        // startup data alone.
        overall: (enough && den > 0.0).then(|| (num / den + worst) / 2.0),
        baseline_samples: 0,
        checks_pending: false,
        categories,
        findings,
        samples_analyzed: w.len(),
        window_secs,
    }
}

/// A longer pause between samples (sleep, hibernate, stalled sampler, clock change)
/// ends an observation session: "sustained" cannot be claimed across it.
pub const MAX_SAMPLE_GAP_MS: i64 = 60_000;

/// The trailing run of samples with no gap larger than `MAX_SAMPLE_GAP_MS`.
pub fn latest_session(w: &[Sample]) -> &[Sample] {
    let start = w
        .windows(2)
        .rposition(|p| !(0..=MAX_SAMPLE_GAP_MS).contains(&(p[1].ts_ms - p[0].ts_ms)))
        .map_or(0, |i| i + 1);
    &w[start..]
}

pub fn analyze(w: &[Sample], t: &Thresholds) -> HealthReport {
    analyze_with(w, t, None)
}

/// Like `analyze`, additionally comparing against this machine's saved history.
pub fn analyze_with(w: &[Sample], t: &Thresholds, baseline: Option<&Baseline>) -> HealthReport {
    analyze_all(
        w,
        t,
        &Context {
            baseline,
            ..Context::default()
        },
    )
}

/// Inputs from outside the sample window. Each is optional.
#[derive(Default, Clone, Copy)]
pub struct Context<'a> {
    pub baseline: Option<&'a Baseline>,
    pub startup: Option<&'a StartupReport>,
    pub windows_health: Option<&'a WindowsHealth>,
    pub drives: Option<&'a [Drive]>,
    pub storage: Option<&'a StorageReport>,
    pub dev: Option<&'a DevReport>,
    pub battery: Option<&'a crate::power::BatteryHealth>,
}

/// Everything: sample rules, baseline comparison, and startup and stability findings.
pub fn analyze_all(w: &[Sample], t: &Thresholds, ctx: &Context) -> HealthReport {
    let baseline = ctx.baseline;
    let session = latest_session(w);
    let mut findings = run_rules_with(session, t, baseline);
    let mut extra = Vec::new();
    if let Some(drives) = ctx.drives {
        // Disk strain measured in this window makes a hard disk a likelier cause.
        let strain = findings.iter().any(|f| {
            f.id == "DISK-LATENCY-001"
                || (f.id == "MEM-PRESSURE-001" && f.severity == Severity::High)
        });
        findings.extend(storage::findings(drives, ctx.storage, strain, t));
    }
    if let Some(s) = ctx.startup {
        findings.extend(startup::findings(s, t));
        extra.extend([Category::Startup, Category::Stability]);
    }
    if let Some(h) = ctx.windows_health {
        findings.extend(health::findings(h, t));
        extra.extend([Category::Stability, Category::Drivers]);
    }
    if let Some(d) = ctx.dev {
        findings.extend(devenv::findings(d, t));
        extra.push(Category::Background);
    }
    if let Some(b) = ctx.battery {
        findings.extend(crate::power::battery_findings(b));
    }
    findings.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then(b.confidence.total_cmp(&a.confidence))
    });
    let mut report = score(recent(session, t), findings, t, &extra);
    // Zero until there is enough history to compare with.
    report.baseline_samples = baseline
        .filter(|b| b.cpu.is_some())
        .map_or(0, |b| b.samples);
    report
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn base(i: i64) -> Sample {
        Sample {
            ts_ms: i * 5000,
            cpu_percent: 10.0,
            cpu_freq_percent: Reading::Unsupported,
            cpu_temp_c: Reading::Unsupported,
            mem_total_bytes: 16 << 30,
            mem_available_bytes: 8 << 30,
            commit_percent: Reading::Value(40.0),
            hard_faults_per_sec: Reading::Value(5.0),
            disk_active_percent: Reading::Value(5.0),
            disk_latency_ms: Reading::Value(2.0),
            disk_queue_len: Reading::Value(0.1),
            system_free_percent: Reading::Value(50.0),
            top_procs: vec![],
            power: None,
            gpu_percent: Reading::Unavailable,
            gpu_dedicated_bytes: Reading::Unavailable,
        }
    }
    pub(crate) fn win(n: i64, f: impl Fn(&mut Sample, i64)) -> Vec<Sample> {
        (0..n)
            .map(|i| {
                let mut s = base(i);
                f(&mut s, i);
                s
            })
            .collect()
    }
    pub(crate) fn ids(f: &[Finding]) -> Vec<String> {
        f.iter().map(|x| x.id.clone()).collect()
    }

    #[test]
    fn samples_before_a_gap_are_not_analyzed() {
        // 20 saturated samples, a one-day pause, then only 3 new ones.
        let mut w = win(20, |s, _| s.cpu_percent = 100.0);
        w.extend(win(3, |s, _| s.ts_ms += 86_400_000));
        let r = analyze(&w, &Thresholds::default());
        assert_eq!(r.samples_analyzed, 3);
        assert!(r.findings.is_empty());
        assert_eq!(r.overall, None);
    }

    #[test]
    fn latest_session_boundaries() {
        assert!(latest_session(&[]).is_empty());
        assert_eq!(latest_session(&win(5, |_, _| {})).len(), 5);
        // A backwards clock step also starts a new session.
        let w = win(5, |s, i| {
            if i >= 3 {
                s.ts_ms -= 3_600_000
            }
        });
        assert_eq!(latest_session(&w).len(), 2);
    }

    #[test]
    fn new_load_after_a_long_calm_period_is_detected() {
        // 55 minutes idle, then the last 5 minutes saturated (5 s samples).
        let w = win(720, |s, i| {
            if i >= 660 {
                s.cpu_percent = 100.0
            }
        });
        let r = analyze(&w, &Thresholds::default());
        assert_eq!(ids(&r.findings), vec!["CPU-SUSTAINED-001"]);
        assert_eq!(r.window_secs, 300);
    }

    #[test]
    fn load_that_ended_before_the_window_is_not_reported() {
        let w = win(720, |s, i| {
            if i < 600 {
                s.cpu_percent = 100.0
            }
        });
        assert!(analyze(&w, &Thresholds::default()).findings.is_empty());
    }

    #[test]
    fn healthy_system_has_no_findings_and_high_score() {
        let w = win(20, |_, _| {});
        let r = analyze(&w, &Thresholds::default());
        assert!(r.findings.is_empty());
        assert_eq!(r.overall, Some(100.0));
    }

    #[test]
    fn too_few_samples_makes_no_decision() {
        let w = win(3, |s, _| s.cpu_percent = 100.0);
        let r = analyze(&w, &Thresholds::default());
        assert!(r.findings.is_empty());
        assert_eq!(r.overall, None);
    }

    #[test]
    fn single_spike_is_not_sustained() {
        let w = win(20, |s, i| {
            if i == 10 {
                s.cpu_percent = 100.0
            }
        });
        assert!(run_rules(&w, &Thresholds::default()).is_empty());
    }

    #[test]
    fn sustained_cpu_detected_with_process_evidence() {
        let w = win(20, |s, _| {
            s.cpu_percent = 95.0;
            s.top_procs = vec![ProcSample {
                pid: 1,
                name: "burn.exe".into(),
                cpu_percent: 80.0,
                mem_bytes: 1 << 20,
            }];
        });
        let f = run_rules(&w, &Thresholds::default());
        assert_eq!(ids(&f), vec!["CPU-SUSTAINED-001"]);
        assert_eq!(f[0].affected_processes, vec!["burn.exe"]);
    }

    #[test]
    fn thermal_throttling_requires_temp_and_freq() {
        let w = win(20, |s, _| {
            s.cpu_percent = 95.0;
            s.cpu_freq_percent = Reading::Value(50.0);
            s.cpu_temp_c = Reading::Value(95.0);
        });
        assert_eq!(
            ids(&run_rules(&w, &Thresholds::default())),
            vec!["CPU-THERMAL-001"]
        );
    }

    #[test]
    fn unavailable_sensor_is_stated_not_assumed() {
        let w = win(20, |s, _| {
            s.cpu_percent = 95.0;
            s.cpu_freq_percent = Reading::Value(50.0);
        });
        let f = run_rules(&w, &Thresholds::default());
        assert_eq!(f[0].id, "CPU-SUSTAINED-001");
        assert!(f[0].evidence.iter().any(|e| e.contains("not supported")));
    }

    #[test]
    fn insufficient_ram_blames_ram_not_disk() {
        let w = win(20, |s, _| {
            s.mem_available_bytes = 1 << 30;
            s.hard_faults_per_sec = Reading::Value(900.0);
            s.disk_active_percent = Reading::Value(100.0);
            s.disk_latency_ms = Reading::Value(120.0);
        });
        let f = run_rules(&w, &Thresholds::default());
        assert_eq!(ids(&f), vec!["MEM-PRESSURE-001"]); // no separate disk finding
        assert_eq!(f[0].severity, Severity::High);
        assert!(f[0].title.contains("Insufficient RAM"));
    }

    #[test]
    fn high_cache_use_alone_is_not_pressure() {
        let w = win(20, |s, _| s.mem_available_bytes = 3 << 30); // ~19% available
        assert!(run_rules(&w, &Thresholds::default()).is_empty());
    }

    #[test]
    fn disk_latency_without_memory_pressure() {
        let w = win(20, |s, _| s.disk_latency_ms = Reading::Value(150.0));
        assert_eq!(
            ids(&run_rules(&w, &Thresholds::default())),
            vec!["DISK-LATENCY-001"]
        );
    }

    #[test]
    fn low_disk_space() {
        let w = win(12, |s, _| s.system_free_percent = Reading::Value(3.0));
        let f = run_rules(&w, &Thresholds::default());
        assert_eq!(f[0].id, "STOR-LOWSPACE-001");
        assert_eq!(f[0].severity, Severity::High);
    }

    #[test]
    fn memory_leak_detected_but_flat_process_is_not() {
        let w = win(30, |s, i| {
            s.ts_ms = i * 60_000;
            s.top_procs = vec![
                ProcSample {
                    pid: 2,
                    name: "leaky.exe".into(),
                    cpu_percent: 1.0,
                    mem_bytes: (500 << 20) + (i as u64) * (100 << 20),
                },
                ProcSample {
                    pid: 3,
                    name: "steady.exe".into(),
                    cpu_percent: 1.0,
                    mem_bytes: 500 << 20,
                },
            ];
        });
        let f = run_rules(&w, &Thresholds::default());
        assert_eq!(f.len(), 1);
        assert!(f[0].id.starts_with("MEM-GROWTH-LEAKY"));
    }

    #[test]
    fn multi_process_apps_are_aggregated_for_leak_detection() {
        // Two same-named processes; combined memory is flat even though one grows while the other shrinks.
        let w = win(30, |s, i| {
            s.ts_ms = i * 60_000;
            let up = (100u64 << 20) + (i as u64) * (50 << 20);
            let down = (2000u64 << 20) - (i as u64) * (50 << 20);
            s.top_procs = vec![
                ProcSample {
                    pid: 1,
                    name: "chrome.exe".into(),
                    cpu_percent: 1.0,
                    mem_bytes: up,
                },
                ProcSample {
                    pid: 2,
                    name: "chrome.exe".into(),
                    cpu_percent: 1.0,
                    mem_bytes: down,
                },
            ];
        });
        assert!(run_rules(&w, &Thresholds::default()).is_empty());
    }

    #[test]
    fn overall_score_is_pulled_down_by_the_worst_category() {
        let w = win(30, |s, _| s.cpu_percent = 100.0);
        let r = analyze(&w, &Thresholds::default());
        let scored: Vec<(f64, f64)> = r
            .categories
            .iter()
            .filter_map(|c| c.score.map(|s| (s, c.weight)))
            .collect();
        let mean = scored.iter().map(|(s, w)| s * w).sum::<f64>()
            / scored.iter().map(|(_, w)| w).sum::<f64>();
        let worst = scored.iter().map(|(s, _)| *s).fold(100.0, f64::min);
        let overall = r.overall.unwrap();
        assert!(worst < mean);
        assert!((overall - (mean + worst) / 2.0).abs() < 1e-9);
    }

    #[test]
    fn startup_and_stability_are_scored_only_with_a_report() {
        let w = win(20, |_, _| {});
        let cat =
            |r: &HealthReport, c| r.categories.iter().find(|x| x.category == c).unwrap().score;
        let r = analyze(&w, &Thresholds::default());
        assert_eq!(cat(&r, Category::Stability), None);
        let report = StartupReport {
            unexpected_shutdowns: vec![1],
            ..Default::default()
        };
        let r = analyze_all(
            &w,
            &Thresholds::default(),
            &Context {
                startup: Some(&report),
                ..Context::default()
            },
        );
        assert_eq!(cat(&r, Category::Startup), Some(100.0));
        assert!(cat(&r, Category::Stability).unwrap() < 100.0);
        assert_eq!(r.findings[0].id, "STAB-SHUTDOWN-001");
    }

    #[test]
    fn startup_categories_are_scored_before_the_window_fills() {
        let w = win(3, |_, _| {});
        let report = StartupReport {
            unexpected_shutdowns: vec![1],
            ..Default::default()
        };
        let r = analyze_all(
            &w,
            &Thresholds::default(),
            &Context {
                startup: Some(&report),
                ..Context::default()
            },
        );
        let cat = |c| r.categories.iter().find(|x| x.category == c).unwrap().score;
        assert!(cat(Category::Stability).is_some());
        assert_eq!(cat(Category::Cpu), None);
        assert_eq!(r.overall, None);
    }

    #[test]
    fn missing_sensors_do_not_reduce_score() {
        let w = win(20, |s, _| {
            s.cpu_temp_c = Reading::Unsupported;
            s.cpu_freq_percent = Reading::Unsupported;
        });
        let r = analyze(&w, &Thresholds::default());
        let thermal = r
            .categories
            .iter()
            .find(|c| c.category == Category::Thermal)
            .unwrap();
        assert_eq!(thermal.score, None);
        assert_eq!(r.overall, Some(100.0));
    }
}
