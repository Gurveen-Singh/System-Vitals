pub mod baseline;
pub mod classify;
pub mod collector;
pub mod drives;
pub mod engine;
pub mod eventlog;
pub mod health;
pub mod health_collect;
pub mod logging;
pub mod model;
pub mod ownership;
pub mod process_rules;
pub mod settings;
pub mod signature;
pub mod startup;
pub mod startup_collect;
pub mod storage;
pub mod storage_scan;
pub mod store;

use baseline::Baseline;
use collector::{Collector, ProcessInfo, ProcessMonitor};
use health::WindowsHealth;
use model::{HealthReport, HistoryPoint, Sample};
use settings::{RING_CAPACITY, Settings};
use signature::SignatureCache;
use startup::StartupReport;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use storage::StorageReport;
use storage_scan::Progress;
use tauri::{Emitter, Manager, Runtime};

const TOP_N: usize = 8;
/// Samples are saved this often, whatever the sampling interval, to limit disk writes.
const PERSIST_INTERVAL: Duration = Duration::from_secs(30);
/// Retention is applied and the baseline rebuilt this often.
const MAINTENANCE_INTERVAL: Duration = Duration::from_secs(3600);
/// Newer history is left out of the baseline, so a current problem is not "normal".
const BASELINE_EXCLUDE_MS: i64 = 3600 * 1000;
/// Startup items, sign-in history and event logs change rarely; reuse reports this long.
/// Durations worth a warning in the log.
const SLOW_ANALYSIS: Duration = Duration::from_secs(1);
const SLOW_SAMPLE: Duration = Duration::from_secs(2);
const STARTUP_MAX_AGE: Duration = Duration::from_secs(600);

struct AppState {
    /// Whether the window is shown (not minimized), as last reported to the page.
    window_shown: AtomicBool,
    processes: Mutex<ProcessMonitor>,
    signatures: Arc<SignatureCache>,
    /// Latest startup report and when it was collected. Held while collecting, so
    /// concurrent requests wait for one collection instead of starting another.
    startup: Mutex<Option<(Instant, StartupReport)>>,
    windows_health: Mutex<Option<(Instant, WindowsHealth)>>,
    storage: StorageJob,
    /// Samples saved by earlier runs. Shown in history charts, never diagnosed.
    earlier: Vec<Sample>,
    /// Samples collected by this run; the only input to the diagnostic engine.
    ring: Mutex<VecDeque<Sample>>,
    store: Mutex<Option<store::Store>>,
    baseline: RwLock<Arc<Baseline>>,
    settings: RwLock<Settings>,
    settings_path: PathBuf,
    /// Set when a saved settings file could not be used.
    settings_warning: Mutex<Option<String>>,
    log_file: Option<PathBuf>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingsView {
    settings: Settings,
    defaults: Settings,
    warning: Option<String>,
    log_file: Option<String>,
}

impl AppState {
    fn startup_report(&self, max_age: Duration) -> StartupReport {
        cached(&self.startup, max_age, || {
            let started = Instant::now();
            let r = startup_collect::collect(&self.signatures);
            log::info!(
                "startup report: {} items, {} sign-ins, {} unreadable sources, {} ms",
                r.items.len(),
                r.sign_ins.len(),
                r.problems.len(),
                started.elapsed().as_millis()
            );
            r
        })
    }

    fn windows_health(&self, max_age: Duration) -> WindowsHealth {
        cached(&self.windows_health, max_age, || {
            let started = Instant::now();
            let h = health_collect::collect();
            log::info!(
                "event log report: {} events, {} unreadable sources, {} ms",
                h.events.len(),
                h.problems.len(),
                started.elapsed().as_millis()
            );
            h
        })
    }

    fn settings(&self) -> Settings {
        // A poisoned lock still holds a validated value: writes only assign it whole.
        self.settings
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

type Shared = Arc<AppState>;

/// Records the window state and reports whether it differs from the last one reported.
fn window_state_changed(last: &AtomicBool, shown: bool) -> bool {
    last.swap(shown, Ordering::SeqCst) != shown
}

/// Reads the real window state from Windows and tells the page when it has changed.
/// Called on every window event and on every sampler tick, so one missed event cannot
/// leave the page polling while minimized (or paused while shown).
fn sync_window_state<R: Runtime>(
    minimized: tauri::Result<bool>,
    emitter: &impl Emitter<R>,
    state: &AppState,
) {
    let Ok(minimized) = minimized else {
        return;
    };
    if window_state_changed(&state.window_shown, !minimized) {
        log::info!("window {}", if minimized { "minimized" } else { "shown" });
        if let Err(e) = emitter.emit("window-shown", !minimized) {
            log::warn!("could not report window state: {e}");
        }
    }
}

#[tauri::command]
fn window_shown(state: tauri::State<'_, Shared>) -> bool {
    state.window_shown.load(Ordering::SeqCst)
}

/// The storage scan runs on its own thread, one at a time, and keeps the latest result.
#[derive(Default)]
struct StorageJob {
    running: AtomicBool,
    progress: Arc<Progress>,
    started: Mutex<Option<Instant>>,
    last: Mutex<Option<StorageReport>>,
}

const STORAGE_SCAN_BUDGET: Duration = Duration::from_secs(120);

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct StorageStatus {
    running: bool,
    files: u64,
    bytes: u64,
    elapsed_ms: u64,
    drives: Vec<drives::Drive>,
    last: Option<StorageReport>,
}

/// Returns the stored value if younger than `max_age`, otherwise makes a new one. The lock
/// is held while making it, so concurrent requests share one collection.
fn cached<T: Clone>(
    slot: &Mutex<Option<(Instant, T)>>,
    max_age: Duration,
    make: impl FnOnce() -> T,
) -> T {
    let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, value)) = slot.as_ref()
        && at.elapsed() < max_age
    {
        return value.clone();
    }
    let value = make();
    *slot = Some((Instant::now(), value.clone()));
    value
}

#[tauri::command]
fn current_sample(state: tauri::State<'_, Shared>) -> Result<Sample, String> {
    state
        .ring
        .lock()
        .map_err(|e| e.to_string())?
        .back()
        .cloned()
        .ok_or_else(|| "no sample collected yet".to_string())
}

#[tauri::command]
fn history(state: tauri::State<'_, Shared>, limit: usize) -> Result<Vec<HistoryPoint>, String> {
    let limit = limit.clamp(1, RING_CAPACITY);
    let ring = state.ring.lock().map_err(|e| e.to_string())?;
    Ok(last_n(&state.earlier, &ring, limit))
}

/// The newest `limit` samples of `earlier` followed by `live`.
fn last_n(earlier: &[Sample], live: &VecDeque<Sample>, limit: usize) -> Vec<HistoryPoint> {
    let skip = (earlier.len() + live.len()).saturating_sub(limit);
    earlier
        .iter()
        .chain(live)
        .skip(skip)
        .map(HistoryPoint::from)
        .collect()
}

#[tauri::command(async)]
fn startup_report(state: tauri::State<'_, Shared>, refresh: bool) -> StartupReport {
    state.startup_report(if refresh {
        Duration::ZERO
    } else {
        STARTUP_MAX_AGE
    })
}

#[tauri::command(async)]
fn windows_health(state: tauri::State<'_, Shared>, refresh: bool) -> WindowsHealth {
    state.windows_health(if refresh {
        Duration::ZERO
    } else {
        STARTUP_MAX_AGE
    })
}

#[tauri::command]
fn start_storage_scan(state: tauri::State<'_, Shared>) -> Result<(), String> {
    let job = &state.storage;
    if job.running.swap(true, Ordering::SeqCst) {
        return Err("A scan is already running".into());
    }
    job.progress.files.store(0, Ordering::Relaxed);
    job.progress.bytes.store(0, Ordering::Relaxed);
    job.progress.cancel.store(false, Ordering::Relaxed);
    *job.started.lock().map_err(|e| e.to_string())? = Some(Instant::now());
    let state = Arc::clone(&state);
    let spawned = std::thread::Builder::new()
        .name("storage-scan".into())
        .spawn(move || {
            storage_scan::background_priority();
            log::info!("storage scan started");
            let report = storage_scan::scan(
                &storage_scan::default_places(),
                &state.storage.progress,
                STORAGE_SCAN_BUDGET,
            );
            log::info!(
                "storage scan finished: {} files, {} unreadable folders, complete={}, {} ms",
                report.files_scanned,
                report.unreadable_folders,
                report.complete,
                report.finished_ms - report.started_ms
            );
            if let Ok(mut last) = state.storage.last.lock() {
                *last = Some(report);
            }
            state.storage.running.store(false, Ordering::SeqCst);
        });
    if let Err(e) = spawned {
        job.running.store(false, Ordering::SeqCst);
        return Err(e.to_string());
    }
    Ok(())
}

#[tauri::command]
fn cancel_storage_scan(state: tauri::State<'_, Shared>) {
    log::info!("storage scan cancel requested");
    state.storage.progress.cancel.store(true, Ordering::Relaxed);
}

#[tauri::command(async)]
fn storage_status(state: tauri::State<'_, Shared>) -> Result<StorageStatus, String> {
    let job = &state.storage;
    Ok(StorageStatus {
        running: job.running.load(Ordering::SeqCst),
        files: job.progress.files.load(Ordering::Relaxed),
        bytes: job.progress.bytes.load(Ordering::Relaxed),
        elapsed_ms: job
            .started
            .lock()
            .map_err(|e| e.to_string())?
            .map_or(0, |s| s.elapsed().as_millis() as u64),
        drives: drives::list(),
        last: job.last.lock().map_err(|e| e.to_string())?.clone(),
    })
}

#[tauri::command(async)]
fn analyze_now(state: tauri::State<'_, Shared>) -> Result<HealthReport, String> {
    let started = Instant::now();
    let window: Vec<Sample> = state
        .ring
        .lock()
        .map_err(|e| e.to_string())?
        .iter()
        .cloned()
        .collect();
    let baseline = state.baseline.read().map_err(|e| e.to_string())?.clone();
    let startup = state.startup_report(STARTUP_MAX_AGE);
    let health = state.windows_health(STARTUP_MAX_AGE);
    let drives = drives::list();
    let storage = state
        .storage
        .last
        .lock()
        .map_err(|e| e.to_string())?
        .clone();
    let report = engine::analyze_all(
        &window,
        &state.settings().thresholds,
        &engine::Context {
            baseline: Some(&baseline),
            startup: Some(&startup),
            windows_health: Some(&health),
            drives: Some(&drives),
            storage: storage.as_ref(),
        },
    );
    if started.elapsed() > SLOW_ANALYSIS {
        log::warn!("analysis took {} ms", started.elapsed().as_millis());
    }
    Ok(report)
}

#[tauri::command]
fn get_settings(state: tauri::State<'_, Shared>) -> Result<SettingsView, String> {
    Ok(SettingsView {
        settings: state.settings(),
        defaults: Settings::default(),
        log_file: state
            .log_file
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned()),
        warning: state
            .settings_warning
            .lock()
            .map_err(|e| e.to_string())?
            .clone(),
    })
}

#[tauri::command]
fn save_settings(state: tauri::State<'_, Shared>, settings: Settings) -> Result<(), String> {
    let mut current = state.settings.write().map_err(|e| e.to_string())?;
    settings.save(&state.settings_path)?;
    *current = settings;
    *state.settings_warning.lock().map_err(|e| e.to_string())? = None;
    Ok(())
}

#[tauri::command(async)]
fn list_processes(state: tauri::State<'_, Shared>) -> Result<Vec<ProcessInfo>, String> {
    Ok(state
        .processes
        .lock()
        .map_err(|e| e.to_string())?
        .processes())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        // WebView2 keeps reporting the page as visible while the window is minimized, so
        // the frontend is told explicitly and can stop polling.
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                return;
            }
            if let Some(state) = window.try_state::<Shared>() {
                sync_window_state(window.is_minimized(), window, &state);
            }
        })
        .setup(|app| {
            let log_file = app
                .path()
                .app_log_dir()
                .ok()
                .and_then(|d| logging::init(&d).ok());
            log::info!("System Vitals {} started", env!("CARGO_PKG_VERSION"));
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let store = store::Store::open(&dir.join("vitals.db")).ok();
            let settings_path = dir.join("settings.json");
            let (settings, warning) = Settings::load(&settings_path);
            if warning.is_some() {
                log::warn!("saved settings could not be used; defaults in effect");
            }
            let mut earlier = Vec::new();
            if let Some(s) = &store {
                prune(s, settings.retention_days);
                earlier = s.recent(RING_CAPACITY).unwrap_or_default();
            }
            let signatures = Arc::new(SignatureCache::new());
            let state: Shared = Arc::new(AppState {
                window_shown: AtomicBool::new(true),
                processes: Mutex::new(ProcessMonitor::with_signatures(signatures.clone())),
                signatures,
                startup: Mutex::default(),
                windows_health: Mutex::default(),
                storage: StorageJob::default(),
                earlier,
                ring: Mutex::new(VecDeque::new()),
                store: Mutex::new(store),
                baseline: RwLock::default(),
                settings: RwLock::new(settings),
                settings_path,
                settings_warning: Mutex::new(warning),
                log_file,
            });
            app.manage(state.clone());
            std::thread::Builder::new().name("sampler".into()).spawn({
                let handle = app.handle().clone();
                move || sampler(state, handle)
            })?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            current_sample,
            history,
            analyze_now,
            window_shown,
            startup_report,
            windows_health,
            start_storage_scan,
            cancel_storage_scan,
            storage_status,
            list_processes,
            get_settings,
            save_settings
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn prune(store: &store::Store, retention_days: u32) {
    let cutoff = now_ms() - i64::from(retention_days) * 24 * 3600 * 1000;
    if let Err(e) = store.prune(cutoff) {
        log::warn!("retention cleanup failed: {e}");
    }
}

/// Reads saved history on the sampler thread; the window never waits for it.
fn rebuild_baseline(state: &AppState) {
    let mut builder = baseline::Builder::default();
    {
        let Ok(guard) = state.store.lock() else {
            return;
        };
        let Some(store) = guard.as_ref() else { return };
        if let Err(e) = store.for_each_before(now_ms() - BASELINE_EXCLUDE_MS, |s| builder.add(s)) {
            log::warn!("baseline not rebuilt: {e}");
            return;
        }
    }
    let built = Arc::new(builder.finish());
    log::info!(
        "baseline rebuilt from {} saved samples (usable: {})",
        built.samples,
        built.cpu.is_some()
    );
    if let Ok(mut current) = state.baseline.write() {
        *current = built;
    }
}

fn sampler<R: Runtime>(state: Shared, app: tauri::AppHandle<R>) {
    rebuild_baseline(&state);
    // Owned by this thread alone: nothing else may refresh it between samples.
    let mut collector = Collector::new();
    // CPU usage is a delta, so the first reading needs a preceding interval.
    std::thread::sleep(Duration::from_secs(1));
    let mut persisted = Instant::now();
    let mut maintained = Instant::now();
    loop {
        if let Some(window) = app.get_webview_window("main") {
            sync_window_state(window.is_minimized(), &app, &state);
        }
        let sampling = Instant::now();
        let s = collector.sample(TOP_N);
        if sampling.elapsed() > SLOW_SAMPLE {
            log::warn!("sample took {} ms", sampling.elapsed().as_millis());
        }
        if let Ok(mut ring) = state.ring.lock() {
            if ring.len() == RING_CAPACITY {
                ring.pop_front();
            }
            ring.push_back(s.clone());
        }
        // Read each time so that changes apply without a restart.
        let settings = state.settings();
        if persisted.elapsed() >= PERSIST_INTERVAL
            && let Ok(g) = state.store.lock()
            && let Some(st) = g.as_ref()
        {
            persisted = Instant::now();
            if let Err(e) = st.insert(&s) {
                log::warn!("persist failed: {e}");
            }
        }
        if maintained.elapsed() >= MAINTENANCE_INTERVAL {
            maintained = Instant::now();
            if let Ok(g) = state.store.lock()
                && let Some(st) = g.as_ref()
            {
                prune(st, settings.retention_days);
            }
            rebuild_baseline(&state);
        }
        std::thread::sleep(Duration::from_secs(settings.sample_interval_secs));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::Reading;

    fn at(ts_ms: i64) -> Sample {
        let u = Reading::Unavailable;
        Sample {
            ts_ms,
            cpu_percent: 0.0,
            cpu_freq_percent: u,
            cpu_temp_c: u,
            mem_total_bytes: 1,
            mem_available_bytes: 1,
            commit_percent: u,
            hard_faults_per_sec: u,
            disk_active_percent: u,
            disk_latency_ms: u,
            disk_queue_len: u,
            system_free_percent: u,
            top_procs: vec![],
        }
    }

    #[test]
    fn window_state_is_reported_only_when_it_changes() {
        let last = AtomicBool::new(true);
        assert!(!window_state_changed(&last, true));
        assert!(window_state_changed(&last, false));
        assert!(!window_state_changed(&last, false));
        assert!(window_state_changed(&last, true));
    }

    #[test]
    fn history_joins_saved_and_live_samples_in_order() {
        let earlier = [at(1), at(2)];
        let live = VecDeque::from([at(3), at(4)]);
        let ts = |n| {
            last_n(&earlier, &live, n)
                .iter()
                .map(|s| s.ts_ms)
                .collect::<Vec<_>>()
        };
        assert_eq!(ts(3), vec![2, 3, 4]);
        assert_eq!(ts(10), vec![1, 2, 3, 4]);
    }
}
