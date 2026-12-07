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

struct AppState {
    collector: Mutex<Collector>,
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
    let skip = ring.len().saturating_sub(limit);
    Ok(ring.iter().skip(skip).cloned().collect())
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
            let mut ring = VecDeque::new();
            if let Some(s) = &store {
                let now = now_ms();
                let _ = s.prune(now - RETENTION_MS);
                ring.extend(s.recent(RING_CAPACITY).unwrap_or_default());
            }
            let state: Shared = Arc::new(AppState {
                collector: Mutex::new(Collector::new()),
                ring: Mutex::new(ring),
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
        std::thread::sleep(SAMPLE_INTERVAL);
    }
}
