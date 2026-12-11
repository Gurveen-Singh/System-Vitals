//! Local log file: one JSON object per line, rotated by size. Nothing leaves the computer.
//!
//! Privacy: log messages must not contain personal data such as file paths, user or machine
//! names, window titles or event text. Log counts, durations and states instead.
use log::{Level, LevelFilter, Log, Metadata, Record};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const FILE_NAME: &str = "system-vitals.log";
const MAX_BYTES: u64 = 1024 * 1024;
/// Rotated files kept besides the current one (system-vitals.log.1 … .3).
const KEEP: usize = 3;
/// This crate's target prefix; other crates log only warnings and errors.
const OWN_TARGET: &str = "system_vitals";

pub struct FileLogger {
    path: PathBuf,
    max_bytes: u64,
    keep: usize,
    file: Mutex<Option<(File, u64)>>,
}

impl FileLogger {
    pub fn new(path: PathBuf, max_bytes: u64, keep: usize) -> Self {
        Self {
            path,
            max_bytes,
            keep,
            file: Mutex::new(None),
        }
    }

    fn rotated(&self, n: usize) -> PathBuf {
        let mut name = self.path.as_os_str().to_owned();
        name.push(format!(".{n}"));
        PathBuf::from(name)
    }

    fn rotate(&self) {
        let _ = std::fs::remove_file(self.rotated(self.keep));
        for n in (1..self.keep).rev() {
            let _ = std::fs::rename(self.rotated(n), self.rotated(n + 1));
        }
        let _ = std::fs::rename(&self.path, self.rotated(1));
    }

    fn open(&self) -> Option<(File, u64)> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .ok()?;
        let size = file.metadata().map_or(0, |m| m.len());
        Some((file, size))
    }

    /// Appends one line, rotating first if it would exceed the size limit.
    pub fn write_line(&self, line: &str) {
        let Ok(mut slot) = self.file.lock() else {
            return;
        };
        if slot.is_none() {
            *slot = self.open();
        }
        if slot
            .as_ref()
            .is_some_and(|(_, size)| size + line.len() as u64 > self.max_bytes)
        {
            *slot = None; // close before renaming
            self.rotate();
            *slot = self.open();
        }
        if let Some((file, size)) = slot.as_mut()
            && file.write_all(line.as_bytes()).is_ok()
        {
            *size += line.len() as u64;
        }
    }
}

fn wanted(metadata: &Metadata) -> bool {
    if metadata.target().starts_with(OWN_TARGET) {
        metadata.level() <= Level::Info
    } else {
        metadata.level() <= Level::Warn
    }
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        wanted(metadata)
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata()) {
            self.write_line(&format_line(
                now_ms(),
                record.level(),
                record.target(),
                &record.args().to_string(),
            ));
        }
    }

    fn flush(&self) {
        if let Ok(mut slot) = self.file.lock()
            && let Some((file, _)) = slot.as_mut()
        {
            let _ = file.flush();
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Milliseconds since the Unix epoch as `YYYY-MM-DDTHH:MM:SS.mmmZ`.
pub fn format_utc_ms(ms: i64) -> String {
    let (days, rem) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3_600_000,
        rem / 60_000 % 60,
        rem / 1000 % 60,
        rem % 1000
    )
}

fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn format_line(ms: i64, level: Level, target: &str, message: &str) -> String {
    format!(
        "{{\"ts\":\"{}\",\"level\":\"{level}\",\"target\":{},\"msg\":{}}}\n",
        format_utc_ms(ms),
        json_string(target),
        json_string(message)
    )
}

fn source_file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Installs the logger and a panic hook that records panics. Returns the log file path.
pub fn init(dir: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(FILE_NAME);
    let logger: &'static FileLogger =
        Box::leak(Box::new(FileLogger::new(path.clone(), MAX_BYTES, KEEP)));
    if log::set_logger(logger).is_ok() {
        log::set_max_level(LevelFilter::Info);
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            // Only the source file name: for code in libraries the full path is under the
            // build machine's user folder, which would put a user name in the log.
            let location = info.location().map_or_else(String::new, |l| {
                format!(" at {}:{}", source_file_name(l.file()), l.line())
            });
            let message = info
                .payload()
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_default();
            logger.write_line(&format_line(
                now_ms(),
                Level::Error,
                "system_vitals::panic",
                &format!("panic{location}: {message}"),
            ));
            previous(info);
        }));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sv-log-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn timestamps_round_trip_with_the_event_log_parser() {
        for ms in [0, 951_868_800_000, 1_796_660_690_500, 4_102_444_799_999] {
            let s = format_utc_ms(ms);
            assert_eq!(crate::eventlog::parse_utc_ms(&s), Some(ms), "{s}");
        }
        assert_eq!(format_utc_ms(1_796_660_690_500), "2026-12-07T16:24:50.500Z");
    }

    #[test]
    fn lines_are_valid_json_with_escaping() {
        let line = format_line(
            0,
            Level::Warn,
            "system_vitals_lib::x",
            "a \"quoted\"\nline\\with\u{1}",
        );
        let v: serde_json::Value = serde_json::from_str(line.trim_end()).unwrap();
        assert_eq!(v["level"], "WARN");
        assert_eq!(v["msg"], "a \"quoted\"\nline\\with\u{1}");
        assert_eq!(v["ts"], "1970-01-01T00:00:00.000Z");
        assert!(line.ends_with('\n') && line.matches('\n').count() == 1);
    }

    #[test]
    fn panic_locations_keep_only_the_file_name() {
        assert_eq!(
            source_file_name(r"C:\Users\someone\.cargo\registry\src\x\lib.rs"),
            "lib.rs"
        );
        assert_eq!(source_file_name("src/engine.rs"), "engine.rs");
        assert_eq!(source_file_name("main.rs"), "main.rs");
    }

    #[test]
    fn only_this_app_logs_below_warning() {
        let md = |target, level| Metadata::builder().target(target).level(level).build();
        assert!(wanted(&md("system_vitals_lib::storage", Level::Info)));
        assert!(!wanted(&md("system_vitals_lib::storage", Level::Debug)));
        assert!(!wanted(&md("tao::platform", Level::Info)));
        assert!(wanted(&md("tao::platform", Level::Warn)));
    }

    #[test]
    fn files_rotate_by_size_and_old_ones_are_dropped() {
        let dir = temp_dir("rotate");
        let path = dir.join(FILE_NAME);
        let logger = FileLogger::new(path.clone(), 100, 2);
        for i in 0..20 {
            logger.write_line(&format!("{i:02} {}\n", "x".repeat(36))); // 40 bytes
        }
        let read = |p: &Path| std::fs::read_to_string(p).unwrap_or_default();
        // 2 lines per file: the last 6 lines survive across current, .1 and .2.
        assert_eq!(read(&path).lines().count(), 2);
        assert!(read(&path).starts_with("18 "));
        assert!(read(&logger.rotated(1)).starts_with("16 "));
        assert!(read(&logger.rotated(2)).starts_with("14 "));
        assert!(!logger.rotated(3).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
