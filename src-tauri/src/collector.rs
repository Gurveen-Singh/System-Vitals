//! System collectors. `sysinfo` provides CPU/memory/processes/disks; PDH provides paging,
//! disk latency/queue and CPU clock. Anything a counter cannot supply is reported as
//! `Unsupported`/`Unavailable`; values are never invented.
use crate::classify::{ProcessClass, Subject, classify};
use crate::model::{ProcSample, Reading, Sample};
use crate::ownership;
use crate::signature::{SignatureCache, SignatureInfo, SignatureStatus};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::{
    CpuRefreshKind, Disks, MemoryRefreshKind, ProcessRefreshKind, ProcessesToUpdate, RefreshKind,
    System,
};

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ProcessInfo {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    pub exe_path: Option<String>,
    /// The path was taken from service configuration, not read from the running process.
    pub path_from_service: bool,
    pub cpu_percent: f64,
    pub mem_bytes: u64,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub uptime_secs: u64,
    pub signature: SignatureInfo,
    pub services: Vec<String>,
    pub class: ProcessClass,
    pub class_reasons: Vec<String>,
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
            gpu_percent: p.gpu,
            gpu_dedicated_bytes: p.gpu_dedicated_bytes,
            top_procs: procs,
            power: crate::power_collect::power_state(),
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
}

impl Default for Collector {
    fn default() -> Self {
        Self::new()
    }
}

/// Process listing for the explorer. Separate from `Collector` on purpose: CPU and I/O
/// figures are deltas since the previous refresh, so sharing one `System` would let the UI
/// shorten the sampler's measurement interval.
pub struct ProcessMonitor {
    sys: System,
    cores: f64,
    refreshed: Instant,
    signatures: Arc<SignatureCache>,
    system_root: String,
    /// Configured executable per service name; looked up once.
    service_paths: HashMap<String, Option<String>>,
}

impl ProcessMonitor {
    pub fn new() -> Self {
        Self::with_signatures(Arc::new(SignatureCache::new()))
    }

    /// Shares signature results with other users of the cache.
    pub fn with_signatures(signatures: Arc<SignatureCache>) -> Self {
        let mut sys = System::new_with_specifics(
            RefreshKind::nothing().with_cpu(CpuRefreshKind::everything()),
        );
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::everything(),
        );
        let cores = sys.cpus().len().max(1) as f64;
        Self {
            sys,
            cores,
            refreshed: Instant::now(),
            signatures,
            service_paths: HashMap::new(),
            system_root: std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()),
        }
    }

    pub fn processes(&mut self) -> Vec<ProcessInfo> {
        self.sys.refresh_cpu_usage();
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::everything(),
        );
        let elapsed = self.refreshed.elapsed();
        self.refreshed = Instant::now();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let services = ownership::services_by_pid();
        let windowed = ownership::pids_with_windows();
        // Multi-process apps show one window for many processes of the same file.
        let windowed_programs: HashSet<&Path> = self
            .sys
            .processes()
            .values()
            .filter(|p| windowed.contains(&p.pid().as_u32()))
            .filter_map(|p| p.exe())
            .collect();
        for name in services.values().flatten() {
            if !self.service_paths.contains_key(name) {
                let path = ownership::service_command_line(name)
                    .and_then(|l| ownership::service_executable(&l, &self.system_root));
                self.service_paths.insert(name.clone(), path);
            }
        }
        self.sys
            .processes()
            .values()
            .map(|p| {
                let io = p.disk_usage();
                let pid = p.pid().as_u32();
                let name = p.name().to_string_lossy().into_owned();
                let hosted = services.get(&pid).cloned().unwrap_or_default();
                let read_path = p.exe().map(|x| x.to_string_lossy().into_owned());
                // Accept a configured path only if its file name matches the process.
                let service_path = if read_path.is_none() {
                    hosted
                        .iter()
                        .filter_map(|s| self.service_paths.get(s)?.as_ref())
                        .find(|path| {
                            Path::new(path)
                                .file_name()
                                .is_some_and(|f| f.to_string_lossy().eq_ignore_ascii_case(&name))
                        })
                        .cloned()
                } else {
                    None
                };
                let path_from_service = service_path.is_some();
                let exe_path = read_path.or(service_path);
                let signature = exe_path.as_deref().map_or_else(
                    || SignatureInfo::of(SignatureStatus::Unavailable),
                    |x| self.signatures.get(Path::new(x)),
                );
                let (class, mut class_reasons) = classify(&Subject {
                    pid,
                    name: &name,
                    exe_path: exe_path.as_deref(),
                    signature: &signature,
                    program_has_window: windowed.contains(&pid)
                        || p.exe().is_some_and(|x| windowed_programs.contains(x)),
                    hosts_services: !hosted.is_empty(),
                    system_root: &self.system_root,
                });
                if path_from_service {
                    class_reasons.push(
                        "File path comes from the service configuration; the running process cannot be read without elevation.".into(),
                    );
                }
                ProcessInfo {
                    pid,
                    parent_pid: p.parent().map(|x| x.as_u32()),
                    name,
                    exe_path,
                    path_from_service,
                    cpu_percent: p.cpu_usage() as f64 / self.cores,
                    mem_bytes: p.memory(),
                    disk_read_bps: per_second(io.read_bytes, elapsed),
                    disk_write_bps: per_second(io.written_bytes, elapsed),
                    uptime_secs: now.saturating_sub(p.start_time()),
                    signature,
                    services: hosted,
                    class,
                    class_reasons,
                }
            })
            .collect()
    }
}

impl Default for ProcessMonitor {
    fn default() -> Self {
        Self::new()
    }
}

fn per_second(bytes: u64, elapsed: Duration) -> u64 {
    (bytes as f64 / elapsed.as_secs_f64().max(0.001)) as u64
}

/// GPU busy percentage as Task Manager shows it: each engine's use summed over processes,
/// then the busiest engine. Instances are named `pid_<n>_luid_<adapter>_phys_<n>_eng_<n>_engtype_<type>`.
pub fn busiest_gpu_engine(items: &[(String, f64)]) -> Option<f64> {
    let mut engines: std::collections::HashMap<&str, f64> = std::collections::HashMap::new();
    for (name, v) in items {
        if let Some((_, engine)) = name.split_once("_luid_") {
            *engines.entry(engine).or_default() += v.max(0.0);
        }
    }
    engines
        .values()
        .copied()
        .reduce(f64::max)
        .map(|v| v.min(100.0))
}

#[derive(Clone, Copy)]
pub struct PdhValues {
    pub cpu_freq: Reading,
    pub commit: Reading,
    pub hard_faults: Reading,
    pub disk_active: Reading,
    pub disk_latency: Reading,
    pub disk_queue: Reading,
    pub gpu: Reading,
    pub gpu_dedicated_bytes: Reading,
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
            gpu: u,
            gpu_dedicated_bytes: u,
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
        /// Per process and engine; read as an array.
        gpu: Option<PDH_HCOUNTER>,
        /// Per adapter; summed.
        gpu_memory: Option<PDH_HCOUNTER>,
    }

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
                    gpu: add("\\GPU Engine(*)\\Utilization Percentage"),
                    gpu_memory: add("\\GPU Adapter Memory(*)\\Dedicated Usage"),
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

        /// Every instance of a wildcard counter as (name, value).
        fn array(&self, h: Option<PDH_HCOUNTER>) -> Option<Vec<(String, f64)>> {
            let h = h?;
            unsafe {
                let (mut size, mut count) = (0u32, 0u32);
                let r =
                    PdhGetFormattedCounterArrayW(h, PDH_FMT_DOUBLE, &mut size, &mut count, None);
                if r != PDH_MORE_DATA || size == 0 {
                    return None;
                }
                // Items followed by their names, in one buffer; u64 keeps it aligned.
                let mut buf = vec![0u64; (size as usize).div_ceil(8)];
                let items = buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
                if PdhGetFormattedCounterArrayW(
                    h,
                    PDH_FMT_DOUBLE,
                    &mut size,
                    &mut count,
                    Some(items),
                ) != 0
                {
                    return None;
                }
                let items = std::slice::from_raw_parts(items, count as usize);
                Some(
                    items
                        .iter()
                        .filter(|i| i.FmtValue.CStatus == 0)
                        .map(|i| {
                            (
                                i.szName.to_string().unwrap_or_default(),
                                i.FmtValue.Anonymous.doubleValue,
                            )
                        })
                        .collect(),
                )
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
                gpu: self
                    .array(self.gpu)
                    .and_then(|v| super::busiest_gpu_engine(&v))
                    .map_or(Reading::Unavailable, Reading::Value),
                gpu_dedicated_bytes: self
                    .array(self.gpu_memory)
                    .filter(|v| !v.is_empty())
                    .map_or(Reading::Unavailable, |v| {
                        Reading::Value(v.iter().map(|(_, b)| b).sum())
                    }),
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

    #[test]
    fn gpu_use_is_the_busiest_engine_summed_over_processes() {
        let i = |pid: u32, eng: u32, ty: &str, v: f64| {
            (
                format!("pid_{pid}_luid_0x00000000_0x0000D1F6_phys_0_eng_{eng}_engtype_{ty}"),
                v,
            )
        };
        let items = [
            i(10, 0, "3D", 20.0),
            i(11, 0, "3D", 15.0),
            i(10, 4, "VideoDecode", 30.0),
            ("not a gpu instance".into(), 99.0),
        ];
        assert_eq!(busiest_gpu_engine(&items), Some(35.0));
        assert_eq!(
            busiest_gpu_engine(&[i(1, 0, "3D", 80.0), i(2, 0, "3D", 70.0)]),
            Some(100.0)
        );
        assert_eq!(busiest_gpu_engine(&[]), None);
    }

    #[test]
    #[ignore = "measures the cost of reading GPU counters"]
    fn gpu_counter_cost() {
        let mut c = pdh::Counters::open().unwrap();
        std::thread::sleep(Duration::from_millis(1100));
        let start = Instant::now();
        let mut last = PdhValues::default();
        for _ in 0..20 {
            last = c.read();
            std::thread::sleep(Duration::from_millis(250));
        }
        let per_read = (start.elapsed() - Duration::from_millis(250 * 20)) / 20;
        println!(
            "per read (all counters): {per_read:?}; gpu {:?} dedicated {:?}",
            last.gpu, last.gpu_dedicated_bytes
        );
    }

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
    }

    #[test]
    fn process_monitor_sees_this_process_using_cpu() {
        let mut m = ProcessMonitor::new();
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(600) {
            std::hint::spin_loop();
        }
        let me = std::process::id();
        let p = m.processes().into_iter().find(|p| p.pid == me).unwrap();
        assert!(p.cpu_percent > 0.0);
    }

    /// Prints a classification summary of the real machine.
    #[test]
    #[ignore = "diagnostic report"]
    fn classification_report() {
        let mut m = ProcessMonitor::new();
        let start = Instant::now();
        let mut list = m.processes();
        while list
            .iter()
            .any(|p| p.signature.status == SignatureStatus::Pending)
            && start.elapsed() < Duration::from_secs(120)
        {
            std::thread::sleep(Duration::from_millis(500));
            list = m.processes();
        }
        println!(
            "{} processes, signatures done in {:?}",
            list.len(),
            start.elapsed()
        );
        let t = Instant::now();
        m.processes();
        println!("one cached listing took {:?}", t.elapsed());
        let mut counts = std::collections::BTreeMap::new();
        for p in &list {
            *counts
                .entry(format!("{:?} / {:?}", p.class, p.signature.status))
                .or_insert(0) += 1;
        }
        counts.iter().for_each(|(k, v)| println!("{v:4}  {k}"));
        for p in list.iter().filter(|p| {
            matches!(
                p.class,
                ProcessClass::Unknown
                    | ProcessClass::PotentiallySuspicious
                    | ProcessClass::ThirdPartyService
            )
        }) {
            println!(
                "{:?}: {} ({:?}) {:?}",
                p.class, p.name, p.signature.publisher, p.class_reasons
            );
        }
    }

    #[test]
    fn io_bytes_are_converted_to_a_rate() {
        assert_eq!(per_second(3000, Duration::from_secs(3)), 1000);
        assert_eq!(per_second(500, Duration::from_millis(250)), 2000);
    }
}
