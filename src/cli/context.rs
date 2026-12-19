use rusqlite::Connection;

use crate::db::backup::{propose_backup_path, write_database_backup};
use crate::output::options::{info, OutputOptions};

pub struct DbContext {
    pub conn: Connection,
    pub db_path: String,
    pub db_schema_version: i32,
    pub is_read_only: bool,
    pub busy_timeout_ms: u32,
}

pub fn require_writable(ctx: &DbContext) -> bool {
    if ctx.is_read_only {
        eprintln!("Error: Database is open in read-only mode due to schema version mismatch.");
        eprintln!("Run 'listremo migrate' to update the database.");
        return false;
    }
    true
}

pub fn backup_if_requested(ctx: &DbContext, no_backup: bool, opts: &OutputOptions) -> bool {
    if no_backup || ctx.db_path == ":memory:" {
        return true;
    }
    let backup_path = propose_backup_path(&ctx.db_path);
    match write_database_backup(&ctx.conn, &backup_path) {
        Ok(()) => {
            info(opts, &format!("Saved database backup to '{backup_path}'"));
            true
        }
        Err(msg) => {
            eprintln!("Error creating backup '{backup_path}': {msg}");
            false
        }
    }
}
