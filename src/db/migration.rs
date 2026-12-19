use rusqlite::{params, Connection, OptionalExtension};

use crate::db::connection::has_table;
use crate::os::current_unix_time;
use crate::{APP_VERSION, SCHEMA_VERSION};

pub struct VersionRow {
    pub target_version: i32,
    pub creation_date: i64,
    pub modification_date: i64,
}

pub fn apply_write_pragmas(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")
}

pub fn with_query_only_disabled<T, F>(
    conn: &Connection,
    restore: bool,
    f: F,
) -> Result<T, String>
where
    F: FnOnce() -> Result<T, String>,
{
    let was_query_only: i32 = conn
        .query_row("PRAGMA query_only;", [], |r| r.get(0))
        .unwrap_or(0);
    if was_query_only != 0 {
        conn.execute_batch("PRAGMA query_only = OFF;")
            .map_err(|e| e.to_string())?;
    }
    let result = f();
    if was_query_only != 0 && (restore || result.is_err()) {
        let _ = conn.execute_batch("PRAGMA query_only = ON;");
    }
    result
}

pub fn migrate_database(conn: &Connection, from_version: i32) -> Result<(), String> {
    if from_version < 0 || from_version >= SCHEMA_VERSION {
        return Err(format!(
            "Unsupported schema migration from version {from_version} to {SCHEMA_VERSION}"
        ));
    }

    with_query_only_disabled(conn, false, || {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        run_migration_steps(&tx, from_version).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    })?;
    apply_write_pragmas(conn).map_err(|e| e.to_string())
}

fn run_migration_steps(conn: &Connection, from_version: i32) -> rusqlite::Result<()> {
    let now = current_unix_time();
    let creation_date = resolve_db_creation_date(conn, now)?;
    for v in from_version..SCHEMA_VERSION {
        match v {
            0 => {
                create_core_tables_v1(conn)?;
                insert_version_row(
                    conn,
                    &VersionRow {
                        target_version: 1,
                        creation_date,
                        modification_date: now,
                    },
                )?;
            }
            1 => {
                create_sync_locks_table(conn)?;
                insert_version_row(
                    conn,
                    &VersionRow {
                        target_version: 2,
                        creation_date,
                        modification_date: now,
                    },
                )?;
            }
            2 => {
                add_free_space_column(conn)?;
                insert_version_row(
                    conn,
                    &VersionRow {
                        target_version: 3,
                        creation_date,
                        modification_date: now,
                    },
                )?;
            }
            3 => {
                create_root_ignores_table(conn)?;
                insert_version_row(
                    conn,
                    &VersionRow {
                        target_version: 4,
                        creation_date,
                        modification_date: now,
                    },
                )?;
            }
            _ => unreachable!(),
        }
    }
    Ok(())
}

pub fn create_core_tables_v1(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS version (
            id                INTEGER PRIMARY KEY AUTOINCREMENT,
            schema_version    INTEGER NOT NULL,
            app_version       TEXT NOT NULL,
            creation_date     INTEGER NOT NULL,
            modification_date INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS roots (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            name        TEXT NOT NULL UNIQUE,
            path        TEXT NOT NULL,
            created_at  INTEGER NOT NULL,
            last_sync   INTEGER
        );

        CREATE TABLE IF NOT EXISTS entries (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            root_id     INTEGER NOT NULL REFERENCES roots(id) ON DELETE CASCADE,
            rel_path    TEXT NOT NULL,
            parent_path TEXT,
            name        TEXT NOT NULL,
            is_dir      INTEGER NOT NULL,
            size        INTEGER NOT NULL,
            mtime       INTEGER NOT NULL,
            sha256      TEXT NOT NULL,
            UNIQUE(root_id, rel_path)
        );

        CREATE INDEX IF NOT EXISTS idx_entries_root_id ON entries(root_id);
        CREATE INDEX IF NOT EXISTS idx_entries_sha256 ON entries(sha256);
        CREATE INDEX IF NOT EXISTS idx_entries_root_sha256 ON entries(root_id, sha256);
        CREATE INDEX IF NOT EXISTS idx_entries_is_dir_sha256 ON entries(is_dir, sha256);
        ",
    )
}

pub fn create_sync_locks_table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS sync_locks (
            root_id     INTEGER PRIMARY KEY REFERENCES roots(id) ON DELETE CASCADE,
            pid         INTEGER NOT NULL,
            started_at  INTEGER NOT NULL,
            hostname    TEXT NOT NULL
        );
        ",
    )
}

pub fn add_free_space_column(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch("ALTER TABLE roots ADD COLUMN free_space INTEGER;")
}

pub fn create_root_ignores_table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS root_ignores (
            id       INTEGER PRIMARY KEY AUTOINCREMENT,
            root_id  INTEGER NOT NULL REFERENCES roots(id) ON DELETE CASCADE,
            pattern  TEXT NOT NULL,
            UNIQUE(root_id, pattern)
        );
        CREATE INDEX IF NOT EXISTS idx_root_ignores_root_id ON root_ignores(root_id);
        ",
    )
}

pub fn resolve_db_creation_date(conn: &Connection, fallback_now: i64) -> rusqlite::Result<i64> {
    if has_table(conn, "version")? {
        let ver_date: Option<i64> = conn
            .query_row(
                "SELECT creation_date FROM version ORDER BY id ASC LIMIT 1;",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(d) = ver_date {
            return Ok(d);
        }
    }
    if has_table(conn, "roots")? {
        let min_created: Option<i64> = conn
            .query_row("SELECT MIN(created_at) FROM roots;", [], |r| r.get(0))
            .optional()?
            .flatten();
        if let Some(d) = min_created {
            return Ok(d);
        }
    }
    Ok(fallback_now)
}

pub fn insert_version_row(conn: &Connection, row: &VersionRow) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO version (schema_version, app_version, creation_date, modification_date)
         VALUES (?1, ?2, ?3, ?4);",
        params![row.target_version, APP_VERSION, row.creation_date, row.modification_date],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::connection::read_db_schema_version;

    #[test]
    fn migrates_from_v0_to_v4_preserving_creation_date() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE roots (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE, path TEXT NOT NULL, created_at INTEGER NOT NULL, last_sync INTEGER);
             INSERT INTO roots (name, path, created_at) VALUES ('r1', '/path/1', 1700000000);",
        )
        .unwrap();
        migrate_database(&conn, 0).unwrap();
        assert_eq!(read_db_schema_version(&conn).unwrap(), SCHEMA_VERSION);
        let cdate: i64 = conn
            .query_row(
                "SELECT creation_date FROM version ORDER BY id ASC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(cdate, 1700000000);
        assert!(migrate_database(&conn, -1).is_err());
    }
}
