pub mod collector;
pub mod engine;
pub mod model;
pub mod store;

use collector::{Collector, ProcessInfo};
use model::{HealthReport, Sample};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::Manager;

const SAMPLE_INTERVAL: Duration = Duration::from_secs(5);
const RING_CAPACITY: usize = 720; // 1 hour at 5 s
const RETENTION_MS: i64 = 7 * 24 * 3600 * 1000;
const TOP_N: usize = 8;
/// Persist every Nth sample (30 s) to keep background disk writes minimal.
const PERSIST_EVERY: u64 = 6;
/// Apply retention every Nth sample (hourly), so long-running sessions also clean up.
const PRUNE_EVERY: u64 = 720;

struct AppState {
    collector: Mutex<Collector>,
    /// Samples saved by earlier runs. Shown in history charts, never diagnosed.
    earlier: Vec<Sample>,
    /// Samples collected by this run; the only input to the diagnostic engine.
    ring: Mutex<VecDeque<Sample>>,
    store: Mutex<Option<store::Store>>,
}

type Shared = Arc<AppState>;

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
fn history(state: tauri::State<'_, Shared>, limit: usize) -> Result<Vec<Sample>, String> {
    let limit = limit.clamp(1, RING_CAPACITY);
    let ring = state.ring.lock().map_err(|e| e.to_string())?;
    Ok(last_n(&state.earlier, &ring, limit))
}

/// The newest `limit` samples of `earlier` followed by `live`.
fn last_n(earlier: &[Sample], live: &VecDeque<Sample>, limit: usize) -> Vec<Sample> {
    let skip = (earlier.len() + live.len()).saturating_sub(limit);
    earlier.iter().chain(live).skip(skip).cloned().collect()
}

#[tauri::command]
fn analyze_now(state: tauri::State<'_, Shared>) -> Result<HealthReport, String> {
    let window: Vec<Sample> = state
        .ring
        .lock()
        .map_err(|e| e.to_string())?
        .iter()
        .cloned()
        .collect();
    Ok(engine::analyze(&window, &engine::Thresholds::default()))
}

#[tauri::command]
fn list_processes(state: tauri::State<'_, Shared>) -> Result<Vec<ProcessInfo>, String> {
    Ok(state
        .collector
        .lock()
        .map_err(|e| e.to_string())?
        .processes())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let store = store::Store::open(&dir.join("vitals.db")).ok();
            let mut earlier = Vec::new();
            if let Some(s) = &store {
                prune(s);
                earlier = s.recent(RING_CAPACITY).unwrap_or_default();
            }
            let state: Shared = Arc::new(AppState {
                collector: Mutex::new(Collector::new()),
                earlier,
                ring: Mutex::new(VecDeque::new()),
                store: Mutex::new(store),
            });
            app.manage(state.clone());
            std::thread::Builder::new()
                .name("sampler".into())
                .spawn(move || sampler(state))?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            current_sample,
            history,
            analyze_now,
            list_processes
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

fn prune(store: &store::Store) {
    if let Err(e) = store.prune(now_ms() - RETENTION_MS) {
        log::warn!("retention cleanup failed: {e}");
    }
}

fn sampler(state: Shared) {
    let mut n: u64 = 0;
    loop {
        let s = match state.collector.lock() {
            Ok(mut c) => c.sample(TOP_N),
            Err(_) => return,
        };
        if let Ok(mut ring) = state.ring.lock() {
            if ring.len() == RING_CAPACITY {
                ring.pop_front();
            }
            ring.push_back(s.clone());
        }
        n += 1;
        if n.is_multiple_of(PERSIST_EVERY)
            && let Ok(g) = state.store.lock()
            && let Some(st) = g.as_ref()
            && let Err(e) = st.insert(&s)
        {
            log::warn!("persist failed: {e}");
        }
        if n.is_multiple_of(PRUNE_EVERY)
            && let Ok(g) = state.store.lock()
            && let Some(st) = g.as_ref()
        {
            prune(st);
        }
        std::thread::sleep(SAMPLE_INTERVAL);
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
