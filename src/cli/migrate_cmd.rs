use crate::cli::context::{backup_if_requested, DbContext};
use crate::db::migration::migrate_database;
use crate::output::options::{info, OutputOptions};
use crate::SCHEMA_VERSION;

pub fn handle_migrate(ctx: &mut DbContext, no_backup: bool, opts: &OutputOptions) -> i32 {
    if ctx.db_schema_version == SCHEMA_VERSION {
        info(
            opts,
            &format!("Database schema is already up to date (version {SCHEMA_VERSION})."),
        );
        return 0;
    }
    if ctx.db_schema_version < 0 || ctx.db_schema_version > SCHEMA_VERSION {
        eprintln!(
            "Error: Cannot migrate database from schema version {} to {SCHEMA_VERSION}.",
            ctx.db_schema_version
        );
        return 1;
    }
    if !backup_if_requested(ctx, no_backup, opts) {
        return 1;
    }
    let prev = ctx.db_schema_version;
    match migrate_database(&ctx.conn, prev) {
        Ok(()) => {
            ctx.db_schema_version = SCHEMA_VERSION;
            ctx.is_read_only = false;
            info(
                opts,
                &format!("Migrated database schema from version {prev} to {SCHEMA_VERSION}."),
            );
            0
        }
        Err(msg) => {
            eprintln!("Error migrating database: {msg}");
            1
        }
    }
}
