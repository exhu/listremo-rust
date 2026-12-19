use std::collections::HashSet;

use crate::output::units::format_size_human;
use crate::thumb::cli::context::ThumbContext;
use crate::thumb::db::catalog::{load_catalog_paths_for_hashes, open_catalog_read_only};
use crate::thumb::db::repo::{ThumbQuery, ThumbRepository};

pub fn handle_status(ctx: &ThumbContext, show_paths: bool) -> i32 {
    let repo = ThumbRepository::new(&ctx.db_ctx.conn);
    let stats = match repo.collect_stats() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Error: {err}");
            return 1;
        }
    };

    if show_paths {
        let cat_conn = match open_catalog_read_only(&ctx.catalog_db_path, ctx.db_ctx.busy_timeout_ms) {
            Ok(c) => c,
            Err(msg) => {
                eprintln!("Error: {msg}");
                return 1;
            }
        };
        let hashes: HashSet<String> = match repo.load_matching_hashes(&ThumbQuery::default()) {
            Ok(h) => h,
            Err(err) => {
                eprintln!("Error: {err}");
                return 1;
            }
        };
        match load_catalog_paths_for_hashes(&cat_conn, &hashes) {
            Ok(paths) => {
                for p in paths {
                    println!("{p}");
                }
            }
            Err(msg) => {
                eprintln!("Error: {msg}");
                return 1;
            }
        }
        return 0;
    }

    println!("Thumbnail DB: {}", ctx.db_ctx.db_path);
    println!("External dir: {}", ctx.data_dir);
    println!(
        "Total: {} thumbnails ({} db / {}, {} dir / {})",
        stats.total_count,
        stats.db_count,
        format_size_human(stats.db_bytes),
        stats.dir_count,
        format_size_human(stats.dir_bytes),
    );
    if !stats.rows.is_empty() {
        println!("\n{:<8} {:<8} {:<6} {:>8} {:>12}", "SIZE", "FORMAT", "STORE", "COUNT", "BYTES");
        for r in &stats.rows {
            println!(
                "{:<8} {:<8} {:<6} {:>8} {:>12}",
                r.max_size,
                r.format.as_str(),
                r.storage_kind.as_str(),
                r.count,
                format_size_human(r.total_bytes),
            );
        }
    }
    0
}
