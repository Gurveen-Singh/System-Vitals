//! Rules about particular programs and about departures from this machine's own history.
use crate::baseline::Baseline;
use crate::engine::{Thresholds, confidence, fix, frac};
use crate::model::*;
use std::collections::{HashMap, HashSet};

/// The memory of WSL 2 and other Hyper-V based virtual machines appears under these names.
const VM_NAMES: &[&str] = &["vmmemwsl", "vmmemwsl.exe", "vmmem", "vmmem.exe"];

/// CPU share per program, combining processes that share a name.
pub fn cpu_by_program(s: &Sample) -> HashMap<&str, f64> {
    let mut out: HashMap<&str, f64> = HashMap::new();
    for p in &s.top_procs {
        if p.pid != 0 {
            *out.entry(p.name.as_str()).or_default() += p.cpu_percent;
        }
    }
    out
}

/// WSL / virtual machine memory holding a large share of physical RAM.
pub fn virtual_machine_memory(w: &[Sample], t: &Thresholds) -> Option<Finding> {
    let share = |s: &Sample| -> f64 {
        let bytes: u64 = s
            .top_procs
            .iter()
            .filter(|p| VM_NAMES.contains(&p.name.to_lowercase().as_str()))
            .map(|p| p.mem_bytes)
            .sum();
        bytes as f64 * 100.0 / s.mem_total_bytes.max(1) as f64
    };
    let (fraction, count) = frac(w, |s| Some(share(s) >= t.vm_memory_percent))?;
    if fraction < t.sustained_fraction {
        return None;
    }
    let average = w.iter().map(share).sum::<f64>() / w.len() as f64;
    let pressure = frac(w, |s| {
        Some(s.mem_available_percent() < t.mem_low_available_percent)
    })
    .is_some_and(|(f, _)| f >= t.sustained_fraction);
    let mut evidence = vec![format!(
        "Virtual machine memory averaged {average:.0}% of physical RAM (limit {:.0}%) in {:.0}% of {count} samples",
        t.vm_memory_percent,
        fraction * 100.0
    )];
    if pressure {
        evidence.push("Available memory was low during the same window".into());
    }
    Some(Finding {
        id: "WSL-MEMORY-001".into(),
        category: Category::Memory,
        title: "WSL or a virtual machine is holding much of your memory".into(),
        description: "The vmmem process represents memory given to WSL 2, Docker Desktop or another virtual machine.".into(),
        evidence,
        hypothesis: "Workloads inside the virtual machine, or Linux file cache that has not been returned to Windows.".into(),
        alternatives: vec![
            "A virtual machine other than WSL (Windows Sandbox, Hyper-V)".into(),
            "An expected workload that needs this memory".into(),
        ],
        confidence: confidence(fraction, count, t.min_samples),
        severity: if pressure { Severity::Moderate } else { Severity::Low },
        affected_processes: vec!["vmmem".into()],
        fixes: vec![
            fix(FixClass::Moderate, "Stop containers and WSL sessions you are not using", "Running work inside them stops", false, false, true),
            fix(FixClass::Moderate, "Set a memory limit in %UserProfile%\\.wslconfig, then restart WSL", "Workloads that need more memory will slow down or fail", false, false, true),
        ],
        estimated_impact: "Memory returns to Windows when the virtual machine shrinks or stops; not quantified".into(),
        verification: "vmmem stays below the limit over a comparable window".into(),
    })
}

/// One program using a large share of the CPU while the system as a whole is not saturated.
pub fn busy_programs(w: &[Sample], t: &Thresholds, baseline: Option<&Baseline>) -> Vec<Finding> {
    let names: HashSet<&str> = w
        .iter()
        .flat_map(|s| cpu_by_program(s).into_keys())
        .collect();
    let per_sample: Vec<HashMap<&str, f64>> = w.iter().map(cpu_by_program).collect();
    let mut out = Vec::new();
    for name in names {
        let values: Vec<f64> = per_sample
            .iter()
            .map(|m| m.get(name).copied().unwrap_or(0.0))
            .collect();
        let over = values
            .iter()
            .filter(|v| **v >= t.program_cpu_percent)
            .count();
        let fraction = over as f64 / values.len().max(1) as f64;
        if fraction < t.sustained_fraction {
            continue;
        }
        let average = values.iter().sum::<f64>() / values.len() as f64;
        let usual = baseline.and_then(|b| b.program_cpu.get(name));
        let typical = usual.is_some_and(|u| average <= u.upper_limit(10.0));
        let mut evidence = vec![format!(
            "{name} used at least {:.0}% of total CPU in {:.0}% of {} samples (avg {average:.1}%)",
            t.program_cpu_percent,
            fraction * 100.0,
            values.len()
        )];
        evidence.push(match usual {
            Some(u) => format!(
                "When busy enough to be recorded, it has typically used {:.1}%",
                u.median
            ),
            None => "Not enough history to say what is normal for this program".into(),
        });
        out.push(Finding {
            id: format!("PROC-CPU-{}", name.to_uppercase().replace(' ', "_")),
            category: Category::Cpu,
            title: format!("{name} is using a lot of CPU"),
            description: "One program is consistently busy although the processor as a whole is not saturated.".into(),
            evidence,
            hypothesis: if typical {
                "This level is normal for this program on this machine.".into()
            } else {
                "A long-running task, or a program stuck doing repeated work.".into()
            },
            alternatives: vec!["Intentional work: build, export, scan, sync or update".into()],
            confidence: confidence(fraction, values.len(), t.min_samples) * 0.8,
            severity: if typical { Severity::Low } else { Severity::Moderate },
            affected_processes: vec![name.to_string()],
            fixes: vec![fix(FixClass::Moderate, "If you do not expect this work, close and reopen the program", "Unsaved work may be lost", false, false, true)],
            estimated_impact: "Frees CPU for other work if the activity is not needed".into(),
            verification: "The program stays below the limit over a comparable window".into(),
        });
    }
    out
}

/// Sustained departures from this machine's own history, for areas no other rule explains.
pub fn unusual_for_this_machine(
    w: &[Sample],
    t: &Thresholds,
    baseline: &Baseline,
    explained: &[Finding],
) -> Vec<Finding> {
    type Metric<'a> = (
        &'a str,
        Category,
        &'a str,
        Option<crate::baseline::Stat>,
        // Smallest rise worth mentioning.
        f64,
        &'a str,
        fn(&Sample) -> Option<f64>,
    );
    let metrics: [Metric; 3] = [
        (
            "BASE-CPU-001",
            Category::Cpu,
            "CPU use",
            baseline.cpu,
            20.0,
            "%",
            |s| Some(s.cpu_percent),
        ),
        (
            "BASE-MEM-001",
            Category::Memory,
            "Memory use",
            baseline.mem_used,
            15.0,
            "%",
            |s| Some(100.0 - s.mem_available_percent()),
        ),
        (
            "BASE-DISK-001",
            Category::Storage,
            "Disk latency",
            baseline.disk_latency,
            15.0,
            " ms",
            |s| s.disk_latency_ms.value(),
        ),
    ];
    let mut out = Vec::new();
    for (id, category, label, stat, floor, unit, value) in metrics {
        let Some(stat) = stat else { continue };
        if explained.iter().any(|f| f.category == category) {
            continue;
        }
        let limit = stat.upper_limit(floor);
        let Some((fraction, count)) = frac(w, |s| value(s).map(|v| v > limit)) else {
            continue;
        };
        if fraction < t.sustained_fraction {
            continue;
        }
        let values: Vec<f64> = w.iter().filter_map(value).collect();
        let average = values.iter().sum::<f64>() / values.len() as f64;
        out.push(Finding {
            id: id.into(),
            category,
            title: format!("{label} is unusually high for this computer"),
            description: "Higher than this machine's own saved history, though not necessarily a problem.".into(),
            evidence: vec![
                format!("Now averaging {average:.1}{unit}; typical is {:.1}{unit}", stat.median),
                format!("Above {limit:.1}{unit} in {:.0}% of {count} samples, compared with {} saved samples", fraction * 100.0, baseline.samples),
            ],
            hypothesis: "Something is running or has changed compared with your usual use.".into(),
            alternatives: vec!["A new but legitimate workload".into(), "History collected during unusually quiet periods".into()],
            confidence: confidence(fraction, count, t.min_samples) * 0.7,
            severity: Severity::Low,
            affected_processes: vec![],
            fixes: vec![fix(FixClass::Moderate, "Check Process Explorer for what is active", "None", false, false, true)],
            estimated_impact: "Unknown until the source is identified".into(),
            verification: "Value returns to the usual range".into(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::baseline::{Baseline, Stat};
    use crate::engine::tests::{ids, win};
    use crate::engine::{Thresholds, analyze, analyze_with};
    use crate::model::*;

    fn proc_(name: &str, cpu: f64, mem: u64) -> ProcSample {
        ProcSample {
            pid: 42,
            name: name.into(),
            cpu_percent: cpu,
            mem_bytes: mem,
        }
    }

    #[test]
    fn large_wsl_memory_is_reported_with_severity_following_pressure() {
        // 6 GB of 16 GB, plenty still available.
        let w = win(20, |s, _| {
            s.top_procs = vec![proc_("vmmemWSL", 1.0, 6 << 30)]
        });
        let r = analyze(&w, &Thresholds::default());
        assert_eq!(ids(&r.findings), vec!["WSL-MEMORY-001"]);
        assert_eq!(r.findings[0].severity, Severity::Low);

        let w = win(20, |s, _| {
            s.mem_available_bytes = 1 << 30;
            s.top_procs = vec![proc_("vmmem", 1.0, 9 << 30)];
        });
        let f = analyze(&w, &Thresholds::default()).findings;
        let wsl = f.iter().find(|f| f.id == "WSL-MEMORY-001").unwrap();
        assert_eq!(wsl.severity, Severity::Moderate);
    }

    #[test]
    fn small_wsl_memory_is_ignored() {
        let w = win(20, |s, _| {
            s.top_procs = vec![proc_("vmmemWSL", 1.0, 1 << 30)]
        });
        assert!(analyze(&w, &Thresholds::default()).findings.is_empty());
    }

    #[test]
    fn one_busy_program_is_reported_when_the_system_is_not_saturated() {
        // Two processes of one program, 15% each.
        let w = win(20, |s, _| {
            s.cpu_percent = 40.0;
            s.top_procs = vec![proc_("hog.exe", 15.0, 1), proc_("hog.exe", 15.0, 1)];
        });
        let r = analyze(&w, &Thresholds::default());
        assert_eq!(ids(&r.findings), vec!["PROC-CPU-HOG.EXE"]);
        assert_eq!(r.findings[0].severity, Severity::Moderate);
    }

    #[test]
    fn a_saturated_system_is_not_reported_twice() {
        let w = win(20, |s, _| {
            s.cpu_percent = 99.0;
            s.top_procs = vec![proc_("hog.exe", 90.0, 1)];
        });
        assert_eq!(
            ids(&analyze(&w, &Thresholds::default()).findings),
            vec!["CPU-SUSTAINED-001"]
        );
    }

    #[test]
    fn usual_behaviour_of_a_program_is_rated_low() {
        let mut base = Baseline::default();
        base.program_cpu.insert(
            "hog.exe".into(),
            Stat {
                median: 30.0,
                mad: 2.0,
            },
        );
        let w = win(20, |s, _| s.top_procs = vec![proc_("hog.exe", 30.0, 1)]);
        let r = analyze_with(&w, &Thresholds::default(), Some(&base));
        assert_eq!(r.findings[0].severity, Severity::Low);
    }

    #[test]
    fn departure_from_history_is_low_severity_and_needs_a_baseline() {
        let w = win(20, |s, _| s.cpu_percent = 60.0);
        assert!(analyze(&w, &Thresholds::default()).findings.is_empty());
        let base = Baseline {
            samples: 1000,
            cpu: Some(Stat {
                median: 8.0,
                mad: 3.0,
            }),
            ..Baseline::default()
        };
        let r = analyze_with(&w, &Thresholds::default(), Some(&base));
        assert_eq!(ids(&r.findings), vec!["BASE-CPU-001"]);
        assert_eq!(r.findings[0].severity, Severity::Low);
        assert_eq!(r.baseline_samples, 1000);
    }

    #[test]
    fn a_noisy_history_widens_what_counts_as_usual() {
        let base = Baseline {
            samples: 1000,
            cpu: Some(Stat {
                median: 30.0,
                mad: 15.0,
            }),
            ..Baseline::default()
        };
        let w = win(20, |s, _| s.cpu_percent = 60.0);
        assert!(
            analyze_with(&w, &Thresholds::default(), Some(&base))
                .findings
                .is_empty()
        );
    }
}
