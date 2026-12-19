use std::collections::HashSet;
use std::fs;
use std::path::Path;

use crate::cli::context::backup_if_requested;
use crate::output::options::OutputOptions;
use crate::output::units::format_size_human;
use crate::thumb::cli::context::{require_thumb_writable, ThumbContext};
use crate::thumb::db::catalog::{load_all_catalog_hashes, open_catalog_read_only};
use crate::thumb::db::repo::ThumbRepository;
use crate::thumb::model::{PruneSummary, StorageKind};
use crate::thumb::storage::{prune_empty_parent_dirs, remove_external_rel_paths};

pub fn handle_prune(
    ctx: &ThumbContext,
    dry_run: bool,
    orphans_only: bool,
    vacuum: bool,
    no_backup: bool,
) -> i32 {
    if !dry_run && !require_thumb_writable(ctx) {
        return 1;
    }

    let repo = ThumbRepository::new(&ctx.db_ctx.conn);
    let mut summary = PruneSummary::default();

    let mut unref_keys = Vec::new();
    let mut unref_rel_paths = Vec::new();

    if !orphans_only {
        let cat_conn = match open_catalog_read_only(&ctx.catalog_db_path, ctx.db_ctx.busy_timeout_ms) {
            Ok(c) => c,
            Err(msg) => {
                eprintln!("Error: {msg}");
                return 1;
            }
        };
        let valid_hashes = match load_all_catalog_hashes(&cat_conn) {
            Ok(h) => h,
            Err(msg) => {
                eprintln!("Error: {msg}");
                return 1;
            }
        };
        drop(cat_conn);

        let existing = match repo.load_all_existing() {
            Ok(e) => e,
            Err(err) => {
                eprintln!("Error: {err}");
                return 1;
            }
        };
        for (key, ex) in existing {
            if !valid_hashes.contains(&key.sha256) {
                if ex.storage_kind == StorageKind::Dir && !ex.rel_path.is_empty() {
                    unref_rel_paths.push(ex.rel_path);
                }
                unref_keys.push(key);
            }
        }
    }

    let known_rel_paths: HashSet<String> = match repo.list_all_external_paths() {
        Ok(p) => p,
        Err(err) => {
            eprintln!("Error: {err}");
            return 1;
        }
    };
    let unref_set: HashSet<&str> = unref_rel_paths.iter().map(String::as_str).collect();
    let mut orphan_files: Vec<String> = Vec::new();
    let data_root = Path::new(&ctx.data_dir);
    if data_root.is_dir() {
        collect_orphans(data_root, data_root, &known_rel_paths, &unref_set, &mut orphan_files);
    }

    if dry_run {
        println!(
            "[dry-run] Would prune {} unreferenced DB rows, {} external files, {} orphan files.",
            unref_keys.len(),
            unref_rel_paths.len(),
            orphan_files.len(),
        );
        return 0;
    }

    if !unref_keys.is_empty() || !orphan_files.is_empty() {
        let opts = OutputOptions::default();
        if !orphans_only && !backup_if_requested(&ctx.db_ctx, no_backup, &opts) {
            return 1;
        }
    }

    if !unref_keys.is_empty() {
        if let Err(err) = repo.delete_by_keys(&unref_keys) {
            eprintln!("Error deleting unreferenced thumbnails: {err}");
            return 1;
        }
        summary.removed_rows = unref_keys.len();
        let rm = remove_external_rel_paths(&ctx.data_dir, &unref_rel_paths);
        summary.removed_files = rm.removed_files;
        summary.missing_files = rm.missing_files;
        summary.removed_dirs += rm.removed_dirs;
        summary.freed_bytes += rm.freed_bytes;
    }

    for orphan in orphan_files {
        let p = Path::new(&orphan);
        let fsize = fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        if fs::remove_file(p).is_ok() {
            summary.removed_orphans += 1;
            summary.freed_bytes += fsize;
            if let Some(parent) = p.parent() {
                summary.removed_dirs += prune_empty_parent_dirs(parent, data_root);
            }
        }
    }

    if vacuum && (summary.removed_rows > 0 || !orphans_only) {
        if let Err(err) = repo.vacuum() {
            eprintln!("Warning: VACUUM failed: {err}");
        }
    }

    println!(
        "Pruned: {} rows, {} external files ({} missing), {} orphans, {} dirs, {} freed.",
        summary.removed_rows,
        summary.removed_files,
        summary.missing_files,
        summary.removed_orphans,
        summary.removed_dirs,
        format_size_human(summary.freed_bytes),
    );
    0
}

fn collect_orphans(
    root: &Path,
    dir: &Path,
    known: &HashSet<String>,
    unref: &HashSet<&str>,
    out: &mut Vec<String>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_orphans(root, &p, known, unref, out);
        } else if p.is_file() {
            let rel = p
                .strip_prefix(root)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            if !known.contains(&rel) && !unref.contains(rel.as_str()) {
                out.push(p.to_string_lossy().into_owned());
            }
        }
    }
}
