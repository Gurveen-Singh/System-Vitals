//! Notices when the page keeps calling the backend while the window is minimized.
//!
//! The page is meant to stop polling when minimized. Two unexplained readings of extra
//! CPU while minimized could not be reproduced; if one recurs in normal use, this puts a
//! line in the log naming the command, so the cause is no longer a guess. Only command
//! names and counts are logged.
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Calls this soon after the window state changes are in flight, not polling.
const GRACE: Duration = Duration::from_secs(5);
/// At most one log line per this interval.
const LOG_EVERY: Duration = Duration::from_secs(300);
/// Called by the page to resume itself; expected while minimized.
const EXPECTED: &[&str] = &["sync_window"];

#[derive(Default)]
pub struct CallWatch {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    changed_at: Option<Instant>,
    calls: u64,
    last_command: String,
    last_logged: Option<Instant>,
}

impl CallWatch {
    /// The window was minimized or restored.
    pub fn window_changed(&self, now: Instant) {
        if let Ok(mut i) = self.inner.lock() {
            i.changed_at = Some(now);
        }
    }

    /// A backend call arrived. Returns a message to log when one is due.
    pub fn note(&self, command: &str, shown: bool, now: Instant) -> Option<String> {
        if shown || EXPECTED.contains(&command) {
            return None;
        }
        let mut i = self.inner.lock().ok()?;
        if i.changed_at.is_some_and(|t| now.duration_since(t) < GRACE) {
            return None;
        }
        i.calls += 1;
        i.last_command = command.to_string();
        if i.last_logged
            .is_some_and(|t| now.duration_since(t) < LOG_EVERY)
        {
            return None;
        }
        i.last_logged = Some(now);
        let calls = std::mem::take(&mut i.calls);
        Some(format!(
            "{calls} backend calls while the window was minimized (latest: {})",
            i.last_command
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_while_shown_or_expected_are_ignored() {
        let w = CallWatch::default();
        let t = Instant::now();
        assert_eq!(w.note("current_sample", true, t), None);
        assert_eq!(w.note("sync_window", false, t), None);
    }

    #[test]
    fn calls_just_after_minimizing_are_not_counted() {
        let w = CallWatch::default();
        let t = Instant::now();
        w.window_changed(t);
        assert_eq!(
            w.note("current_sample", false, t + Duration::from_secs(2)),
            None
        );
        let m = w.note("current_sample", false, t + Duration::from_secs(6));
        assert_eq!(
            m.as_deref(),
            Some("1 backend calls while the window was minimized (latest: current_sample)")
        );
    }

    #[test]
    fn logging_is_limited_and_counts_carry_over() {
        let w = CallWatch::default();
        let t = Instant::now();
        assert!(w.note("history", false, t).is_some());
        for s in 1..10 {
            assert_eq!(w.note("history", false, t + Duration::from_secs(s)), None);
        }
        let later = w.note("analyze_now", false, t + LOG_EVERY).unwrap();
        assert!(later.starts_with("10 backend calls"), "{later}");
        assert!(later.ends_with("(latest: analyze_now)"));
    }
}
