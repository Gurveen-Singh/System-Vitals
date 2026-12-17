//! Record of every clean-up. Kept in its own database, which nothing prunes, and written
//! before any file moves so that an interrupted run can still be restored.
use super::{ItemStatus, Operation, OperationItem, PreviewItem, Reason};
use rusqlite::{Connection, params};
use std::path::Path;

pub struct Journal {
    conn: Connection,
}

pub(super) fn to_text<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

pub(super) fn from_text<T: serde::de::DeserializeOwned>(s: String) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(s)).ok()
}

impl Journal {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=FULL;
             CREATE TABLE IF NOT EXISTS operations (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               created_ms INTEGER NOT NULL,
               handler TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS operation_items (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               operation_id INTEGER NOT NULL REFERENCES operations(id),
               path TEXT NOT NULL,
               bytes INTEGER NOT NULL,
               created_ms INTEGER NOT NULL,
               modified_ms INTEGER NOT NULL,
               status TEXT NOT NULL,
               reason TEXT
             );
             CREATE INDEX IF NOT EXISTS items_by_operation ON operation_items(operation_id);",
        )?;
        Ok(Self { conn })
    }

    /// Records a new operation with every item pending, in one transaction.
    pub fn begin(
        &mut self,
        created_ms: i64,
        handler: &str,
        items: &[PreviewItem],
    ) -> rusqlite::Result<i64> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO operations (created_ms, handler) VALUES (?1, ?2)",
            params![created_ms, handler],
        )?;
        let operation = tx.last_insert_rowid();
        {
            let mut insert = tx.prepare(
                "INSERT INTO operation_items (operation_id, path, bytes, created_ms, modified_ms, status)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for i in items {
                insert.execute(params![
                    operation,
                    i.path,
                    i.bytes as i64,
                    i.created_ms,
                    i.modified_ms,
                    to_text(&ItemStatus::Pending)
                ])?;
            }
        }
        tx.commit()?;
        Ok(operation)
    }

    pub fn update(
        &mut self,
        changes: &[(i64, ItemStatus, Option<Reason>)],
    ) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut stmt =
                tx.prepare("UPDATE operation_items SET status = ?2, reason = ?3 WHERE id = ?1")?;
            for (id, status, reason) in changes {
                stmt.execute(params![id, to_text(status), reason.as_ref().map(to_text)])?;
            }
        }
        tx.commit()
    }

    pub fn items(&self, operation: i64) -> rusqlite::Result<Vec<OperationItem>> {
        self.query_items("WHERE operation_id = ?1", [operation])
    }

    pub fn all_items(&self) -> rusqlite::Result<Vec<OperationItem>> {
        self.query_items("WHERE ?1 = ?1", [0])
    }

    fn query_items(&self, filter: &str, param: [i64; 1]) -> rusqlite::Result<Vec<OperationItem>> {
        let sql = format!(
            "SELECT id, operation_id, path, bytes, status, reason FROM operation_items {filter} ORDER BY id"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        stmt.query_map(param, |r| {
            Ok(OperationItem {
                id: r.get(0)?,
                operation_id: r.get(1)?,
                path: r.get(2)?,
                bytes: r.get::<_, i64>(3)?.max(0) as u64,
                status: from_text(r.get(4)?).unwrap_or(ItemStatus::Skipped),
                reason: r.get::<_, Option<String>>(5)?.and_then(from_text),
            })
        })?
        .collect()
    }

    /// Operations, newest first, with counts by state.
    pub fn operations(&self) -> rusqlite::Result<Vec<Operation>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, created_ms FROM operations ORDER BY id DESC")?;
        let heads: Vec<(i64, i64)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        heads
            .into_iter()
            .map(|(id, created_ms)| Ok(Operation::summarise(id, created_ms, &self.items(id)?)))
            .collect()
    }
}
