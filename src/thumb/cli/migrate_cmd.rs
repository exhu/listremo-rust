use crate::cli::context::backup_if_requested;
use crate::output::options::OutputOptions;
use crate::thumb::cli::context::ThumbContext;
use crate::thumb::db::migration::migrate_thumbs_database;
use crate::THUMB_SCHEMA_VERSION;

pub fn handle_migrate(ctx: &mut ThumbContext, no_backup: bool) -> i32 {
    if ctx.db_ctx.db_schema_version == THUMB_SCHEMA_VERSION {
        println!(
            "Thumbnail database schema is already up to date (version {THUMB_SCHEMA_VERSION})."
        );
        return 0;
    }
    if ctx.db_ctx.db_schema_version < 0 || ctx.db_ctx.db_schema_version > THUMB_SCHEMA_VERSION {
        eprintln!(
            "Error: Cannot migrate thumbnail DB from schema version {} to {THUMB_SCHEMA_VERSION}.",
            ctx.db_ctx.db_schema_version
        );
        return 1;
    }
    let opts = OutputOptions::default();
    if !backup_if_requested(&ctx.db_ctx, no_backup, &opts) {
        return 1;
    }
    let prev = ctx.db_ctx.db_schema_version;
    match migrate_thumbs_database(&ctx.db_ctx.conn, prev) {
        Ok(()) => {
            ctx.db_ctx.db_schema_version = THUMB_SCHEMA_VERSION;
            ctx.db_ctx.is_read_only = false;
            println!(
                "Migrated thumbnail database schema from version {prev} to {THUMB_SCHEMA_VERSION}."
            );
            0
        }
        Err(msg) => {
            eprintln!("Error migrating thumbnail database: {msg}");
            1
        }
    }
}
