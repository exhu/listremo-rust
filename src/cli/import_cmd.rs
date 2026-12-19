use crate::cli::context::{backup_if_requested, require_writable, DbContext};
use crate::db::connection::{has_table, open_read_only_database, read_db_schema_version};
use crate::db::repo::{EntryRepository, RootRepository};
use crate::model::{make_entry, Root};
use crate::output::options::{info, OutputOptions};
use crate::SCHEMA_VERSION;

pub fn handle_import(
    ctx: &DbContext,
    src_db_path: &str,
    patterns: &[String],
    no_backup: bool,
    no_update: bool,
    opts: &OutputOptions,
) -> i32 {
    if !require_writable(ctx) {
        return 1;
    }

    let src_conn = match open_read_only_database(src_db_path, ctx.busy_timeout_ms) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Error opening source database '{src_db_path}': {err}");
            return 1;
        }
    };
    if !has_table(&src_conn, "roots").unwrap_or(false)
        || !has_table(&src_conn, "entries").unwrap_or(false)
    {
        eprintln!("Error: Source database '{src_db_path}' is missing required tables.");
        return 1;
    }
    let src_ver = read_db_schema_version(&src_conn).unwrap_or(0);
    if src_ver != SCHEMA_VERSION {
        eprintln!(
            "Warning: Source DB schema version ({src_ver}) differs from expected ({SCHEMA_VERSION})."
        );
    }

    let src_root_repo = RootRepository::new(&src_conn);
    let src_roots: Vec<Root> = if patterns.is_empty() {
        match src_root_repo.list_all_roots() {
            Ok(r) => r,
            Err(err) => {
                eprintln!("Error: {err}");
                return 1;
            }
        }
    } else {
        let mut matched = Vec::new();
        for pat in patterns {
            match src_root_repo.find_roots_matching(pat, false) {
                Ok(r) if !r.is_empty() => matched.extend(r),
                Ok(_) => {
                    eprintln!("Error: No roots matching '{pat}' in source database.");
                    return 1;
                }
                Err(err) => {
                    eprintln!("Error: {err}");
                    return 1;
                }
            }
        }
        matched
    };

    if !backup_if_requested(ctx, no_backup, opts) {
        return 1;
    }

    let dst_root_repo = RootRepository::new(&ctx.conn);
    let dst_entry_repo = EntryRepository::new(&ctx.conn);
    let src_entry_repo = EntryRepository::new(&src_conn);

    let mut added_roots = 0usize;
    let mut updated_roots = 0usize;
    let mut skipped_roots = 0usize;
    let mut total_entries = 0usize;

    for src_root in &src_roots {
        let existing = match dst_root_repo.find_by_name(&src_root.name) {
            Ok(r) => r,
            Err(err) => {
                eprintln!("Error: {err}");
                return 1;
            }
        };
        let target_id = match existing {
            Some(_ex) if no_update => {
                skipped_roots += 1;
                continue;
            }
            Some(ex) => {
                if let Err(msg) = dst_root_repo.update_imported_root(ex.id, src_root) {
                    eprintln!("Error updating root '{}': {msg}", src_root.name);
                    return 1;
                }
                updated_roots += 1;
                ex.id
            }
            None => match dst_root_repo.insert_imported_root(src_root) {
                Ok(id) => {
                    added_roots += 1;
                    id
                }
                Err(msg) => {
                    eprintln!("Error inserting root '{}': {msg}", src_root.name);
                    return 1;
                }
            },
        };

        let src_entries = match src_entry_repo.list_entries_by_root_id(src_root.id) {
            Ok(e) => e,
            Err(err) => {
                eprintln!("Error reading entries for '{}': {err}", src_root.name);
                return 1;
            }
        };
        let remapped: Vec<_> = src_entries
            .into_iter()
            .map(|e| {
                make_entry(
                    0,
                    target_id,
                    &src_root.name,
                    e.rel_path,
                    e.is_dir,
                    e.size,
                    e.mtime,
                    e.sha256,
                )
            })
            .collect();
        total_entries += remapped.len();
        if let Err(err) = dst_entry_repo.upsert_entries_batch(&remapped) {
            eprintln!("Error importing entries for '{}': {err}", src_root.name);
            return 1;
        }
    }

    info(
        opts,
        &format!(
            "Import complete: {added_roots} added, {updated_roots} updated, {skipped_roots} skipped, {total_entries} entries."
        ),
    );
    0
}
