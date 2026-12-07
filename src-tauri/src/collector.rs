//! System collectors. `sysinfo` provides CPU/memory/processes/disks; PDH provides paging,
//! disk latency/queue and CPU clock. Anything a counter cannot supply is reported as
//! `Unsupported`/`Unavailable`; values are never invented.
use crate::model::{ProcSample, Reading, Sample};
use serde::Serialize;
use std::time::{SystemTime, UNIX_EPOCH};
use sysinfo::{
    CpuRefreshKind, Disks, MemoryRefreshKind, ProcessRefreshKind, ProcessesToUpdate, RefreshKind,
    System,
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessInfo {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    pub exe_path: Option<String>,
    pub cpu_percent: f64,
    pub mem_bytes: u64,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub uptime_secs: u64,
}

pub struct Collector {
    sys: System,
    disks: Disks,
    #[cfg(windows)]
    pdh: Option<pdh::Counters>,
    cores: f64,
}

impl Collector {
    pub fn new() -> Self {
        let mut sys = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::everything())
                .with_memory(MemoryRefreshKind::everything()),
        );
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::everything(),
        );
        let cores = sys.cpus().len().max(1) as f64;
        Self {
            sys,
            disks: Disks::new_with_refreshed_list(),
            #[cfg(windows)]
            pdh: pdh::Counters::open(),
            cores,
        }
    }

    fn refresh(&mut self) {
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::everything(),
        );
    }

    pub fn sample(&mut self, top_n: usize) -> Sample {
        self.refresh();
        self.disks.refresh(true);
        #[cfg(windows)]
        let p = self.pdh.as_mut().map(|c| c.read());
        #[cfg(not(windows))]
        let p: Option<PdhValues> = None;
        let p = p.unwrap_or_default();

        let mut procs: Vec<ProcSample> = self
            .sys
            .processes()
            .values()
            .map(|pr| ProcSample {
                pid: pr.pid().as_u32(),
                name: pr.name().to_string_lossy().into_owned(),
                cpu_percent: pr.cpu_usage() as f64 / self.cores,
                mem_bytes: pr.memory(),
            })
            .collect();
        procs.sort_by(|a, b| b.cpu_percent.total_cmp(&a.cpu_percent));
        // Keep the top CPU consumers plus the top memory consumers so memory rules have data.
        let mut by_mem = procs.clone();
        by_mem.sort_by_key(|p| std::cmp::Reverse(p.mem_bytes));
        procs.truncate(top_n);
        for m in by_mem.into_iter().take(top_n) {
            if !procs.iter().any(|x| x.pid == m.pid) {
                procs.push(m);
            }
        }

        Sample {
            ts_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0),
            cpu_percent: self.sys.global_cpu_usage() as f64,
            cpu_freq_percent: p.cpu_freq,
            // Temperature needs vendor/WMI ACPI support that is unreliable; reported honestly.
            cpu_temp_c: Reading::Unsupported,
            mem_total_bytes: self.sys.total_memory(),
            mem_available_bytes: self.sys.available_memory(),
            commit_percent: p.commit,
            hard_faults_per_sec: p.hard_faults,
            disk_active_percent: p.disk_active,
            disk_latency_ms: p.disk_latency,
            disk_queue_len: p.disk_queue,
            system_free_percent: self.system_free_percent(),
            top_procs: procs,
        }
    }

    fn system_free_percent(&self) -> Reading {
        let sysdrive = std::env::var("SystemDrive")
            .unwrap_or_else(|_| "C:".into())
            .to_uppercase();
        for d in self.disks.list() {
            if d.mount_point()
                .to_string_lossy()
                .to_uppercase()
                .starts_with(&sysdrive)
                && d.total_space() > 0
            {
                return Reading::Value(d.available_space() as f64 * 100.0 / d.total_space() as f64);
            }
        }
        Reading::Unavailable
    }

    pub fn processes(&mut self) -> Vec<ProcessInfo> {
        self.refresh();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.sys
            .processes()
            .values()
            .map(|p| {
                let io = p.disk_usage();
                ProcessInfo {
                    pid: p.pid().as_u32(),
                    parent_pid: p.parent().map(|x| x.as_u32()),
                    name: p.name().to_string_lossy().into_owned(),
                    exe_path: p.exe().map(|x| x.to_string_lossy().into_owned()),
                    cpu_percent: p.cpu_usage() as f64 / self.cores,
                    mem_bytes: p.memory(),
                    disk_read_bps: io.read_bytes,
                    disk_write_bps: io.written_bytes,
                    uptime_secs: now.saturating_sub(p.start_time()),
                }
            })
            .collect()
    }
}

impl Default for Collector {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy)]
pub struct PdhValues {
    pub cpu_freq: Reading,
    pub commit: Reading,
    pub hard_faults: Reading,
    pub disk_active: Reading,
    pub disk_latency: Reading,
    pub disk_queue: Reading,
}

impl Default for PdhValues {
    fn default() -> Self {
        let u = Reading::Unavailable;
        Self {
            cpu_freq: u,
            commit: u,
            hard_faults: u,
            disk_active: u,
            disk_latency: u,
            disk_queue: u,
        }
    }
}

#[cfg(windows)]
mod pdh {
    use super::PdhValues;
    use crate::model::Reading;
    use windows::Win32::System::Performance::*;
    use windows::core::PCWSTR;

    pub struct Counters {
        query: PDH_HQUERY,
        cpu_freq: Option<PDH_HCOUNTER>,
        commit: Option<PDH_HCOUNTER>,
        faults: Option<PDH_HCOUNTER>,
        active: Option<PDH_HCOUNTER>,
        latency: Option<PDH_HCOUNTER>,
        queue: Option<PDH_HCOUNTER>,
    }

    // SAFETY: PDH query/counter handles are opaque and not thread-affine. `Counters` is only
    // ever used behind a `Mutex` (see AppState), so access is serialized.
    unsafe impl Send for Counters {}

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    impl Counters {
        pub fn open() -> Option<Self> {
            unsafe {
                let mut q = PDH_HQUERY::default();
                if PdhOpenQueryW(PCWSTR::null(), 0, &mut q) != 0 {
                    return None;
                }
                let add = |path: &str| -> Option<PDH_HCOUNTER> {
                    let w = wide(path);
                    let mut h = PDH_HCOUNTER::default();
                    (PdhAddEnglishCounterW(q, PCWSTR(w.as_ptr()), 0, &mut h) == 0).then_some(h)
                };
                let c = Self {
                    query: q,
                    cpu_freq: add("\\Processor Information(_Total)\\% Processor Performance"),
                    commit: add("\\Memory\\% Committed Bytes In Use"),
                    faults: add("\\Memory\\Pages Input/sec"),
                    active: add("\\PhysicalDisk(_Total)\\% Disk Time"),
                    latency: add("\\PhysicalDisk(_Total)\\Avg. Disk sec/Transfer"),
                    queue: add("\\PhysicalDisk(_Total)\\Current Disk Queue Length"),
                };
                // Rate counters need a baseline collection.
                let _ = PdhCollectQueryData(q);
                Some(c)
            }
        }

        fn get(&self, h: Option<PDH_HCOUNTER>, scale: f64) -> Reading {
            let Some(h) = h else {
                return Reading::Unavailable;
            };
            unsafe {
                let mut v = PDH_FMT_COUNTERVALUE::default();
                if PdhGetFormattedCounterValue(h, PDH_FMT_DOUBLE, None, &mut v) != 0
                    || v.CStatus != 0
                {
                    return Reading::Unavailable;
                }
                Reading::Value(v.Anonymous.doubleValue * scale)
            }
        }

        pub fn read(&mut self) -> PdhValues {
            unsafe {
                if PdhCollectQueryData(self.query) != 0 {
                    return PdhValues::default();
                }
            }
            PdhValues {
                cpu_freq: self.get(self.cpu_freq, 1.0),
                commit: self.get(self.commit, 1.0),
                hard_faults: self.get(self.faults, 1.0),
                disk_active: match self.get(self.active, 1.0) {
                    Reading::Value(v) => Reading::Value(v.min(100.0)),
                    r => r,
                },
                disk_latency: self.get(self.latency, 1000.0),
                disk_queue: self.get(self.queue, 1.0),
            }
        }
    }

    impl Drop for Counters {
        fn drop(&mut self) {
            unsafe {
                let _ = PdhCloseQuery(self.query);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads the real machine; asserts structural sanity only (values vary by host).
    #[test]
    fn live_sample_is_sane() {
        let mut c = Collector::new();
        std::thread::sleep(std::time::Duration::from_millis(1200));
        let s = c.sample(5);
        println!("{s:#?}");
        assert!(s.mem_total_bytes > 0);
        assert!(s.mem_available_bytes <= s.mem_total_bytes);
        assert!((0.0..=100.0).contains(&s.cpu_percent));
        assert!(!s.top_procs.is_empty());
        assert!(!c.processes().is_empty());
    }
}
