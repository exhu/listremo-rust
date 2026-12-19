use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use rusqlite::Connection;

use crate::cli::context::{backup_if_requested, require_writable, DbContext};
use crate::db::connection::open_worker_database;
use crate::db::repo::RootRepository;
use crate::db::repo_locks::{SyncLockInfo, SyncLockRepository};
use crate::model::Root;
use crate::os::{current_unix_time, get_local_host_name, is_pid_alive, is_stdout_tty};
use crate::output::options::{info, OutputOptions};
use crate::output::units::{format_duration, format_size_human};
use crate::sync::progress::{SyncIssue, SyncPhase, SyncProgress};
use crate::sync::scanner::{sync_root, SyncOptions};

pub struct SyncCmdArgs {
    pub target: Option<String>,
    pub all: bool,
    pub dry_run: bool,
    pub no_backup: bool,
    pub force: bool,
    pub force_hash: bool,
    pub no_progress: bool,
    pub break_lock: bool,
    pub jobs: usize,
    pub progress_interval_ms: u64,
}

pub fn handle_sync(ctx: &DbContext, args: SyncCmdArgs, opts: &OutputOptions) -> i32 {
    if !args.dry_run && !require_writable(ctx) {
        return 1;
    }

    let repo = RootRepository::new(&ctx.conn);
    let roots = if args.all {
        let pat = args.target.as_deref().unwrap_or("%");
        match repo.find_roots_matching(pat, false) {
            Ok(r) if !r.is_empty() => r,
            Ok(_) => {
                eprintln!("Error: No roots matching '{pat}'.");
                return 1;
            }
            Err(err) => {
                eprintln!("Error: {err}");
                return 1;
            }
        }
    } else {
        let Some(ref target) = args.target else {
            eprintln!("Error: Specify a root name/pattern or --all.");
            return 1;
        };
        match repo.find_roots_matching(target, false) {
            Ok(r) if r.len() == 1 => r,
            Ok(r) if r.is_empty() => {
                eprintln!("Error: No root matching '{target}'.");
                return 1;
            }
            Ok(r) => {
                eprintln!(
                    "Error: Pattern '{target}' matched {} roots. Use --all to sync multiple roots.",
                    r.len()
                );
                return 1;
            }
            Err(err) => {
                eprintln!("Error: {err}");
                return 1;
            }
        }
    };

    if !args.dry_run && !backup_if_requested(ctx, args.no_backup, opts) {
        return 1;
    }

    let use_parallel = args.all && args.jobs > 1 && roots.len() > 1 && ctx.db_path != ":memory:";
    let show_progress = !args.no_progress && !use_parallel && is_stdout_tty();

    if use_parallel {
        return run_parallel_sync(ctx, &roots, &args, opts);
    }

    let mut had_error = false;
    for root in &roots {
        if !sync_single_root(&ctx.conn, root, &args, opts, show_progress) {
            had_error = true;
        }
    }
    if had_error { 1 } else { 0 }
}

fn run_parallel_sync(
    ctx: &DbContext,
    roots: &[Root],
    args: &SyncCmdArgs,
    opts: &OutputOptions,
) -> i32 {
    let workers = args.jobs.min(roots.len()).max(1);
    let next_idx = AtomicUsize::new(0);
    let had_error = AtomicBool::new(false);

    let db_path = ctx.db_path.as_str();
    let busy_timeout_ms = ctx.busy_timeout_ms;

    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                let conn = match open_worker_database(db_path, busy_timeout_ms) {
                    Ok(c) => c,
                    Err(err) => {
                        eprintln!("Error opening worker DB: {err}");
                        had_error.store(true, Ordering::Relaxed);
                        return;
                    }
                };
                loop {
                    let i = next_idx.fetch_add(1, Ordering::Relaxed);
                    if i >= roots.len() {
                        break;
                    }
                    if !sync_single_root(&conn, &roots[i], args, opts, false) {
                        had_error.store(true, Ordering::Relaxed);
                    }
                }
            });
        }
    });

    if had_error.load(Ordering::Relaxed) { 1 } else { 0 }
}

fn sync_single_root(
    conn: &Connection,
    root: &Root,
    args: &SyncCmdArgs,
    opts: &OutputOptions,
    show_progress: bool,
) -> bool {
    let lock_repo = SyncLockRepository::new(conn);
    let my_pid = std::process::id() as i32;
    let my_host = get_local_host_name();
    let mut lock_held = false;

    if !args.dry_run {
        if args.break_lock {
            let _ = lock_repo.break_lock(root.id);
        }
        let req = SyncLockInfo {
            root_id: root.id,
            pid: my_pid,
            hostname: my_host.clone(),
            started_at: current_unix_time(),
        };
        match lock_repo.acquire_lock(&req) {
            Ok(None) => lock_held = true,
            Ok(Some(existing)) => {
                let is_stale = existing.hostname == my_host && !is_pid_alive(existing.pid);
                if is_stale {
                    let _ = lock_repo.break_lock(root.id);
                    match lock_repo.acquire_lock(&req) {
                        Ok(None) => lock_held = true,
                        _ => {
                            eprintln!(
                                "Error: Could not acquire lock for root '{}' after clearing stale lock.",
                                root.name
                            );
                            return false;
                        }
                    }
                } else {
                    eprintln!(
                        "Error: Root '{}' is locked by PID {} on '{}' (started {}). Use --break-lock to override.",
                        root.name, existing.pid, existing.hostname, existing.started_at
                    );
                    return false;
                }
            }
            Err(msg) => {
                eprintln!("Error acquiring lock for '{}': {msg}", root.name);
                return false;
            }
        }
    }

    let start = Instant::now();
    let interval = Duration::from_millis(args.progress_interval_ms.max(1));
    let mut last_print = Instant::now() - interval;
    let mut progress_cb = |p: &SyncProgress| {
        if show_progress && last_print.elapsed() >= interval {
            last_print = Instant::now();
            let phase = match p.phase {
                SyncPhase::Scanning => "scan",
                SyncPhase::Hashing => "hash",
                SyncPhase::Saving => "save",
            };
            eprint!(
                "\r[{}] {phase}: {} files, {} dirs, {}  ",
                p.root_name,
                p.files_seen,
                p.dirs_seen,
                format_size_human(p.bytes_processed)
            );
        }
    };
    let mut issue_cb = |issue: &SyncIssue| {
        if show_progress {
            eprintln!();
        }
        eprintln!("Warning [{}]: {} ({})", root.name, issue.message, issue.rel_path);
    };

    let mut sync_opts = SyncOptions {
        force: args.force,
        force_hash: args.force_hash,
        dry_run: args.dry_run,
        batch_size: 1000,
        on_progress: if show_progress { Some(&mut progress_cb) } else { None },
        on_issue: Some(&mut issue_cb),
    };

    let res = sync_root(conn, root, &mut sync_opts);

    if show_progress {
        eprint!("\r\x1b[K");
    }
    if lock_held {
        let _ = lock_repo.release_lock(root.id, my_pid, &my_host);
    }

    match res {
        Ok(stats) => {
            let elapsed = format_duration(start.elapsed());
            let prefix = if args.dry_run { "[dry-run] " } else { "" };
            info(
                opts,
                &format!(
                    "{prefix}Synced '{}' in {elapsed}: {} files, {} dirs, {}, {} reused, {} added, {} modified, {} removed, {} errors",
                    root.name,
                    stats.file_count,
                    stats.dir_count,
                    format_size_human(stats.total_size),
                    stats.reused_hashes,
                    stats.added_paths.len(),
                    stats.modified_paths.len(),
                    stats.removed_paths.len(),
                    stats.errors.len(),
                ),
            );
            stats.errors.is_empty()
        }
        Err(msg) => {
            eprintln!("Error syncing '{}': {msg}", root.name);
            false
        }
    }
}
