//! User settings: validated, persisted as JSON, and never silently replaced.
use crate::engine::Thresholds;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Samples kept in memory for analysis; bounds the analysis window for a given interval.
pub const RING_CAPACITY: usize = 720;

/// Whether the app may change the system. Changes always need approval as well.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    #[default]
    AnalyzeOnly,
    Guided,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub mode: Mode,
    pub sample_interval_secs: u64,
    pub retention_days: u32,
    pub thresholds: Thresholds,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::AnalyzeOnly,
            sample_interval_secs: 5,
            retention_days: 7,
            thresholds: Thresholds::default(),
        }
    }
}

impl Settings {
    /// All problems at once, so the user can fix them in one pass.
    pub fn validate(&self) -> Result<(), String> {
        let t = &self.thresholds;
        let ranges: [(&str, f64, f64, f64); 23] = [
            (
                "Sampling interval (s)",
                self.sample_interval_secs as f64,
                2.0,
                30.0,
            ),
            (
                "History retention (days)",
                self.retention_days as f64,
                1.0,
                30.0,
            ),
            ("Analysis window (s)", t.window_secs as f64, 60.0, 3600.0),
            ("Minimum samples", t.min_samples as f64, 6.0, 120.0),
            ("Sustained fraction", t.sustained_fraction, 0.5, 1.0),
            ("High CPU (%)", t.cpu_high_percent, 50.0, 100.0),
            (
                "Reduced clock (%)",
                t.cpu_throttle_freq_percent,
                20.0,
                100.0,
            ),
            ("Hot CPU (C)", t.cpu_hot_c, 60.0, 110.0),
            (
                "Low available memory (%)",
                t.mem_low_available_percent,
                1.0,
                50.0,
            ),
            (
                "Heavy paging (pages/s)",
                t.hard_faults_high,
                10.0,
                100_000.0,
            ),
            ("Busy disk (%)", t.disk_busy_percent, 50.0, 100.0),
            ("Slow disk latency (ms)", t.disk_latency_ms, 5.0, 2000.0),
            ("Long disk queue", t.disk_queue, 1.0, 100.0),
            ("Virtual machine memory (%)", t.vm_memory_percent, 5.0, 90.0),
            ("Single program CPU (%)", t.program_cpu_percent, 5.0, 90.0),
            ("Slow sign-in (s)", t.signin_slow_secs, 5.0, 300.0),
            (
                "Many startup programs",
                t.startup_items_many as f64,
                1.0,
                100.0,
            ),
            (
                "Repeated program crashes",
                t.app_crashes_many as f64,
                1.0,
                100.0,
            ),
            ("Reclaimable space (GB)", t.reclaimable_gb, 0.5, 1000.0),
            ("Development servers", t.dev_servers_many as f64, 1.0, 50.0),
            (
                "Large virtual disk (GB)",
                t.virtual_disk_large_gb,
                1.0,
                4000.0,
            ),
            ("Low free space (%)", t.free_space_low_percent, 1.0, 50.0),
            (
                "Memory growth (MB/min)",
                t.leak_growth_bytes_per_min / 1_048_576.0,
                1.0,
                2048.0,
            ),
        ];
        let mut problems: Vec<String> = ranges
            .iter()
            // `contains` is false for NaN, so it is rejected too.
            .filter(|(_, v, lo, hi)| !(*lo..=*hi).contains(v))
            .map(|(name, _, lo, hi)| format!("{name} must be between {lo} and {hi}"))
            .collect();

        if problems.is_empty() {
            let needed = self.sample_interval_secs * t.min_samples as u64;
            let held = self.sample_interval_secs * RING_CAPACITY as u64;
            if t.window_secs < needed {
                problems.push(format!(
                    "Analysis window must be at least {needed} s to hold the minimum samples at this interval"
                ));
            }
            if t.window_secs > held {
                problems.push(format!(
                    "Analysis window cannot exceed {held} s at this sampling interval"
                ));
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("; "))
        }
    }

    /// Loads settings. A missing file means defaults; an unreadable or invalid one also
    /// yields defaults, with a warning, and is left untouched on disk.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Self::default(), None),
            Err(e) => return Self::fallback(format!("could not be read: {e}")),
        };
        match serde_json::from_str::<Self>(&text) {
            Ok(s) => match s.validate() {
                Ok(()) => (s, None),
                Err(e) => Self::fallback(format!("has invalid values: {e}")),
            },
            Err(e) => Self::fallback(format!("is not valid: {e}")),
        }
    }

    fn fallback(why: String) -> (Self, Option<String>) {
        (
            Self::default(),
            Some(format!("Saved settings file {why}. Defaults are in use.")),
        )
    }

    /// Validates, then writes through a temporary file so a crash cannot truncate settings.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)
            .and_then(|()| std::fs::rename(&tmp, path))
            .map_err(|e| format!("Could not save settings: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("sv-settings-{}-{name}.json", std::process::id()))
    }

    #[test]
    fn defaults_are_valid() {
        Settings::default().validate().unwrap();
    }

    #[test]
    fn out_of_range_and_inconsistent_values_are_rejected() {
        let mut s = Settings::default();
        s.thresholds.cpu_high_percent = 10.0;
        s.thresholds.disk_queue = f64::NAN;
        let e = s.validate().unwrap_err();
        assert!(
            e.contains("High CPU") && e.contains("Long disk queue"),
            "{e}"
        );

        // 12 samples at 30 s need a 360 s window.
        let mut s = Settings {
            sample_interval_secs: 30,
            ..Settings::default()
        };
        assert!(s.validate().unwrap_err().contains("at least 360"));
        s.thresholds.window_secs = 360;
        s.validate().unwrap();

        // 720 samples at 2 s hold only 1440 s.
        let mut s = Settings {
            sample_interval_secs: 2,
            ..Settings::default()
        };
        s.thresholds.window_secs = 3600;
        assert!(s.validate().unwrap_err().contains("cannot exceed 1440"));
    }

    #[test]
    fn saves_and_loads_and_refuses_invalid_saves() {
        let path = temp("roundtrip");
        let mut s = Settings::default();
        s.thresholds.cpu_high_percent = 70.0;
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), (s.clone(), None));

        s.retention_days = 0;
        assert!(s.save(&path).is_err());
        assert_eq!(Settings::load(&path).0.retention_days, 7);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn analyze_only_is_the_default_even_for_old_settings_files() {
        assert_eq!(Settings::default().mode, Mode::AnalyzeOnly);
        let path = temp("mode");
        std::fs::write(&path, r#"{"sampleIntervalSecs":5}"#).unwrap();
        assert_eq!(Settings::load(&path).0.mode, Mode::AnalyzeOnly);
        std::fs::write(&path, r#"{"mode":"automatic"}"#).unwrap();
        let (s, warning) = Settings::load(&path);
        assert_eq!(s.mode, Mode::AnalyzeOnly);
        assert!(warning.is_some());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn partial_file_keeps_other_defaults() {
        let path = temp("partial");
        std::fs::write(&path, r#"{"thresholds":{"cpuHighPercent":60}}"#).unwrap();
        let (s, warning) = Settings::load(&path);
        assert_eq!(warning, None);
        assert_eq!(s.thresholds.cpu_high_percent, 60.0);
        assert_eq!(s.thresholds.window_secs, 300);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn corrupt_file_warns_and_is_not_overwritten() {
        let path = temp("corrupt");
        std::fs::write(&path, "{nope").unwrap();
        let (s, warning) = Settings::load(&path);
        assert_eq!(s, Settings::default());
        assert!(warning.is_some());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{nope");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn missing_file_is_silent_defaults() {
        assert_eq!(Settings::load(&temp("absent")), (Settings::default(), None));
    }
}
