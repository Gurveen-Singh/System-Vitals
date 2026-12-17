//! SQLite persistence. One row per persisted sample (JSON payload) keyed by timestamp;
//! old rows are deleted by `prune`. Schema documented in docs/schema.md.
use crate::model::Sample;
use rusqlite::{Connection, params};
use std::path::Path;

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    pub fn in_memory() -> rusqlite::Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> rusqlite::Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS schema_version (version INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS samples (
               ts_ms INTEGER PRIMARY KEY,
               payload TEXT NOT NULL
             );",
        )?;
        let v: Option<i64> =
            conn.query_row("SELECT MAX(version) FROM schema_version", [], |r| r.get(0))?;
        if v.is_none() {
            conn.execute("INSERT INTO schema_version (version) VALUES (1)", [])?;
        }
        Ok(Self { conn })
    }

    pub fn insert(&self, s: &Sample) -> rusqlite::Result<()> {
        let json = serde_json::to_string(s)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        self.conn.execute(
            "INSERT OR REPLACE INTO samples (ts_ms, payload) VALUES (?1, ?2)",
            params![s.ts_ms, json],
        )?;
        Ok(())
    }

    /// Most recent `limit` samples, oldest first.
    pub fn recent(&self, limit: usize) -> rusqlite::Result<Vec<Sample>> {
        let mut st = self
            .conn
            .prepare("SELECT payload FROM samples ORDER BY ts_ms DESC LIMIT ?1")?;
        let mut v: Vec<Sample> = st
            .query_map([limit as i64], |r| r.get::<_, String>(0))?
            .filter_map(|p| p.ok().and_then(|j| serde_json::from_str(&j).ok()))
            .collect();
        v.reverse();
        Ok(v)
    }

    /// Visits samples older than `cutoff_ms` one at a time, oldest first.
    pub fn for_each_before(
        &self,
        cutoff_ms: i64,
        mut visit: impl FnMut(&Sample),
    ) -> rusqlite::Result<()> {
        let mut st = self
            .conn
            .prepare("SELECT payload FROM samples WHERE ts_ms < ?1 ORDER BY ts_ms")?;
        let mut rows = st.query([cutoff_ms])?;
        while let Some(row) = rows.next()? {
            if let Ok(s) = serde_json::from_str::<Sample>(&row.get::<_, String>(0)?) {
                visit(&s);
            }
        }
        Ok(())
    }

    /// Visits samples from `from_ms` (inclusive) to `to_ms` (exclusive), oldest first.
    pub fn for_each_between(
        &self,
        from_ms: i64,
        to_ms: i64,
        mut visit: impl FnMut(&Sample),
    ) -> rusqlite::Result<()> {
        let mut st = self.conn.prepare(
            "SELECT payload FROM samples WHERE ts_ms >= ?1 AND ts_ms < ?2 ORDER BY ts_ms",
        )?;
        let mut rows = st.query([from_ms, to_ms])?;
        while let Some(row) = rows.next()? {
            if let Ok(s) = serde_json::from_str::<Sample>(&row.get::<_, String>(0)?) {
                visit(&s);
            }
        }
        Ok(())
    }

    /// Delete samples older than `cutoff_ms`; returns rows removed.
    pub fn prune(&self, cutoff_ms: i64) -> rusqlite::Result<usize> {
        self.conn
            .execute("DELETE FROM samples WHERE ts_ms < ?1", [cutoff_ms])
    }

    /// Deletes every saved sample and returns the space to the file system; returns rows removed.
    pub fn clear(&self) -> rusqlite::Result<usize> {
        let n = self.conn.execute("DELETE FROM samples", [])?;
        self.conn.execute_batch("VACUUM")?;
        Ok(n)
    }

    pub fn count(&self) -> rusqlite::Result<i64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM samples", [], |r| r.get(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_removes_every_sample() {
        let st = Store::in_memory().unwrap();
        for t in [1, 2, 3] {
            st.insert(&s(t)).unwrap();
        }
        assert_eq!(st.clear().unwrap(), 3);
        assert_eq!(st.count().unwrap(), 0);
        assert!(st.recent(10).unwrap().is_empty());
    }
    use crate::model::Reading;

    fn s(ts: i64) -> Sample {
        Sample {
            ts_ms: ts,
            cpu_percent: 1.0,
            cpu_freq_percent: Reading::Unsupported,
            cpu_temp_c: Reading::Unsupported,
            mem_total_bytes: 1,
            mem_available_bytes: 1,
            commit_percent: Reading::Unavailable,
            hard_faults_per_sec: Reading::Value(2.0),
            disk_active_percent: Reading::Unavailable,
            disk_latency_ms: Reading::Unavailable,
            disk_queue_len: Reading::Unavailable,
            system_free_percent: Reading::Unavailable,
            top_procs: vec![],
            power: None,
            gpu_percent: Reading::Unavailable,
            gpu_dedicated_bytes: Reading::Unavailable,
        }
    }

    #[test]
    fn roundtrip_order_and_prune() {
        let st = Store::in_memory().unwrap();
        for i in 1..=5 {
            st.insert(&s(i * 1000)).unwrap();
        }
        let r = st.recent(3).unwrap();
        assert_eq!(
            r.iter().map(|x| x.ts_ms).collect::<Vec<_>>(),
            vec![3000, 4000, 5000]
        );
        assert_eq!(r[0], s(3000));
        let mut seen = Vec::new();
        st.for_each_before(3000, |x| seen.push(x.ts_ms)).unwrap();
        assert_eq!(seen, vec![1000, 2000]);
        assert_eq!(st.prune(3000).unwrap(), 2);
        assert_eq!(st.count().unwrap(), 3);
    }
}
