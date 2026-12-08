//! What is normal for this machine: median and spread of saved history.
//! Only numbers are retained while building, never whole samples.
use crate::model::Sample;
use crate::process_rules::cpu_by_program;
use std::collections::HashMap;

/// About two hours of history saved every 30 s.
pub const MIN_SAMPLES: usize = 240;
/// A program needs this many appearances before its own usage counts as known.
const MIN_PROGRAM_SAMPLES: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stat {
    pub median: f64,
    /// Median absolute deviation from the median.
    pub mad: f64,
}

impl Stat {
    /// Values above this are unusual: three robust standard deviations over the median,
    /// and never less than `floor` above it, so a very steady history is not over-sensitive.
    pub fn upper_limit(&self, floor: f64) -> f64 {
        self.median + (3.0 * 1.4826 * self.mad).max(floor)
    }
}

#[derive(Debug, Default)]
pub struct Baseline {
    pub samples: usize,
    pub cpu: Option<Stat>,
    pub mem_used: Option<Stat>,
    pub disk_latency: Option<Stat>,
    /// CPU share per program, measured while it was among the busiest or largest.
    pub program_cpu: HashMap<String, Stat>,
}

#[derive(Default)]
pub struct Builder {
    samples: usize,
    cpu: Vec<f32>,
    mem_used: Vec<f32>,
    disk_latency: Vec<f32>,
    program_cpu: HashMap<String, Vec<f32>>,
}

impl Builder {
    pub fn add(&mut self, s: &Sample) {
        self.samples += 1;
        self.cpu.push(s.cpu_percent as f32);
        self.mem_used
            .push((100.0 - s.mem_available_percent()) as f32);
        if let Some(v) = s.disk_latency_ms.value() {
            self.disk_latency.push(v as f32);
        }
        for (name, cpu) in cpu_by_program(s) {
            self.program_cpu
                .entry(name.to_string())
                .or_default()
                .push(cpu as f32);
        }
    }

    pub fn finish(self) -> Baseline {
        let enough = |v: Vec<f32>, min| (v.len() >= min).then(|| stat(v));
        Baseline {
            samples: self.samples,
            cpu: enough(self.cpu, MIN_SAMPLES),
            mem_used: enough(self.mem_used, MIN_SAMPLES),
            disk_latency: enough(self.disk_latency, MIN_SAMPLES),
            program_cpu: self
                .program_cpu
                .into_iter()
                .filter_map(|(k, v)| enough(v, MIN_PROGRAM_SAMPLES).map(|s| (k, s)))
                .collect(),
        }
    }
}

fn median(sorted: &[f32]) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return 0.0;
    }
    (f64::from(sorted[(n - 1) / 2]) + f64::from(sorted[n / 2])) / 2.0
}

fn stat(mut v: Vec<f32>) -> Stat {
    v.sort_by(f32::total_cmp);
    let m = median(&v);
    let mut deviations: Vec<f32> = v.iter().map(|x| (f64::from(*x) - m).abs() as f32).collect();
    deviations.sort_by(f32::total_cmp);
    Stat {
        median: m,
        mad: median(&deviations),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::win;

    #[test]
    fn median_and_spread_resist_outliers() {
        let s = stat(vec![10.0, 11.0, 12.0, 13.0, 500.0]);
        assert_eq!(s.median, 12.0);
        assert_eq!(s.mad, 1.0);
        assert_eq!(s.upper_limit(20.0), 32.0);
    }

    #[test]
    fn short_history_gives_no_baseline() {
        let mut b = Builder::default();
        win(MIN_SAMPLES as i64 - 1, |_, _| {})
            .iter()
            .for_each(|s| b.add(s));
        let base = b.finish();
        assert_eq!(base.samples, MIN_SAMPLES - 1);
        assert!(base.cpu.is_none());
    }

    #[test]
    fn enough_history_gives_a_baseline() {
        let mut b = Builder::default();
        win(MIN_SAMPLES as i64, |s, _| s.cpu_percent = 7.0)
            .iter()
            .for_each(|s| b.add(s));
        assert_eq!(b.finish().cpu.unwrap().median, 7.0);
    }
}

#[cfg(test)]
mod real_history {
    use super::*;
    use crate::store::Store;

    /// Builds a baseline from a *copy* of a real database named by `SV_DB_COPY`.
    #[test]
    #[ignore = "diagnostic report"]
    fn baseline_report() {
        let path = std::env::var("SV_DB_COPY").expect("set SV_DB_COPY to a database copy");
        let store = Store::open(std::path::Path::new(&path)).unwrap();
        let started = std::time::Instant::now();
        let mut builder = Builder::default();
        store.for_each_before(i64::MAX, |s| builder.add(s)).unwrap();
        let b = builder.finish();
        println!("{} samples read in {:?}", b.samples, started.elapsed());
        println!("cpu {:?}", b.cpu);
        println!("memory used {:?}", b.mem_used);
        println!("disk latency {:?}", b.disk_latency);
        let mut programs: Vec<_> = b.program_cpu.iter().collect();
        programs.sort_by(|a, b| b.1.median.total_cmp(&a.1.median));
        for (name, stat) in programs.iter().take(10) {
            println!("  {name}: {stat:?}");
        }
    }
}
