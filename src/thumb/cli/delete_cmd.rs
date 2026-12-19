use crate::cli::context::backup_if_requested;
use crate::output::options::OutputOptions;
use crate::output::units::format_size_human;
use crate::thumb::cli::context::{require_thumb_writable, ThumbContext};
use crate::thumb::db::repo::ThumbRepository;
use crate::thumb::model::{parse_formats_list, parse_sizes_list, parse_storage_filter, ThumbDeleteFilter};
use crate::thumb::storage::remove_external_rel_paths;

#[allow(clippy::too_many_arguments)]
pub fn handle_delete(
    ctx: &ThumbContext,
    sizes_arg: Option<&str>,
    formats_arg: Option<&str>,
    storage_arg: &str,
    all: bool,
    dry_run: bool,
    vacuum: bool,
    no_backup: bool,
) -> i32 {
    if !dry_run && !require_thumb_writable(ctx) {
        return 1;
    }

    let Some(storage) = parse_storage_filter(storage_arg) else {
        eprintln!("Error: Invalid --storage '{storage_arg}'. Valid values: all, db, dir.");
        return 1;
    };

    let mut filter = ThumbDeleteFilter {
        storage,
        ..Default::default()
    };

    if let Some(raw_sizes) = sizes_arg {
        match parse_sizes_list(raw_sizes) {
            Some(s) => filter.sizes = s,
            None => {
                eprintln!("Error: Invalid --sizes '{raw_sizes}'.");
                return 1;
            }
        }
    }
    if let Some(raw_formats) = formats_arg {
        match parse_formats_list(raw_formats) {
            Some(f) => filter.formats = f,
            None => {
                eprintln!("Error: Invalid --formats '{raw_formats}'.");
                return 1;
            }
        }
    }

    if filter.sizes.is_empty() && filter.formats.is_empty() && !all {
        eprintln!("Error: Specify --sizes, --formats, or --all.");
        return 1;
    }

    let repo = ThumbRepository::new(&ctx.db_ctx.conn);
    let plan = match repo.plan_delete(&filter) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("Error: {err}");
            return 1;
        }
    };

    if plan.total_count() == 0 {
        println!("No matching thumbnails found.");
        return 0;
    }

    if dry_run {
        println!(
            "[dry-run] Would delete {} thumbnails ({} db / {}, {} dir / {}).",
            plan.total_count(),
            plan.db_count,
            format_size_human(plan.db_bytes),
            plan.dir_count,
            format_size_human(plan.dir_bytes),
        );
        return 0;
    }

    let opts = OutputOptions::default();
    if !backup_if_requested(&ctx.db_ctx, no_backup, &opts) {
        return 1;
    }

    let result = match repo.delete_by_filter(&filter) {
        Ok(r) => r,
        Err(err) => {
            eprintln!("Error deleting thumbnails: {err}");
            return 1;
        }
    };
    let rm = remove_external_rel_paths(&ctx.data_dir, &result.external_rel_paths);
    if vacuum {
        if let Err(err) = repo.vacuum() {
            eprintln!("Warning: VACUUM failed: {err}");
        }
    }

    println!(
        "Deleted {} DB rows, {} external files ({} missing, {} dirs pruned, {} freed).",
        result.removed_rows,
        rm.removed_files,
        rm.missing_files,
        rm.removed_dirs,
        format_size_human(rm.freed_bytes),
    );
    0
}
