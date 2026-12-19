use std::fs;
use std::path::Path;

use rusqlite::Connection;

use crate::config::ensure_db_directory;
use crate::db::migration::with_query_only_disabled;

pub fn propose_backup_path(db_path: &str) -> String {
    let prefix = db_path.strip_suffix(".db").unwrap_or(db_path);
    let mut idx = 1u64;
    loop {
        let candidate = format!("{prefix}-backup-{idx}.db");
        if !Path::new(&candidate).exists() {
            return candidate;
        }
        idx += 1;
    }
}

pub fn write_database_backup(conn: &Connection, backup_path: &str) -> Result<(), String> {
    ensure_db_directory(backup_path).map_err(|e| format!("Failed to create backup dir: {e}"))?;
    if Path::new(backup_path).exists() {
        fs::remove_file(backup_path)
            .map_err(|e| format!("Failed to replace existing backup '{backup_path}': {e}"))?;
    }
    with_query_only_disabled(conn, true, || {
        conn.execute("VACUUM INTO ?1;", [backup_path])
            .map_err(|e| format!("Backup failed: {e}"))?;
        Ok(())
    })
}
