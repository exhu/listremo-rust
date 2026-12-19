use rusqlite::{params, Connection, OptionalExtension};

use crate::db::connection::has_table;
use crate::db::migration::{apply_write_pragmas, with_query_only_disabled};
use crate::os::current_unix_time;
use crate::{APP_VERSION, THUMB_SCHEMA_VERSION};

pub struct ThumbVersionRow {
    pub target_version: i32,
    pub creation_date: i64,
    pub modification_date: i64,
}

pub fn migrate_thumbs_database(conn: &Connection, from_version: i32) -> Result<(), String> {
    if from_version < 0 || from_version >= THUMB_SCHEMA_VERSION {
        return Err(format!(
            "Unsupported thumbnail schema migration from version {from_version} to {THUMB_SCHEMA_VERSION}"
        ));
    }
    with_query_only_disabled(conn, false, || {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let now = current_unix_time();
        let creation_date = resolve_creation_date(&tx, now).map_err(|e| e.to_string())?;
        for v in from_version..THUMB_SCHEMA_VERSION {
            match v {
                0 => {
                    create_thumb_tables_v1(&tx).map_err(|e| e.to_string())?;
                    insert_thumb_version_row(
                        &tx,
                        &ThumbVersionRow {
                            target_version: 1,
                            creation_date,
                            modification_date: now,
                        },
                    )
                    .map_err(|e| e.to_string())?;
                }
                _ => unreachable!(),
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    })?;
    apply_write_pragmas(conn).map_err(|e| e.to_string())
}

pub fn create_thumb_tables_v1(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS version (
            id                INTEGER PRIMARY KEY AUTOINCREMENT,
            schema_version    INTEGER NOT NULL,
            app_version       TEXT NOT NULL,
            creation_date     INTEGER NOT NULL,
            modification_date INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS thumbnails (
            sha256       TEXT NOT NULL,
            max_size     INTEGER NOT NULL,
            format       TEXT NOT NULL,
            width        INTEGER NOT NULL,
            height       INTEGER NOT NULL,
            byte_size    INTEGER NOT NULL,
            quality      INTEGER NOT NULL,
            storage_kind TEXT NOT NULL CHECK (storage_kind IN ('db', 'dir')),
            rel_path     TEXT,
            data         BLOB,
            created_at   INTEGER NOT NULL,
            PRIMARY KEY (sha256, max_size, format),
            CHECK (
                (storage_kind = 'db'  AND data IS NOT NULL AND rel_path IS NULL) OR
                (storage_kind = 'dir' AND rel_path IS NOT NULL AND data IS NULL)
            )
        );

        CREATE INDEX IF NOT EXISTS idx_thumbnails_sha256 ON thumbnails(sha256);
        CREATE INDEX IF NOT EXISTS idx_thumbnails_storage_kind ON thumbnails(storage_kind);
        ",
    )
}

pub fn insert_thumb_version_row(conn: &Connection, row: &ThumbVersionRow) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO version (schema_version, app_version, creation_date, modification_date)
         VALUES (?1, ?2, ?3, ?4);",
        params![row.target_version, APP_VERSION, row.creation_date, row.modification_date],
    )?;
    Ok(())
}

fn resolve_creation_date(conn: &Connection, fallback_now: i64) -> rusqlite::Result<i64> {
    if has_table(conn, "version")? {
        let d: Option<i64> = conn
            .query_row(
                "SELECT creation_date FROM version ORDER BY id ASC LIMIT 1;",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(v) = d {
            return Ok(v);
        }
    }
    Ok(fallback_now)
}
