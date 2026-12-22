pub mod admin;
pub mod assistant;
pub mod baseline;
pub mod callwatch;
pub mod classify;
pub mod collector;
mod com;
pub mod devenv;
pub mod devenv_collect;
pub mod docker;
pub mod drives;
pub mod engine;
pub mod eventlog;
pub mod health;
pub mod health_collect;
pub mod logging;
pub mod model;
pub mod ownership;
pub mod power;
pub mod power_collect;
pub mod process_rules;
pub mod remediation;
pub mod report_cache;
pub mod settings;
pub mod signature;
pub mod startup;
pub mod startup_collect;
pub mod storage;
pub mod storage_scan;
pub mod store;
pub mod trend;
pub mod winreg;

use baseline::Baseline;
use collector::{Collector, ProcessInfo, ProcessMonitor};
use devenv::DevReport;
use health::WindowsHealth;
use model::{HealthReport, HistoryPoint, Sample};
use remediation::{
    CachePreview, Engine, Operation, OperationItem, Preview, StartupChange, StartupPreview,
};
use report_cache::ReportCache;
use settings::{RING_CAPACITY, Settings};
use signature::SignatureCache;
use startup::{StartupReport, StartupSource};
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
const REPORT_MAX_AGE: Duration = Duration::from_secs(600);
/// Development processes come and go; the developer report is refreshed more often.
const DEV_MAX_AGE: Duration = Duration::from_secs(120);

struct AppState {
    /// Whether the window is shown (not minimized), as last reported to the page.
    window_shown: AtomicBool,
    /// Notices page calls made while minimized.
    calls: callwatch::CallWatch,
    /// A failed window-state read has been logged (logged once to keep the log small).
    window_read_failed: AtomicBool,
    processes: Mutex<ProcessMonitor>,
    signatures: Arc<SignatureCache>,
    /// Latest startup report and when it was collected. Held while collecting, so
    /// concurrent requests wait for one collection instead of starting another.
    startup: ReportCache<StartupReport>,
    windows_health: ReportCache<WindowsHealth>,
    dev: ReportCache<DevReport>,
    storage: StorageJob,
    /// Samples saved by earlier runs. Shown in history charts, never diagnosed.
    earlier: RwLock<Vec<Sample>>,
    /// Samples collected by this run; the only input to the diagnostic engine.
    ring: Mutex<VecDeque<Sample>>,
    store: Mutex<Option<store::Store>>,
    baseline: RwLock<Arc<Baseline>>,
    /// The assistant summary last shown to the owner; questions may only be about it.
    brief: Mutex<Option<assistant::Brief>>,
    /// Start-up timing, read through the administrator helper when the owner asks.
    boot_timing: Mutex<Option<admin::BootTiming>>,
    /// Battery capacity figures, read by the sampler at start and hourly.
    battery: RwLock<Option<power::BatteryHealth>>,
    settings: RwLock<Settings>,
    settings_path: PathBuf,
    /// Set when a saved settings file could not be used.
    settings_warning: Mutex<Option<String>>,
    log_file: Option<PathBuf>,
    /// The clean-up engine, or why it could not be opened.
    remediation: Result<Engine, String>,
}

#[derive(serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
struct SettingsView {
    settings: Settings,
    defaults: Settings,
    warning: Option<String>,
    log_file: Option<String>,
}

impl AppState {
    fn collect_startup(&self) -> StartupReport {
        {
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
        }
    }

    fn collect_dev(&self) -> DevReport {
        let started = Instant::now();
        let r = devenv_collect::collect();
        log::info!(
            "developer report: docker {:?}, {} WSL distributions, {} processes, {} ms",
            r.docker.state,
            r.wsl.distros.len(),
            r.processes.len(),
            started.elapsed().as_millis()
        );
        r
    }

    fn collect_windows_health(&self) -> WindowsHealth {
        {
            let started = Instant::now();
            let h = health_collect::collect();
            log::info!(
                "event log report: {} events, {} unreadable sources, {} ms",
                h.events.len(),
                h.problems.len(),
                started.elapsed().as_millis()
            );
            h
        }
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

/// Whether the window counts as shown. An unreadable state (possible while the window is
/// being created) counts as shown: a wrong "shown" costs some polling, a wrong "minimized"
/// freezes the display.
fn shown_from(minimized: &tauri::Result<bool>) -> bool {
    !matches!(minimized, Ok(true))
}

/// Reads the real window state from Windows and tells the page when it has changed.
/// Called on every window event, every sampler tick and on request from the page, so one
/// missed or wrong reading cannot persist.
fn sync_window_state<R: Runtime>(
    minimized: tauri::Result<bool>,
    emitter: &impl Emitter<R>,
    state: &AppState,
    source: &str,
) -> bool {
    if let Err(e) = &minimized
        && !state.window_read_failed.swap(true, Ordering::SeqCst)
    {
        log::warn!("window state not readable ({source}), treating as shown: {e}");
    }
    let shown = shown_from(&minimized);
    let minimized = !shown;
    if window_state_changed(&state.window_shown, shown) {
        state.calls.window_changed(Instant::now());
        log::info!(
            "window {} ({source})",
            if minimized { "minimized" } else { "shown" }
        );
        if let Err(e) = emitter.emit("window-shown", shown) {
            log::warn!("could not report window state: {e}");
        }
    }
    shown
}

/// Re-reads the window state now; the page calls this at load and on user input.
#[tauri::command]
fn sync_window(window: tauri::Window, state: tauri::State<'_, Shared>) -> bool {
    sync_window_state(window.is_minimized(), &window, &state, "page request")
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
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
struct StorageStatus {
    running: bool,
    files: u64,
    bytes: u64,
    elapsed_ms: u64,
    drives: Vec<drives::Drive>,
    last: Option<StorageReport>,
}

/// Collects one report and stores it.
type Collect = fn(&AppState);

/// Refreshes the startup and event-log reports that are missing or older than
/// `REPORT_MAX_AGE`, in parallel, on background threads. Nothing waits for it.
fn refresh_reports_in_background(state: &Shared) {
    let jobs: [(&str, bool, Collect); 3] = [
        (
            "startup-report",
            state.startup.needs_refresh(REPORT_MAX_AGE),
            |s| {
                s.startup.refresh(|| s.collect_startup());
            },
        ),
        (
            "event-log-report",
            state.windows_health.needs_refresh(REPORT_MAX_AGE),
            |s| {
                s.windows_health.refresh(|| s.collect_windows_health());
            },
        ),
        (
            "developer-report",
            state.dev.needs_refresh(DEV_MAX_AGE),
            |s| {
                s.dev.refresh(|| s.collect_dev());
            },
        ),
    ];
    for (name, needed, job) in jobs {
        if !needed {
            continue;
        }
        let state = Arc::clone(state);
        if let Err(e) = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || job(&state))
        {
            log::warn!("could not start {name} collection: {e}");
        }
    }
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
    let earlier = state.earlier.read().map_err(|e| e.to_string())?;
    Ok(last_n(&earlier, &ring, limit))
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
    if refresh {
        return state.startup.collect_now(|| state.collect_startup());
    }
    let report = state.startup.get_or_collect(|| state.collect_startup());
    refresh_reports_in_background(&state);
    report
}

#[tauri::command(async)]
fn windows_health(state: tauri::State<'_, Shared>, refresh: bool) -> WindowsHealth {
    if refresh {
        return state
            .windows_health
            .collect_now(|| state.collect_windows_health());
    }
    let report = state
        .windows_health
        .get_or_collect(|| state.collect_windows_health());
    refresh_reports_in_background(&state);
    report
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
fn dev_report(state: tauri::State<'_, Shared>, refresh: bool) -> DevReport {
    if refresh {
        return state.dev.collect_now(|| state.collect_dev());
    }
    let report = state.dev.get_or_collect(|| state.collect_dev());
    refresh_reports_in_background(&state);
    report
}

/// The record and holding folder live in local app data: the same drive as the temp folder,
/// so moving a file there is a rename.
fn open_remediation(data_dir: tauri::Result<PathBuf>) -> Result<Engine, String> {
    let dir = data_dir.map_err(|e| e.to_string())?;
    Engine::open(&dir, remediation::known_temp_dir()?)
}

impl AppState {
    fn engine(&self) -> Result<&Engine, String> {
        self.remediation.as_ref().map_err(Clone::clone)
    }
}

// Clean-up commands run off the UI thread. The interface never sends file paths: only the
// ID of a list it was shown, or the number of a recorded clean-up.

#[tauri::command(async)]
fn preview_cleanup(state: tauri::State<'_, Shared>) -> Result<Preview, String> {
    state
        .engine()?
        .preview(now_ms(), &remediation::running_executables())
}

#[tauri::command(async)]
fn execute_cleanup(
    state: tauri::State<'_, Shared>,
    preview_id: String,
) -> Result<Operation, String> {
    let engine = state.engine()?;
    engine.progress.cancel.store(false, Ordering::Relaxed);
    engine.execute(&preview_id, now_ms(), state.settings().mode)
}

/// Lists browser and package caches with their size. Changes nothing.
#[tauri::command(async)]
fn preview_caches(state: tauri::State<'_, Shared>) -> Result<CachePreview, String> {
    let local = remediation::known_local_app_data()?;
    state.engine()?.preview_caches(
        now_ms(),
        remediation::caches::locations(&local),
        &remediation::caches::running_processes(),
    )
}

/// Moves the files of the selected caches of a reviewed list. The page sends only the list's
/// ID and the IDs of caches it was shown.
#[tauri::command(async)]
fn execute_caches(
    state: tauri::State<'_, Shared>,
    preview_id: String,
    selected: Vec<String>,
) -> Result<Operation, String> {
    let engine = state.engine()?;
    engine.progress.cancel.store(false, Ordering::Relaxed);
    engine.execute_caches(
        &preview_id,
        &selected,
        now_ms(),
        state.settings().mode,
        &remediation::caches::running_processes(),
    )
}

#[derive(serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
struct CleanupProgress {
    done: usize,
    total: usize,
}

#[tauri::command]
fn cleanup_progress(state: tauri::State<'_, Shared>) -> Result<CleanupProgress, String> {
    let p = &state.engine()?.progress;
    Ok(CleanupProgress {
        done: p.done.load(Ordering::Relaxed),
        total: p.total.load(Ordering::Relaxed),
    })
}

#[tauri::command]
fn cancel_cleanup(state: tauri::State<'_, Shared>) -> Result<(), String> {
    state
        .engine()?
        .progress
        .cancel
        .store(true, Ordering::Relaxed);
    Ok(())
}

#[tauri::command(async)]
fn list_cleanups(state: tauri::State<'_, Shared>) -> Result<Vec<Operation>, String> {
    state.engine()?.operations()
}

#[tauri::command(async)]
fn cleanup_items(
    state: tauri::State<'_, Shared>,
    operation: i64,
) -> Result<Vec<OperationItem>, String> {
    state.engine()?.items(operation)
}

#[tauri::command(async)]
fn restore_cleanup(state: tauri::State<'_, Shared>, operation: i64) -> Result<Operation, String> {
    state.engine()?.restore(operation)
}

#[tauri::command(async)]
fn delete_held_files(
    state: tauri::State<'_, Shared>,
    operation: i64,
    approved_files: u64,
) -> Result<Operation, String> {
    state
        .engine()?
        .delete_held(operation, approved_files, state.settings().mode)
}

// Startup programs: the interface names the item it was shown (source and name); the backend
// reads it again and refuses the change if it no longer matches what was reviewed.

#[tauri::command(async)]
fn preview_startup_change(
    state: tauri::State<'_, Shared>,
    source: StartupSource,
    name: String,
) -> Result<StartupPreview, String> {
    state.engine()?.startup.preview(source, &name)
}

#[tauri::command(async)]
fn turn_off_startup_item(
    state: tauri::State<'_, Shared>,
    source: StartupSource,
    name: String,
    fingerprint: String,
) -> Result<StartupChange, String> {
    let changes = &state.engine()?.startup;
    // Measured now, so the next sign-in can be compared with it.
    let before = state
        .startup
        .peek()
        .map(|r| startup_before(&r, source, &name));
    let change = changes.turn_off(source, &name, &fingerprint, now_ms(), state.settings().mode)?;
    let Some(before) = before else {
        return Ok(change);
    };
    if let Err(e) = changes.record_before(change.id, &before) {
        log::warn!("measurements for a startup change were not saved: {e}");
        return Ok(change);
    }
    Ok(StartupChange {
        before: Some(before),
        ..change
    })
}

/// The program's cost and the typical sign-in time, from the latest startup report.
fn startup_before(
    r: &StartupReport,
    source: StartupSource,
    name: &str,
) -> remediation::StartupBefore {
    let run = r
        .items
        .iter()
        .find(|i| i.source == source && i.name.eq_ignore_ascii_case(name))
        .and_then(|i| i.running);
    let mut measured: Vec<i64> = r
        .sign_ins
        .iter()
        .filter_map(|s| s.startup_after_ms)
        .take(5)
        .collect();
    measured.sort_unstable();
    remediation::StartupBefore {
        running: run.is_some(),
        mem_bytes: run.and_then(|r| r.mem_bytes),
        avg_cpu_percent: run.and_then(|r| r.avg_cpu_percent),
        sign_in_ms: (!measured.is_empty()).then(|| measured[measured.len() / 2]),
    }
}

#[tauri::command(async)]
fn list_startup_changes(state: tauri::State<'_, Shared>) -> Result<Vec<StartupChange>, String> {
    state.engine()?.startup.list()
}

#[tauri::command(async)]
fn turn_on_startup_item(state: tauri::State<'_, Shared>, id: i64) -> Result<StartupChange, String> {
    state.engine()?.startup.turn_on(id)
}

/// Longest range the History page can ask for; retention may keep less.
const TREND_MAX_HOURS: u32 = 24 * 31;
const TREND_POINTS: usize = 240;

/// Saved samples of the last `hours`, condensed to at most 240 points.
#[tauri::command(async)]
fn trend(state: tauri::State<'_, Shared>, hours: u32) -> Result<Vec<trend::TrendPoint>, String> {
    let hours = hours.clamp(1, TREND_MAX_HOURS);
    let to = now_ms() + 1;
    let from = to - i64::from(hours) * 3_600_000;
    let mut t = trend::Trend::new(from, to, TREND_POINTS);
    let started = Instant::now();
    {
        let guard = state.store.lock().map_err(|e| e.to_string())?;
        let store = guard
            .as_ref()
            .ok_or("History is not available (the database could not be opened).")?;
        store
            .for_each_between(from, to, |s| t.add(s))
            .map_err(|e| e.to_string())?;
    }
    if started.elapsed() > SLOW_ANALYSIS {
        log::warn!(
            "history of {hours} h took {} ms",
            started.elapsed().as_millis()
        );
    }
    Ok(t.finish())
}

/// Number of saved samples, for the Settings page.
#[tauri::command(async)]
fn saved_sample_count(state: tauri::State<'_, Shared>) -> Result<i64, String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    let store = guard.as_ref().ok_or("History is not available.")?;
    store.count().map_err(|e| e.to_string())
}

/// Deletes all saved samples, after the owner confirmed the number shown. Samples still in
/// memory for the live diagnosis are kept and saved again from now on.
#[tauri::command(async)]
fn clear_history(state: tauri::State<'_, Shared>, approved_samples: i64) -> Result<usize, String> {
    let removed = {
        let guard = state.store.lock().map_err(|e| e.to_string())?;
        let store = guard.as_ref().ok_or("History is not available.")?;
        let count = store.count().map_err(|e| e.to_string())?;
        if count != approved_samples {
            return Err(format!(
                "The number of saved samples changed ({count} now). Nothing was deleted; review it again."
            ));
        }
        store.clear().map_err(|e| e.to_string())?
    };
    if let Ok(mut earlier) = state.earlier.write() {
        earlier.clear();
    }
    rebuild_baseline(&state);
    log::info!("saved history cleared ({removed} samples)");
    Ok(removed)
}

// --- Assistant (docs/assistant-plan.md). It explains; it never acts. -------------------------

/// What the assistant would see: built now, shown to the owner in full, kept for questions.
#[tauri::command(async)]
fn assistant_brief(
    state: tauri::State<'_, Shared>,
    include_programs: bool,
) -> Result<assistant::Brief, String> {
    let report = analyze_now(state.clone())?;
    let hw = hardware_summary(&state);
    let text = assistant::brief_text(
        &report,
        &hw,
        include_programs,
        std::env::var("USERNAME").ok().as_deref(),
        std::env::var("COMPUTERNAME").ok().as_deref(),
    );
    let brief = assistant::Brief {
        id: format!("{:x}", now_ms()),
        text,
    };
    *state.brief.lock().map_err(|e| e.to_string())? = Some(brief.clone());
    Ok(brief)
}

fn hardware_summary(state: &AppState) -> assistant::Hardware {
    use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};
    let sys = System::new_with_specifics(
        RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::nothing())
            .with_memory(MemoryRefreshKind::nothing().with_ram()),
    );
    let drives = drives::list()
        .iter()
        .filter(|d| !d.removable)
        .map(|d| {
            let media = match d.media {
                drives::Media::Ssd => "SSD",
                drives::Media::Hdd => "hard disk",
                drives::Media::Unknown => "unknown type",
            };
            let bus = d
                .bus
                .as_deref()
                .map(|b| format!(" ({b})"))
                .unwrap_or_default();
            format!(
                "{} {media}{bus}, {:.0} of {:.0} GB free",
                d.mount.trim_end_matches('\\'),
                d.free_bytes as f64 / 1e9,
                d.total_bytes as f64 / 1e9
            )
        })
        .collect();
    let power = state
        .ring
        .lock()
        .ok()
        .and_then(|r| r.back().and_then(|s| s.power))
        .map(|p| {
            let mut v = vec![match p.on_battery {
                Some(true) => "on battery".to_string(),
                Some(false) => "plugged in".to_string(),
                None => "power source unknown".to_string(),
            }];
            v.push(format!("plan {:?}", p.plan));
            v.push(format!("power mode {:?}", p.mode));
            if p.battery_saver {
                v.push("battery saver on".into());
            }
            v.join(", ")
        });
    assistant::Hardware {
        cpu: sys
            .cpus()
            .first()
            .map(|c| c.brand().trim().to_string())
            .filter(|b| !b.is_empty()),
        memory_bytes: sys.total_memory(),
        windows: System::long_os_version(),
        drives,
        power,
    }
}

/// Asks the chosen model about the summary the owner was shown (`brief_id`).
#[tauri::command(async)]
fn assistant_ask(
    state: tauri::State<'_, Shared>,
    provider: assistant::Provider,
    model: String,
    brief_id: String,
    history: Vec<assistant::Turn>,
    question: String,
) -> Result<assistant::Reply, String> {
    let brief = state
        .brief
        .lock()
        .map_err(|e| e.to_string())?
        .clone()
        .filter(|b| b.id == brief_id)
        .ok_or("The summary changed. Review it again before asking.")?;
    let question = question.trim();
    if question.is_empty() || question.len() > 4000 || history.len() > 40 {
        return Err("Ask a question of up to 4,000 characters.".into());
    }
    if model.is_empty() || model.len() > 200 {
        return Err("Choose a model first.".into());
    }
    assistant::ask(provider, &model, &brief.text, &history, question)
}

#[tauri::command(async)]
fn assistant_models(provider: assistant::Provider) -> Result<Vec<assistant::ModelInfo>, String> {
    assistant::models(provider)
}

#[derive(serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
struct AssistantKeys {
    anthropic: bool,
    open_ai: bool,
}

/// Whether a key is saved for each provider; the keys themselves never reach the page.
#[tauri::command(async)]
fn assistant_keys() -> AssistantKeys {
    AssistantKeys {
        anthropic: assistant::has_key(assistant::Provider::Anthropic),
        open_ai: assistant::has_key(assistant::Provider::OpenAi),
    }
}

#[tauri::command(async)]
fn assistant_save_key(provider: assistant::Provider, key: String) -> Result<(), String> {
    assistant::save_key(provider, &key)
}

#[tauri::command(async)]
fn assistant_forget_key(provider: assistant::Provider) -> Result<(), String> {
    assistant::forget_key(provider)
}

/// Whether the administrator helper is installed, and how far it can be trusted.
#[tauri::command(async)]
fn admin_status() -> admin::HelperStatus {
    #[cfg(windows)]
    {
        admin::helper_status()
    }
    #[cfg(not(windows))]
    admin::HelperStatus {
        available: false,
        protected_location: false,
        signed: false,
        problem: Some("only on Windows".into()),
    }
}

/// Reads start-up timing through the administrator helper (one Windows prompt). Read-only.
#[tauri::command(async)]
fn read_boot_timing(state: tauri::State<'_, Shared>) -> Result<admin::BootTiming, String> {
    #[cfg(windows)]
    {
        let answer = admin::run(&admin::Request::BootTiming).map_err(|e| e.to_string())?;
        let timing = answer
            .boot
            .filter(|_| answer.ok)
            .ok_or_else(|| answer.message.clone())?;
        if let Ok(mut b) = state.boot_timing.lock() {
            *b = Some(timing.clone());
        }
        Ok(timing)
    }
    #[cfg(not(windows))]
    {
        let _ = state;
        Err("only on Windows".into())
    }
}

/// The start-up timing read last, if any (kept until the app closes).
#[tauri::command]
fn boot_timing(state: tauri::State<'_, Shared>) -> Option<admin::BootTiming> {
    state.boot_timing.lock().ok().and_then(|b| b.clone())
}

#[tauri::command]
fn battery_health(state: tauri::State<'_, Shared>) -> Option<power::BatteryHealth> {
    state.battery.read().ok().and_then(|b| *b)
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
    // Never wait for slow reports: use what is ready, refresh the rest in the background.
    let startup = state.startup.peek();
    let health = state.windows_health.peek();
    let dev = state.dev.peek();
    let battery = state.battery.read().ok().and_then(|b| *b);
    refresh_reports_in_background(&state);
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
            startup: startup.as_ref(),
            windows_health: health.as_ref(),
            dev: dev.as_ref(),
            drives: Some(&drives),
            storage: storage.as_ref(),
            battery: battery.as_ref(),
        },
    );
    let mut report = report;
    report.checks_pending = startup.is_none() || health.is_none();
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

/// Wraps the command handler so every call from the page is noticed (see `callwatch`).
fn watched<R: Runtime>(
    handler: impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static,
) -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    move |invoke| {
        // Only the command name is looked at.
        if let Some(state) = invoke.message.webview_ref().try_state::<Shared>()
            && let Some(note) = state.calls.note(
                invoke.message.command(),
                state.window_shown.load(Ordering::SeqCst),
                Instant::now(),
            )
        {
            log::warn!("{note}");
        }
        handler(invoke)
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // WebView2 keeps reporting the page as visible while the window is minimized, so
        // the frontend is told explicitly and can stop polling.
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                return;
            }
            if let Some(state) = window.try_state::<Shared>() {
                sync_window_state(window.is_minimized(), window, &state, "window event");
            }
        })
        .setup(|app| {
            com::keep_apartment_alive();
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
                calls: callwatch::CallWatch::default(),
                window_read_failed: AtomicBool::new(false),
                processes: Mutex::new(ProcessMonitor::with_signatures(signatures.clone())),
                signatures,
                startup: ReportCache::default(),
                windows_health: ReportCache::default(),
                dev: ReportCache::default(),
                storage: StorageJob::default(),
                earlier: RwLock::new(earlier),
                ring: Mutex::new(VecDeque::new()),
                store: Mutex::new(store),
                baseline: RwLock::default(),
                battery: RwLock::default(),
                boot_timing: Mutex::default(),
                brief: Mutex::default(),
                settings: RwLock::new(settings),
                settings_path,
                settings_warning: Mutex::new(warning),
                log_file,
                remediation: open_remediation(app.path().app_local_data_dir()).inspect(|e| {
                    // Switches for all users are written by the administrator helper.
                    e.startup.set_machine_writer(Box::new(admin::HelperWriter));
                }),
            });
            app.manage(state.clone());
            // Start the slow reports now, so they are usually ready by the first analysis.
            refresh_reports_in_background(&state);
            std::thread::Builder::new().name("sampler".into()).spawn({
                let handle = app.handle().clone();
                move || sampler(state, handle)
            })?;
            Ok(())
        })
        .invoke_handler(watched(tauri::generate_handler![
            current_sample,
            history,
            analyze_now,
            battery_health,
            admin_status,
            assistant_brief,
            assistant_ask,
            assistant_models,
            assistant_keys,
            assistant_save_key,
            assistant_forget_key,
            read_boot_timing,
            boot_timing,
            trend,
            saved_sample_count,
            clear_history,
            sync_window,
            startup_report,
            windows_health,
            dev_report,
            preview_cleanup,
            execute_cleanup,
            preview_caches,
            execute_caches,
            cleanup_progress,
            cancel_cleanup,
            list_cleanups,
            cleanup_items,
            restore_cleanup,
            delete_held_files,
            preview_startup_change,
            turn_off_startup_item,
            list_startup_changes,
            turn_on_startup_item,
            start_storage_scan,
            cancel_storage_scan,
            storage_status,
            list_processes,
            get_settings,
            save_settings
        ]))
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

/// Battery capacity changes over months; reading it hourly is plenty.
fn read_battery(state: &AppState) {
    let b = power_collect::battery_health();
    if let Ok(mut current) = state.battery.write() {
        *current = b;
    }
}

fn sampler<R: Runtime>(state: Shared, app: tauri::AppHandle<R>) {
    rebuild_baseline(&state);
    read_battery(&state);
    // Owned by this thread alone: nothing else may refresh it between samples.
    let mut collector = Collector::new();
    // CPU usage is a delta, so the first reading needs a preceding interval.
    std::thread::sleep(Duration::from_secs(1));
    let mut persisted = Instant::now();
    let mut maintained = Instant::now();
    loop {
        if let Some(window) = app.get_webview_window("main") {
            sync_window_state(window.is_minimized(), &app, &state, "sampler");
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
            read_battery(&state);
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
            power: None,
            gpu_percent: Reading::Unavailable,
            gpu_dedicated_bytes: Reading::Unavailable,
        }
    }

    #[test]
    fn an_unreadable_window_state_counts_as_shown() {
        assert!(shown_from(&Ok(false)));
        assert!(!shown_from(&Ok(true)));
        assert!(shown_from(&Err(tauri::Error::FailedToReceiveMessage)));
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
