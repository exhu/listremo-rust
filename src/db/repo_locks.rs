use rusqlite::{params, Connection, OptionalExtension};

#[derive(Debug, Clone)]
pub struct SyncLockInfo {
    pub root_id: i64,
    pub pid: i32,
    pub hostname: String,
    pub started_at: i64,
}

pub struct SyncLockRepository<'a> {
    conn: &'a Connection,
}

impl<'a> SyncLockRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn acquire_lock(&self, req: &SyncLockInfo) -> Result<Option<SyncLockInfo>, String> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| e.to_string())?;
        if let Some(found) = get_lock_inner(&tx, req.root_id).map_err(|e| e.to_string())? {
            return Ok(Some(found));
        }
        tx.execute(
            "INSERT INTO sync_locks (root_id, pid, started_at, hostname) VALUES (?1, ?2, ?3, ?4);",
            params![req.root_id, req.pid, req.started_at, req.hostname],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(None)
    }

    pub fn release_lock(&self, root_id: i64, pid: i32, hostname: &str) -> rusqlite::Result<bool> {
        let changed = self.conn.execute(
            "DELETE FROM sync_locks WHERE root_id = ?1 AND pid = ?2 AND hostname = ?3;",
            params![root_id, pid, hostname],
        )?;
        Ok(changed > 0)
    }

    pub fn break_lock(&self, root_id: i64) -> rusqlite::Result<bool> {
        let changed = self
            .conn
            .execute("DELETE FROM sync_locks WHERE root_id = ?1;", [root_id])?;
        Ok(changed > 0)
    }

    pub fn get_lock(&self, root_id: i64) -> rusqlite::Result<Option<SyncLockInfo>> {
        get_lock_inner(self.conn, root_id)
    }
}

fn get_lock_inner(conn: &Connection, root_id: i64) -> rusqlite::Result<Option<SyncLockInfo>> {
    conn.query_row(
        "SELECT pid, started_at, hostname FROM sync_locks WHERE root_id = ?1;",
        [root_id],
        |row| {
            Ok(SyncLockInfo {
                root_id,
                pid: row.get(0)?,
                started_at: row.get(1)?,
                hostname: row.get(2)?,
            })
        },
    )
    .optional()
}
