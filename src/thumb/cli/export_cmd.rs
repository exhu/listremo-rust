use std::fs;

use crate::thumb::cli::context::ThumbContext;
use crate::thumb::db::repo::ThumbRepository;
use crate::thumb::model::{parse_size_token, parse_thumb_format, StorageKind, ThumbKey};
use crate::thumb::storage::{resolve_external_path, write_file_atomic};

pub fn handle_export(
    ctx: &ThumbContext,
    sha256: &str,
    size_arg: &str,
    format_arg: &str,
    output: Option<&str>,
    print_path: bool,
) -> i32 {
    let Some(max_size) = parse_size_token(size_arg) else {
        eprintln!("Error: Invalid --size '{size_arg}'.");
        return 1;
    };
    let Some(format) = parse_thumb_format(format_arg) else {
        eprintln!("Error: Invalid --format '{format_arg}'.");
        return 1;
    };
    let key = ThumbKey {
        sha256: sha256.to_string(),
        max_size,
        format,
    };
    let repo = ThumbRepository::new(&ctx.db_ctx.conn);
    let rec = match repo.get_thumbnail(&key) {
        Ok(Some(r)) => r,
        Ok(None) => {
            eprintln!(
                "Error: Thumbnail not found for {sha256} (size={max_size}, format={}).",
                format.as_str()
            );
            return 1;
        }
        Err(err) => {
            eprintln!("Error: {err}");
            return 1;
        }
    };

    if print_path {
        if rec.storage_kind != StorageKind::Dir {
            eprintln!("Error: Thumbnail is stored inline in DB, not as an external file.");
            return 1;
        }
        let rel = rec.rel_path.unwrap_or_default();
        println!("{}", resolve_external_path(&ctx.data_dir, &rel));
        return 0;
    }

    let Some(out_path) = output else {
        eprintln!("Error: Specify -o / --output <path> or --print-path.");
        return 1;
    };

    let bytes = match rec.storage_kind {
        StorageKind::Db => rec.data,
        StorageKind::Dir => {
            let rel = rec.rel_path.unwrap_or_default();
            let src = resolve_external_path(&ctx.data_dir, &rel);
            match fs::read(&src) {
                Ok(b) => b,
                Err(err) => {
                    eprintln!("Error reading external thumbnail '{src}': {err}");
                    return 1;
                }
            }
        }
    };

    if let Err(err) = write_file_atomic(out_path, &bytes) {
        eprintln!("Error writing output '{out_path}': {err}");
        return 1;
    }
    println!("Exported thumbnail to '{out_path}' ({} bytes).", bytes.len());
    0
}
