use std::path::Path;

use rusqlite::Connection;

use crate::config::ensure_db_directory;
use crate::db::connection::{
    has_existing_tables, has_table, open_raw_connection, open_read_only_database,
    read_db_schema_version, DbOpenResult,
};
use crate::db::migration::apply_write_pragmas;
use crate::os::current_unix_time;
use crate::thumb::db::migration::{
    create_thumb_tables_v1, insert_thumb_version_row, ThumbVersionRow,
};
use crate::THUMB_SCHEMA_VERSION;

pub fn open_thumbs_database_checked(
    db_path: &str,
    busy_timeout_ms: u32,
) -> Result<DbOpenResult, String> {
    ensure_db_directory(db_path).map_err(|e| format!("Failed to create thumbs DB dir: {e}"))?;
    let conn = open_raw_connection(db_path, busy_timeout_ms).map_err(|e| e.to_string())?;
    if !has_existing_tables(&conn).map_err(|e| e.to_string())? {
        apply_write_pragmas(&conn).map_err(|e| e.to_string())?;
        create_thumb_tables_v1(&conn).map_err(|e| e.to_string())?;
        let now = current_unix_time();
        insert_thumb_version_row(
            &conn,
            &ThumbVersionRow {
                target_version: THUMB_SCHEMA_VERSION,
                creation_date: now,
                modification_date: now,
            },
        )
        .map_err(|e| e.to_string())?;
        return Ok(DbOpenResult {
            conn,
            db_schema_version: THUMB_SCHEMA_VERSION,
            is_read_only: false,
        });
    }

    let db_ver = read_db_schema_version(&conn).map_err(|e| e.to_string())?;
    if db_ver != THUMB_SCHEMA_VERSION {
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

pub fn open_thumbs_database_read_only(
    db_path: &str,
    busy_timeout_ms: u32,
) -> Result<(Connection, i32), String> {
    if db_path.is_empty() || !Path::new(db_path).exists() {
        return Err(format!("Thumbnail database does not exist: {db_path}"));
    }
    let conn = open_read_only_database(db_path, busy_timeout_ms)
        .map_err(|e| format!("Failed to open thumbnail database: {e}"))?;
    if !has_table(&conn, "thumbnails").map_err(|e| e.to_string())? {
        return Err("Thumbnail database is missing required 'thumbnails' table.".to_string());
    }
    let db_ver = read_db_schema_version(&conn).map_err(|e| e.to_string())?;
    Ok((conn, db_ver))
}
