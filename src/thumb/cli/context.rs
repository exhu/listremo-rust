use crate::cli::context::DbContext;

pub struct ThumbContext {
    pub db_ctx: DbContext,
    pub catalog_db_path: String,
    pub data_dir: String,
}

pub fn require_thumb_writable(ctx: &ThumbContext) -> bool {
    if ctx.db_ctx.is_read_only {
        eprintln!("Error: Thumbnail database is open in read-only mode due to schema version mismatch.");
        eprintln!("Run 'listremo-thumb migrate' to update the database.");
        return false;
    }
    true
}
