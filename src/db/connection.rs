use std::time::Duration;

use rusqlite::{Connection, OptionalExtension};

use crate::config::ensure_db_directory;
use crate::db::migration::{
    add_free_space_column, apply_write_pragmas, create_core_tables_v1, create_root_ignores_table,
    create_sync_locks_table, insert_version_row, VersionRow,
};
use crate::os::current_unix_time;
use crate::SCHEMA_VERSION;

pub const DEFAULT_BUSY_TIMEOUT_MS: u32 = 60_000;

pub struct DbOpenResult {
    pub conn: Connection,
    pub db_schema_version: i32,
    pub is_read_only: bool,
}

pub fn open_raw_connection(db_path: &str, busy_timeout_ms: u32) -> rusqlite::Result<Connection> {
    let conn = if db_path == ":memory:" {
        Connection::open_in_memory()?
    } else {
        Connection::open(db_path)?
    };
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    conn.busy_timeout(Duration::from_millis(busy_timeout_ms as u64))?;
    Ok(conn)
}

pub fn open_worker_database(db_path: &str, busy_timeout_ms: u32) -> rusqlite::Result<Connection> {
    let conn = open_raw_connection(db_path, busy_timeout_ms)?;
    conn.execute_batch("PRAGMA synchronous = NORMAL;")?;
    Ok(conn)
}

pub fn open_read_only_database(
    db_path: &str,
    busy_timeout_ms: u32,
) -> rusqlite::Result<Connection> {
    let conn = open_raw_connection(db_path, busy_timeout_ms)?;
    conn.execute_batch("PRAGMA query_only = ON;")?;
    Ok(conn)
}

pub fn open_database_checked(
    db_path: &str,
    busy_timeout_ms: u32,
) -> Result<DbOpenResult, String> {
    ensure_db_directory(db_path).map_err(|e| format!("Failed to create DB directory: {e}"))?;
    let conn = open_raw_connection(db_path, busy_timeout_ms).map_err(|e| e.to_string())?;

    if !has_existing_tables(&conn).map_err(|e| e.to_string())? {
        apply_write_pragmas(&conn).map_err(|e| e.to_string())?;
        init_schema(&conn).map_err(|e| e.to_string())?;
        return Ok(DbOpenResult {
            conn,
            db_schema_version: SCHEMA_VERSION,
            is_read_only: false,
        });
    }

    let db_ver = read_db_schema_version(&conn).map_err(|e| e.to_string())?;
    if db_ver != SCHEMA_VERSION {
        conn.execute_batch("PRAGMA query_only = ON;")
            .map_err(|e| e.to_string())?;
        return Ok(DbOpenResult {
            conn,
            db_schema_version: db_ver,
            is_read_only: true,
        });
    }

    apply_write_pragmas(&conn).map_err(|e| e.to_string())?;
    Ok(DbOpenResult {
        conn,
        db_schema_version: db_ver,
        is_read_only: false,
    })
}

pub fn has_table(conn: &Connection, table_name: &str) -> rusqlite::Result<bool> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1 LIMIT 1;",
            [table_name],
            |row| row.get(0),
        )
        .optional()?;
    Ok(exists.is_some())
}

pub fn has_existing_tables(conn: &Connection) -> rusqlite::Result<bool> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' LIMIT 1;",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(exists.is_some())
}

pub fn read_db_schema_version(conn: &Connection) -> rusqlite::Result<i32> {
    if !has_table(conn, "version")? {
        return Ok(0);
    }
    let ver: Option<i32> = conn
        .query_row(
            "SELECT schema_version FROM version ORDER BY id DESC LIMIT 1;",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(ver.unwrap_or(0))
}

fn init_schema(conn: &Connection) -> rusqlite::Result<()> {
    create_core_tables_v1(conn)?;
    create_sync_locks_table(conn)?;
    add_free_space_column(conn)?;
    create_root_ignores_table(conn)?;
    if read_db_schema_version(conn)? == 0 {
        let now = current_unix_time();
        insert_version_row(
            conn,
            &VersionRow {
                target_version: SCHEMA_VERSION,
                creation_date: now,
                modification_date: now,
            },
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::APP_VERSION;

    #[test]
    fn opens_fresh_schema_v4() {
        let res = open_database_checked(":memory:", DEFAULT_BUSY_TIMEOUT_MS).unwrap();
        assert!(!res.is_read_only);
        assert_eq!(res.db_schema_version, SCHEMA_VERSION);
        assert_eq!(read_db_schema_version(&res.conn).unwrap(), 4);

        let app_ver: String = res
            .conn
            .query_row(
                "SELECT app_version FROM version ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(app_ver, APP_VERSION);

        res.conn
            .execute(
                "INSERT INTO roots (name, path, created_at) VALUES ('t', '/mnt/t', 1700000000);",
                [],
            )
            .unwrap();
        let rid = res.conn.last_insert_rowid();
        res.conn
            .execute(
                "INSERT INTO entries (root_id, rel_path, parent_path, name, is_dir, size, mtime, sha256)
                 VALUES (?1, 'f.txt', '.', 'f.txt', 0, 10, 1, 'abc');",
                [rid],
            )
            .unwrap();
        res.conn
            .execute(
                "INSERT INTO sync_locks (root_id, pid, started_at, hostname) VALUES (?1, 1, 1, 'h');",
                [rid],
            )
            .unwrap();
        res.conn
            .execute(
                "INSERT INTO root_ignores (root_id, pattern) VALUES (?1, '*~');",
                [rid],
            )
            .unwrap();
        res.conn
            .execute("DELETE FROM roots WHERE id = ?1;", [rid])
            .unwrap();

        let count: i64 = res
            .conn
            .query_row("SELECT COUNT(*) FROM entries;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }
}
