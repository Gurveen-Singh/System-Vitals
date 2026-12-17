//! Saved history condensed for the History page: fixed time buckets with averages and peaks.
use crate::model::Sample;
use serde::Serialize;

/// One time bucket. Buckets without samples are left out, so the chart shows a gap.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct TrendPoint {
    /// Start of the bucket.
    pub ts_ms: i64,
    pub samples: u32,
    pub cpu_avg: f64,
    pub cpu_max: f64,
    pub mem_used_avg: f64,
    pub mem_used_max: f64,
    /// `None` when no sample in the bucket had a reading.
    pub disk_active_avg: Option<f64>,
    pub gpu_avg: Option<f64>,
}

#[derive(Default)]
struct Acc {
    n: u32,
    cpu: f64,
    cpu_max: f64,
    mem: f64,
    mem_max: f64,
    disk: (f64, u32),
    gpu: (f64, u32),
}

/// Condenses samples in `[from_ms, to_ms)` into at most `buckets` points.
pub struct Trend {
    from_ms: i64,
    width_ms: i64,
    acc: Vec<Acc>,
}

impl Trend {
    pub fn new(from_ms: i64, to_ms: i64, buckets: usize) -> Self {
        let buckets = buckets.max(1);
        let width_ms = ((to_ms - from_ms).max(1) as f64 / buckets as f64).ceil() as i64;
        Self {
            from_ms,
            width_ms: width_ms.max(1),
            acc: (0..buckets).map(|_| Acc::default()).collect(),
        }
    }

    pub fn add(&mut self, s: &Sample) {
        let i = (s.ts_ms - self.from_ms).div_euclid(self.width_ms);
        let Some(a) = usize::try_from(i).ok().and_then(|i| self.acc.get_mut(i)) else {
            return;
        };
        let mem = 100.0 - s.mem_available_percent();
        a.n += 1;
        a.cpu += s.cpu_percent;
        a.cpu_max = a.cpu_max.max(s.cpu_percent);
        a.mem += mem;
        a.mem_max = a.mem_max.max(mem);
        if let Some(v) = s.disk_active_percent.value() {
            a.disk.0 += v;
            a.disk.1 += 1;
        }
        if let Some(v) = s.gpu_percent.value() {
            a.gpu.0 += v;
            a.gpu.1 += 1;
        }
    }

    pub fn finish(self) -> Vec<TrendPoint> {
        let mean = |(sum, n): (f64, u32)| (n > 0).then(|| sum / f64::from(n));
        self.acc
            .into_iter()
            .enumerate()
            .filter(|(_, a)| a.n > 0)
            .map(|(i, a)| TrendPoint {
                ts_ms: self.from_ms + i as i64 * self.width_ms,
                samples: a.n,
                cpu_avg: a.cpu / f64::from(a.n),
                cpu_max: a.cpu_max,
                mem_used_avg: a.mem / f64::from(a.n),
                mem_used_max: a.mem_max,
                disk_active_avg: mean(a.disk),
                gpu_avg: mean(a.gpu),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::base;
    use crate::model::Reading;

    fn at(ts_ms: i64, cpu: f64) -> Sample {
        let mut s = base(0);
        s.ts_ms = ts_ms;
        s.cpu_percent = cpu;
        s
    }

    #[test]
    fn buckets_hold_averages_and_peaks() {
        let mut t = Trend::new(0, 1000, 10); // 100 ms buckets
        t.add(&at(0, 10.0));
        t.add(&at(50, 30.0));
        t.add(&at(250, 80.0));
        let p = t.finish();
        assert_eq!(p.len(), 2, "the empty bucket in between is left out");
        assert_eq!(p[0].ts_ms, 0);
        assert_eq!(p[0].samples, 2);
        assert_eq!(p[0].cpu_avg, 20.0);
        assert_eq!(p[0].cpu_max, 30.0);
        assert_eq!(p[1].ts_ms, 200);
        assert_eq!(p[1].cpu_max, 80.0);
    }

    #[test]
    fn samples_outside_the_range_are_ignored_and_missing_readings_stay_missing() {
        let mut t = Trend::new(1000, 2000, 4);
        t.add(&at(999, 50.0));
        t.add(&at(2000, 50.0));
        let mut s = at(1500, 5.0);
        s.disk_active_percent = Reading::Unavailable;
        s.gpu_percent = Reading::Value(40.0);
        t.add(&s);
        let p = t.finish();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].disk_active_avg, None);
        assert_eq!(p[0].gpu_avg, Some(40.0));
    }
}

#[cfg(test)]
mod timing {
    /// Times the History query on a copy of a real database: SV_TREND_DB=<path>.
    #[test]
    #[ignore = "needs SV_TREND_DB"]
    fn trend_timing() {
        let path = std::env::var("SV_TREND_DB").expect("SV_TREND_DB");
        let store = crate::store::Store::open(std::path::Path::new(&path)).unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        for hours in [1i64, 24, 168] {
            let started = std::time::Instant::now();
            let mut t = super::Trend::new(now - hours * 3_600_000, now, 240);
            let mut n = 0;
            store
                .for_each_between(now - hours * 3_600_000, now, |s| {
                    n += 1;
                    t.add(s)
                })
                .unwrap();
            let points = t.finish().len();
            println!(
                "{hours} h: {n} samples -> {points} points in {:?}",
                started.elapsed()
            );
        }
    }
}

#[cfg(test)]
mod timing_full_week {
    use crate::engine::tests::base;
    use crate::model::ProcSample;

    /// A week of samples every 30 s, with process lists like real ones.
    #[test]
    #[ignore = "timing"]
    fn full_week_timing() {
        let dir = std::env::temp_dir().join(format!("sv-trend-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::store::Store::open(&dir.join("t.db")).unwrap();
        let n = 7 * 24 * 120;
        for i in 0..n {
            let mut s = base(0);
            s.ts_ms = i * 30_000;
            s.top_procs = (0..16)
                .map(|p| ProcSample {
                    pid: p,
                    name: format!("process-name-{p}.exe"),
                    cpu_percent: 1.0,
                    mem_bytes: 1 << 26,
                })
                .collect();
            store.insert(&s).unwrap();
        }
        let started = std::time::Instant::now();
        let mut t = super::Trend::new(0, n * 30_000, 240);
        store.for_each_between(0, n * 30_000, |s| t.add(s)).unwrap();
        println!(
            "{n} samples -> {} points in {:?}",
            t.finish().len(),
            started.elapsed()
        );
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
