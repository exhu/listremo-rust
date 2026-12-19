use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use crate::os::{current_unix_time, is_stdout_tty};
use crate::thumb::cli::context::{require_thumb_writable, ThumbContext};
use crate::thumb::db::catalog::{load_thumb_candidates, open_catalog_read_only};
use crate::thumb::db::repo::ThumbRepository;
use crate::thumb::encoder::{encode_thumbnail, probe_video_duration, compute_video_seek_seconds, resolve_backend, EncodeRequest};
use crate::thumb::model::{
    is_supported_video_name, parse_encoder_backend, parse_media_filter, parse_sizes_list,
    parse_storage_mode, parse_thumb_format, GenerateSummary, StorageKind, ThumbFormat, ThumbKey,
    ThumbRecord, DEFAULT_BATCH_SIZE,
};
use crate::thumb::storage::{build_thumb_rel_path, resolve_external_path, resolve_storage_kind, write_file_atomic};

pub struct GenerateArgs {
    pub targets: Vec<String>,
    pub all: bool,
    pub glob: bool,
    pub sizes: String,
    pub format: String,
    pub quality: u32,
    pub storage: String,
    pub inline_threshold: usize,
    pub backend: String,
    pub media: String,
    pub jobs: usize,
    pub force: bool,
    pub dry_run: bool,
    pub no_progress: bool,
}

struct WorkItem {
    sha256: String,
    src_path: String,
    is_video: bool,
    max_size: u32,
    format: ThumbFormat,
}

pub fn handle_generate(ctx: &ThumbContext, args: GenerateArgs) -> i32 {
    if !args.dry_run && !require_thumb_writable(ctx) {
        return 1;
    }
    if !args.all && args.targets.is_empty() {
        eprintln!("Error: Specify at least one target or --all.");
        return 1;
    }
    let Some(sizes) = parse_sizes_list(&args.sizes) else {
        eprintln!("Error: Invalid --sizes '{}'.", args.sizes);
        return 1;
    };
    let Some(format) = parse_thumb_format(&args.format) else {
        eprintln!("Error: Invalid --format '{}'.", args.format);
        return 1;
    };
    let Some(storage_mode) = parse_storage_mode(&args.storage) else {
        eprintln!("Error: Invalid --storage '{}'.", args.storage);
        return 1;
    };
    let Some(backend_req) = parse_encoder_backend(&args.backend) else {
        eprintln!("Error: Invalid --backend '{}'.", args.backend);
        return 1;
    };
    let Some(media_filter) = parse_media_filter(&args.media) else {
        eprintln!("Error: Invalid --media '{}'.", args.media);
        return 1;
    };
    if args.quality == 0 || args.quality > 100 {
        eprintln!("Error: --quality must be between 1 and 100.");
        return 1;
    }

    let backend = match resolve_backend(backend_req) {
        Ok(b) => b,
        Err(msg) => {
            eprintln!("Error: {msg}");
            return 1;
        }
    };

    let cat_conn = match open_catalog_read_only(&ctx.catalog_db_path, ctx.db_ctx.busy_timeout_ms) {
        Ok(c) => c,
        Err(msg) => {
            eprintln!("Error: {msg}");
            return 1;
        }
    };

    let candidates = match load_thumb_candidates(&cat_conn, args.all, &args.targets, args.glob, media_filter) {
        Ok(c) => c,
        Err(msg) => {
            eprintln!("Error: {msg}");
            return 1;
        }
    };
    drop(cat_conn);

    let repo = ThumbRepository::new(&ctx.db_ctx.conn);
    let existing = match repo.load_all_existing() {
        Ok(e) => e,
        Err(err) => {
            eprintln!("Error loading existing thumbnails: {err}");
            return 1;
        }
    };

    let mut summary = GenerateSummary {
        total_candidates: candidates.len(),
        ..Default::default()
    };
    let mut work: Vec<WorkItem> = Vec::new();

    for cand in &candidates {
        let mut chosen_src: Option<(&str, bool)> = None;
        let mut saw_any_existing = false;
        for src in &cand.sources {
            let p = Path::new(&src.full_path);
            let Ok(meta) = fs::metadata(p) else {
                continue;
            };
            if meta.len() != src.size || meta.mtime() != src.mtime {
                saw_any_existing = true;
                continue;
            }
            let file_name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            chosen_src = Some((&src.full_path, is_supported_video_name(&file_name)));
            break;
        }

        let mut needed_sizes: Vec<u32> = Vec::new();
        for &sz in &sizes {
            let key = ThumbKey {
                sha256: cand.sha256.clone(),
                max_size: sz,
                format,
            };
            let skip = if args.force {
                false
            } else if let Some(ex) = existing.get(&key) {
                match ex.storage_kind {
                    StorageKind::Db => true,
                    StorageKind::Dir => {
                        let full = resolve_external_path(&ctx.data_dir, &ex.rel_path);
                        Path::new(&full).exists()
                    }
                }
            } else {
                false
            };
            if skip {
                summary.skipped_existing += 1;
            } else {
                needed_sizes.push(sz);
            }
        }

        if needed_sizes.is_empty() {
            continue;
        }

        let Some((src_path, is_video)) = chosen_src else {
            if saw_any_existing {
                summary.skipped_stale += needed_sizes.len();
            } else {
                summary.skipped_offline += needed_sizes.len();
            }
            continue;
        };

        for sz in needed_sizes {
            work.push(WorkItem {
                sha256: cand.sha256.clone(),
                src_path: src_path.to_string(),
                is_video,
                max_size: sz,
                format,
            });
        }
    }

    if args.dry_run {
        println!(
            "[dry-run] {} candidates, {} to generate, {} existing, {} offline, {} stale",
            summary.total_candidates,
            work.len(),
            summary.skipped_existing,
            summary.skipped_offline,
            summary.skipped_stale
        );
        return 0;
    }

    if work.is_empty() {
        println!(
            "Up to date: {} candidates, {} existing, {} offline, {} stale.",
            summary.total_candidates,
            summary.skipped_existing,
            summary.skipped_offline,
            summary.skipped_stale
        );
        return 0;
    }

    let temp_dir = std::env::temp_dir().to_string_lossy().into_owned();
    let workers = if args.jobs == 0 {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
    } else {
        args.jobs
    }
    .min(work.len())
    .max(1);

    let show_progress = !args.no_progress && is_stdout_tty();
    let next_idx = AtomicUsize::new(0);
    let done_count = AtomicUsize::new(0);
    let total_work = work.len();
    let results_mutex: Mutex<Vec<Result<ThumbRecord, String>>> = Mutex::new(Vec::new());

    let data_dir = ctx.data_dir.as_str();

    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| loop {
                let i = next_idx.fetch_add(1, Ordering::Relaxed);
                if i >= work.len() {
                    break;
                }
                let item = &work[i];
                let seek_seconds = if item.is_video {
                    compute_video_seek_seconds(probe_video_duration(&item.src_path))
                } else {
                    0.0
                };
                let req = EncodeRequest {
                    backend,
                    src_path: item.src_path.clone(),
                    format: item.format,
                    max_size: item.max_size,
                    quality: args.quality,
                    temp_dir: temp_dir.clone(),
                    is_video: item.is_video,
                    seek_seconds,
                };
                let outcome = encode_thumbnail(&req).and_then(|enc| {
                    let kind = resolve_storage_kind(storage_mode, enc.data.len(), args.inline_threshold);
                    let (rel_path, data) = if kind == StorageKind::Dir {
                        let rel = build_thumb_rel_path(&item.sha256, item.max_size, item.format);
                        let full = resolve_external_path(data_dir, &rel);
                        write_file_atomic(&full, &enc.data)
                            .map_err(|e| format!("Failed writing '{full}': {e}"))?;
                        (Some(rel), Vec::new())
                    } else {
                        (None, enc.data.clone())
                    };
                    Ok(ThumbRecord {
                        sha256: item.sha256.clone(),
                        max_size: item.max_size,
                        format: item.format,
                        width: enc.width,
                        height: enc.height,
                        byte_size: enc.data.len() as u64,
                        quality: args.quality,
                        storage_kind: kind,
                        rel_path,
                        data,
                        created_at: current_unix_time(),
                    })
                });
                match outcome {
                    Ok(rec) => results_mutex.lock().unwrap().push(Ok(rec)),
                    Err(msg) => results_mutex
                        .lock()
                        .unwrap()
                        .push(Err(format!("{}: {msg}", item.src_path))),
                }
                let done = done_count.fetch_add(1, Ordering::Relaxed) + 1;
                if show_progress {
                    eprint!("\rGenerated {done}/{total_work} thumbnails...");
                }
            });
        }
    });

    if show_progress {
        eprint!("\r\x1b[K");
    }

    let outcomes = results_mutex.into_inner().unwrap();
    let mut batch = Vec::with_capacity(DEFAULT_BATCH_SIZE);
    for outcome in outcomes {
        match outcome {
            Ok(rec) => {
                summary.generated += 1;
                batch.push(rec);
                if batch.len() >= DEFAULT_BATCH_SIZE {
                    if let Err(err) = repo.upsert_batch(&batch) {
                        eprintln!("Error saving thumbnail batch: {err}");
                        return 1;
                    }
                    batch.clear();
                }
            }
            Err(msg) => {
                summary.failed += 1;
                summary.failed_files.push(msg);
            }
        }
    }
    if !batch.is_empty() {
        if let Err(err) = repo.upsert_batch(&batch) {
            eprintln!("Error saving thumbnail batch: {err}");
            return 1;
        }
    }

    println!(
        "Done: {} generated, {} existing, {} offline, {} stale, {} failed.",
        summary.generated,
        summary.skipped_existing,
        summary.skipped_offline,
        summary.skipped_stale,
        summary.failed
    );
    for msg in &summary.failed_files {
        eprintln!("  Error: {msg}");
    }
    if summary.failed > 0 { 1 } else { 0 }
}
