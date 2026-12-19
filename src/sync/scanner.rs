use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rusqlite::Connection;

use crate::db::repo::{CachedFileEntry, EntryRepository, RootRepository, SyncSaveParams};
use crate::model::{make_entry, Entry, Root};
use crate::os::{current_unix_time, get_device_free_space};
use crate::pattern::matches_ignore_list;
use crate::sync::hasher::{hash_directory, ChildRecord, FileHasher, DEFAULT_HASH_CHUNK_SIZE};
use crate::sync::progress::{SyncIssue, SyncPhase, SyncProgress};

#[derive(Debug, Clone, Default)]
pub struct SyncResult {
    pub file_count: u64,
    pub dir_count: u64,
    pub total_size: u64,
    pub reused_hashes: u64,
    pub added_paths: Vec<String>,
    pub modified_paths: Vec<String>,
    pub metadata_paths: Vec<String>,
    pub hash_mismatch_paths: Vec<String>,
    pub removed_paths: Vec<String>,
    pub synced_paths: Vec<String>,
    pub ignored_paths: Vec<String>,
    pub errors: Vec<SyncIssue>,
}

pub struct SyncOptions<'a> {
    pub force: bool,
    pub force_hash: bool,
    pub dry_run: bool,
    pub batch_size: usize,
    pub on_progress: Option<&'a mut dyn FnMut(&SyncProgress)>,
    pub on_issue: Option<&'a mut dyn FnMut(&SyncIssue)>,
}

impl Default for SyncOptions<'_> {
    fn default() -> Self {
        Self {
            force: false,
            force_hash: false,
            dry_run: false,
            batch_size: 1000,
            on_progress: None,
            on_issue: None,
        }
    }
}

pub fn is_disk_dir_empty(path: &Path) -> std::io::Result<bool> {
    let mut it = fs::read_dir(path)?;
    Ok(it.next().is_none())
}

pub fn sync_root(
    conn: &Connection,
    root: &Root,
    options: &mut SyncOptions<'_>,
) -> Result<SyncResult, String> {
    let entry_repo = EntryRepository::new(conn);
    validate_sync_preconditions(&entry_repo, root, options.force)?;

    let cached_map = entry_repo
        .get_file_entries_map(root.id)
        .map_err(|e| e.to_string())?;
    let cached_dir_mtimes = if options.dry_run {
        entry_repo
            .get_dir_mtimes_map(root.id)
            .map_err(|e| e.to_string())?
    } else {
        HashMap::new()
    };
    let ignore_patterns = RootRepository::new(conn)
        .list_ignore_patterns(root.id)
        .map_err(|e| e.to_string())?;

    let mut ctx = ScannerContext {
        root_id: root.id,
        root_name: root.name.clone(),
        force_hash: options.force_hash,
        dry_run: options.dry_run,
        batch_size: options.batch_size.max(1),
        cached_map,
        cached_dir_mtimes,
        ignore_patterns,
        seen_paths: HashSet::new(),
        pending_batch: Vec::new(),
        hasher: FileHasher::new(DEFAULT_HASH_CHUNK_SIZE),
        stats: SyncResult::default(),
        entry_repo: &entry_repo,
        on_progress: &mut options.on_progress,
        on_issue: &mut options.on_issue,
    };

    if !ctx.dry_run {
        entry_repo
            .clear_staged_entries(root.id)
            .map_err(|e| e.to_string())?;
    }

    let root_path = Path::new(&root.path);
    let root_mtime = read_mtime(root_path);
    let scan_res = ctx.scan_dir(root_path, ".", root_mtime);
    if let Err(err) = scan_res {
        if !ctx.dry_run {
            let _ = entry_repo.clear_staged_entries(root.id);
        }
        return Err(err);
    }

    ctx.collect_removed_paths();

    if !ctx.dry_run {
        if !ctx.pending_batch.is_empty() {
            if let Err(err) = ctx.flush_batch() {
                let _ = entry_repo.clear_staged_entries(root.id);
                return Err(err);
            }
        }
        ctx.emit_progress(SyncPhase::Saving, "", 0, 0);
        let save_params = SyncSaveParams {
            root_id: root.id,
            timestamp: current_unix_time(),
            free_space: get_device_free_space(&root.path),
        };
        if let Err(err) = entry_repo.commit_sync(&save_params) {
            let _ = entry_repo.clear_staged_entries(root.id);
            return Err(err.to_string());
        }
    }

    let mut stats = ctx.stats;
    stats.added_paths.sort();
    stats.modified_paths.sort();
    stats.metadata_paths.sort();
    stats.hash_mismatch_paths.sort();
    stats.removed_paths.sort();
    stats.synced_paths.sort();
    stats.ignored_paths.sort();
    Ok(stats)
}

fn validate_sync_preconditions(
    entry_repo: &EntryRepository<'_>,
    root: &Root,
    force: bool,
) -> Result<(), String> {
    let p = Path::new(&root.path);
    if !p.exists() {
        return Err(format!("Root path '{}' does not exist.", root.path));
    }
    if !p.is_dir() {
        return Err(format!("Root path '{}' is not a directory.", root.path));
    }
    if !force {
        let empty = is_disk_dir_empty(p).map_err(|e| format!("Failed to read '{}': {e}", root.path))?;
        if empty && entry_repo.has_cataloged_entries(root.id).map_err(|e| e.to_string())? {
            return Err(format!(
                "Root path '{}' is empty on disk, but database contains cataloged entries for '{}'. \
                 Use --force to sync anyway.",
                root.path, root.name
            ));
        }
    }
    Ok(())
}

fn read_mtime(path: &Path) -> i64 {
    fs::symlink_metadata(path).map(|m| m.mtime()).unwrap_or(0)
}

struct ScannerContext<'a, 'b> {
    root_id: i64,
    root_name: String,
    force_hash: bool,
    dry_run: bool,
    batch_size: usize,
    cached_map: HashMap<String, CachedFileEntry>,
    cached_dir_mtimes: HashMap<String, i64>,
    ignore_patterns: Vec<String>,
    seen_paths: HashSet<String>,
    pending_batch: Vec<Entry>,
    hasher: FileHasher,
    stats: SyncResult,
    entry_repo: &'a EntryRepository<'a>,
    on_progress: &'a mut Option<&'b mut dyn FnMut(&SyncProgress)>,
    on_issue: &'a mut Option<&'b mut dyn FnMut(&SyncIssue)>,
}

impl ScannerContext<'_, '_> {
    fn emit_progress(&mut self, phase: SyncPhase, path: &str, cur_hashed: u64, cur_size: u64) {
        if let Some(cb) = self.on_progress.as_deref_mut() {
            let p = SyncProgress {
                root_name: self.root_name.clone(),
                phase,
                current_path: path.to_string(),
                files_seen: self.stats.file_count,
                dirs_seen: self.stats.dir_count,
                bytes_processed: self.stats.total_size,
                reused_hashes: self.stats.reused_hashes,
                current_file_hashed: cur_hashed,
                current_file_size: cur_size,
                errors_seen: self.stats.errors.len() as u64,
            };
            cb(&p);
        }
    }

    fn record_issue(&mut self, rel_path: &str, msg: String) {
        let issue = SyncIssue {
            rel_path: rel_path.to_string(),
            message: msg,
        };
        if let Some(cb) = self.on_issue.as_deref_mut() {
            cb(&issue);
        }
        self.stats.errors.push(issue);
    }

    fn push_entry(&mut self, entry: Entry) -> Result<(), String> {
        if self.dry_run {
            return Ok(());
        }
        self.pending_batch.push(entry);
        if self.pending_batch.len() >= self.batch_size {
            self.flush_batch()?;
        }
        Ok(())
    }

    fn flush_batch(&mut self) -> Result<(), String> {
        if self.pending_batch.is_empty() {
            return Ok(());
        }
        self.entry_repo
            .stage_batch(&self.pending_batch)
            .map_err(|e| e.to_string())?;
        self.pending_batch.clear();
        Ok(())
    }

    fn scan_dir(
        &mut self,
        abs_dir: &Path,
        rel_dir: &str,
        dir_mtime: i64,
    ) -> Result<ChildRecord, String> {
        self.emit_progress(SyncPhase::Scanning, rel_dir, 0, 0);

        let read_res = match fs::read_dir(abs_dir) {
            Ok(it) => it,
            Err(err) => {
                self.record_issue(rel_dir, format!("Cannot read directory: {err}"));
                let dir_name = if rel_dir == "." {
                    ".".to_string()
                } else {
                    abs_dir
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| rel_dir.to_string())
                };
                return Ok(ChildRecord {
                    name: dir_name,
                    is_dir: true,
                    sha256: "0".to_string(),
                    size: 0,
                });
            }
        };

        let mut dir_entries = Vec::new();
        for item in read_res {
            match item {
                Ok(entry) => dir_entries.push(entry),
                Err(err) => self.record_issue(rel_dir, format!("Directory entry error: {err}")),
            }
        }
        dir_entries.sort_by_key(|e| e.file_name());

        let mut children = Vec::new();
        for de in dir_entries {
            let file_name = de.file_name().to_string_lossy().into_owned();
            let child_abs = de.path();
            let child_rel = if rel_dir == "." {
                file_name.clone()
            } else {
                format!("{rel_dir}/{file_name}")
            };

            let meta = match fs::symlink_metadata(&child_abs) {
                Ok(m) => m,
                Err(err) => {
                    self.record_issue(&child_rel, format!("Cannot stat: {err}"));
                    continue;
                }
            };

            if meta.file_type().is_symlink() {
                continue;
            }

            let is_dir = meta.file_type().is_dir();
            if matches_ignore_list(&child_rel, is_dir, &self.ignore_patterns) {
                self.stats.ignored_paths.push(child_rel);
                continue;
            }

            if is_dir {
                let child_rec = self.scan_dir(&child_abs, &child_rel, meta.mtime())?;
                children.push(child_rec);
            } else if meta.file_type().is_file() {
                if let Some(child_rec) =
                    self.process_file(&child_abs, &child_rel, &file_name, meta.size(), meta.mtime())?
                {
                    children.push(child_rec);
                }
            }
        }

        let dir_hash = hash_directory(&mut children);
        self.stats.dir_count += 1;
        self.seen_paths.insert(rel_dir.to_string());

        if self.dry_run {
            match self.cached_dir_mtimes.get(rel_dir) {
                None => self.stats.added_paths.push(rel_dir.to_string()),
                Some(&old_mtime) if old_mtime != dir_mtime => {
                    self.stats.metadata_paths.push(rel_dir.to_string());
                }
                _ => {}
            }
        }

        let entry = make_entry(
            0,
            self.root_id,
            &self.root_name,
            rel_dir,
            true,
            dir_hash.total_size,
            dir_mtime,
            &dir_hash.sha256,
        );
        self.push_entry(entry)?;

        let dir_name = if rel_dir == "." {
            ".".to_string()
        } else {
            abs_dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| rel_dir.to_string())
        };
        Ok(ChildRecord {
            name: dir_name,
            is_dir: true,
            sha256: dir_hash.sha256,
            size: dir_hash.total_size,
        })
    }

    fn process_file(
        &mut self,
        abs_path: &Path,
        rel_path: &str,
        file_name: &str,
        size: u64,
        mtime: i64,
    ) -> Result<Option<ChildRecord>, String> {
        let cached = self.cached_map.get(rel_path).cloned();
        let can_reuse = !self.force_hash
            && cached
                .as_ref()
                .is_some_and(|c| c.size == size && c.mtime == mtime);

        let sha256 = if can_reuse {
            self.stats.reused_hashes += 1;
            cached.as_ref().unwrap().sha256.clone()
        } else {
            self.emit_progress(SyncPhase::Hashing, rel_path, 0, size);
            let abs_str = abs_path.to_string_lossy();
            let mut progress_cb = {
                let root_name = self.root_name.clone();
                let rel_owned = rel_path.to_string();
                let files_seen = self.stats.file_count;
                let dirs_seen = self.stats.dir_count;
                let bytes_processed = self.stats.total_size;
                let reused_hashes = self.stats.reused_hashes;
                let errors_seen = self.stats.errors.len() as u64;
                let on_progress = &mut *self.on_progress;
                move |hashed: u64, total: u64| {
                    if let Some(cb) = on_progress.as_deref_mut() {
                        cb(&SyncProgress {
                            root_name: root_name.clone(),
                            phase: SyncPhase::Hashing,
                            current_path: rel_owned.clone(),
                            files_seen,
                            dirs_seen,
                            bytes_processed,
                            reused_hashes,
                            current_file_hashed: hashed,
                            current_file_size: total,
                            errors_seen,
                        });
                    }
                }
            };
            match self.hasher.hash_file(&abs_str, size, Some(&mut progress_cb)) {
                Ok(h) => h,
                Err(err) => {
                    self.record_issue(rel_path, format!("Cannot hash file: {err}"));
                    return Ok(None);
                }
            }
        };

        self.stats.file_count += 1;
        self.stats.total_size = self.stats.total_size.saturating_add(size);
        self.seen_paths.insert(rel_path.to_string());

        match cached {
            None => self.stats.added_paths.push(rel_path.to_string()),
            Some(ref c) => {
                if c.size != size || c.mtime != mtime {
                    if c.size != size || c.sha256 != sha256 {
                        self.stats.modified_paths.push(rel_path.to_string());
                    } else {
                        self.stats.metadata_paths.push(rel_path.to_string());
                    }
                } else if c.sha256 != sha256 {
                    self.stats.hash_mismatch_paths.push(rel_path.to_string());
                }
            }
        }
        if !can_reuse {
            self.stats.synced_paths.push(rel_path.to_string());
        }

        let entry = make_entry(
            0,
            self.root_id,
            &self.root_name,
            rel_path,
            false,
            size,
            mtime,
            &sha256,
        );
        self.push_entry(entry)?;

        Ok(Some(ChildRecord {
            name: file_name.to_string(),
            is_dir: false,
            sha256,
            size,
        }))
    }

    fn collect_removed_paths(&mut self) {
        for path in self.cached_map.keys() {
            if !self.seen_paths.contains(path) {
                self.stats.removed_paths.push(path.clone());
            }
        }
        for path in self.cached_dir_mtimes.keys() {
            if !self.seen_paths.contains(path) {
                self.stats.removed_paths.push(path.clone());
            }
        }
    }
}
