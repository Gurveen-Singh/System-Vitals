//! A report that is slow to collect: kept, refreshed in the background when old, and never
//! collected twice at the same time.
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub struct ReportCache<T> {
    value: Mutex<Option<(Instant, T)>>,
    /// Held while collecting, so concurrent requests share one collection.
    collecting: Mutex<()>,
}

impl<T> Default for ReportCache<T> {
    fn default() -> Self {
        Self {
            value: Mutex::new(None),
            collecting: Mutex::new(()),
        }
    }
}

impl<T: Clone> ReportCache<T> {
    /// The stored value, however old, without waiting.
    pub fn peek(&self) -> Option<T> {
        self.value
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(_, v)| v.clone())
    }

    /// True when there is no value, or it is older than `max_age`.
    pub fn needs_refresh(&self, max_age: Duration) -> bool {
        self.value
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() >= max_age)
    }

    fn store(&self, v: T) {
        *self.value.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), v));
    }

    /// The stored value; collects on this thread only if there is none yet. Waits for a
    /// collection already in progress instead of starting another.
    pub fn get_or_collect(&self, make: impl FnOnce() -> T) -> T {
        if let Some(v) = self.peek() {
            return v;
        }
        let _collecting = self.collecting.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(v) = self.peek() {
            return v;
        }
        let v = make();
        self.store(v.clone());
        v
    }

    /// Collects a fresh value, waiting for any collection in progress first.
    pub fn collect_now(&self, make: impl FnOnce() -> T) -> T {
        let _collecting = self.collecting.lock().unwrap_or_else(|e| e.into_inner());
        let v = make();
        self.store(v.clone());
        v
    }

    /// Collects if no other collection is in progress; otherwise does nothing.
    /// Returns whether it collected.
    pub fn refresh(&self, make: impl FnOnce() -> T) -> bool {
        let Ok(_collecting) = self.collecting.try_lock() else {
            return false;
        };
        let v = make();
        self.store(v);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn concurrent_requests_share_one_collection() {
        let cache = Arc::new(ReportCache::<u32>::default());
        let runs = Arc::new(AtomicU32::new(0));
        let slow = {
            let runs = runs.clone();
            move || {
                runs.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(200));
                7
            }
        };
        let background = {
            let (cache, slow) = (cache.clone(), slow.clone());
            std::thread::spawn(move || cache.refresh(slow))
        };
        std::thread::sleep(Duration::from_millis(50));
        // Arrives during the background collection: waits for it, does not start another.
        assert_eq!(cache.get_or_collect(slow.clone()), 7);
        assert!(background.join().unwrap());
        // A refresh while another is running is skipped.
        let busy = cache.collecting.lock().unwrap();
        assert!(!cache.refresh(slow));
        drop(busy);
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn old_values_are_still_served_and_marked_for_refresh() {
        let cache = ReportCache::<u32>::default();
        assert!(cache.needs_refresh(Duration::from_secs(600)));
        assert_eq!(cache.peek(), None);
        cache.collect_now(|| 1);
        assert!(!cache.needs_refresh(Duration::from_secs(600)));
        assert!(cache.needs_refresh(Duration::ZERO));
        assert_eq!(cache.peek(), Some(1));
        assert_eq!(cache.get_or_collect(|| 2), 1);
        assert_eq!(cache.collect_now(|| 3), 3);
    }
}
