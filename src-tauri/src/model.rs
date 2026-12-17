//! Normalized shared data contracts. These serialize to the frontend (camelCase).
use serde::{Deserialize, Serialize};

/// A measurement that may be unavailable. Never fabricate unsupported sensors.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(tag = "state", content = "value", rename_all = "camelCase")]
pub enum Reading {
    Value(f64),
    Unsupported,
    Unavailable,
}

impl Reading {
    /// For samples saved before a reading existed.
    pub fn unavailable() -> Self {
        Reading::Unavailable
    }

    pub fn value(&self) -> Option<f64> {
        match self {
            Reading::Value(v) => Some(*v),
            _ => None,
        }
    }
}

/// One normalized point-in-time sample of system-wide metrics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    pub ts_ms: i64,
    pub cpu_percent: f64,
    /// Current / max clock as percent (100 = nominal). Unsupported if not exposed.
    pub cpu_freq_percent: Reading,
    pub cpu_temp_c: Reading,
    pub mem_total_bytes: u64,
    pub mem_available_bytes: u64,
    pub commit_percent: Reading,
    /// Hard page faults (pages input) per second.
    pub hard_faults_per_sec: Reading,
    pub disk_active_percent: Reading,
    pub disk_latency_ms: Reading,
    pub disk_queue_len: Reading,
    pub system_free_percent: Reading,
    /// Busiest GPU engine, percent (as Task Manager shows it).
    #[serde(default = "Reading::unavailable")]
    pub gpu_percent: Reading,
    /// Dedicated GPU memory in use, all adapters.
    #[serde(default = "Reading::unavailable")]
    pub gpu_dedicated_bytes: Reading,
    pub top_procs: Vec<ProcSample>,
    /// Power source, plan and mode. `None` when unreadable, and in samples saved before it
    /// was collected.
    #[serde(default)]
    pub power: Option<crate::power::PowerState>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ProcSample {
    pub pid: u32,
    pub name: String,
    pub cpu_percent: f64,
    pub mem_bytes: u64,
}

/// The few values the history chart draws; full samples are far larger.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct HistoryPoint {
    pub ts_ms: i64,
    pub cpu_percent: f64,
    pub mem_used_percent: f64,
}

impl From<&Sample> for HistoryPoint {
    fn from(s: &Sample) -> Self {
        Self {
            ts_ms: s.ts_ms,
            cpu_percent: s.cpu_percent,
            mem_used_percent: 100.0 - s.mem_available_percent(),
        }
    }
}

impl Sample {
    pub fn mem_available_percent(&self) -> f64 {
        if self.mem_total_bytes == 0 {
            return 100.0;
        }
        self.mem_available_bytes as f64 * 100.0 / self.mem_total_bytes as f64
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    Informational,
    Low,
    Moderate,
    High,
    Critical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum Category {
    Cpu,
    Memory,
    Storage,
    Thermal,
    Startup,
    Background,
    Stability,
    Drivers,
    Power,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum FixClass {
    Safe,
    Moderate,
    Advanced,
    Hardware,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Fix {
    pub class: FixClass,
    pub summary: String,
    pub risk: String,
    pub requires_admin: bool,
    pub requires_restart: bool,
    pub reversible: bool,
    /// Whether an automated handler exists. None exist in the analyze-only slice.
    pub automated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub id: String,
    pub category: Category,
    pub title: String,
    pub description: String,
    pub evidence: Vec<String>,
    pub hypothesis: String,
    pub alternatives: Vec<String>,
    /// 0.0..=1.0
    pub confidence: f64,
    pub severity: Severity,
    pub affected_processes: Vec<String>,
    pub fixes: Vec<Fix>,
    pub estimated_impact: String,
    pub verification: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct CategoryScore {
    pub category: Category,
    /// None when no data was available; excluded from the overall score.
    pub score: Option<f64>,
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct HealthReport {
    pub overall: Option<f64>,
    pub categories: Vec<CategoryScore>,
    pub findings: Vec<Finding>,
    pub samples_analyzed: usize,
    pub window_secs: i64,
    /// Saved samples behind the baseline comparison; 0 when there is none yet.
    pub baseline_samples: usize,
    /// Startup or event-log checks are still being collected; their findings are missing.
    pub checks_pending: bool,
}
