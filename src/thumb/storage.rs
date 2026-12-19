use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::thumb::model::{StorageKind, StorageMode, ThumbFormat};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Default)]
pub struct ExternalRemoveSummary {
    pub removed_files: usize,
    pub missing_files: usize,
    pub removed_dirs: usize,
    pub freed_bytes: u64,
}

pub fn resolve_storage_kind(
    mode: StorageMode,
    byte_size: usize,
    inline_threshold: usize,
) -> StorageKind {
    match mode {
        StorageMode::Db => StorageKind::Db,
        StorageMode::Dir => StorageKind::Dir,
        StorageMode::Mixed => {
            if byte_size <= inline_threshold {
                StorageKind::Db
            } else {
                StorageKind::Dir
            }
        }
    }
}

pub fn build_thumb_rel_path(sha256: &str, max_size: u32, fmt: ThumbFormat) -> String {
    assert!(sha256.len() >= 4, "sha256 must be at least 4 characters");
    let shard1 = &sha256[0..2];
    let shard2 = &sha256[2..4];
    format!(
        "{max_size}/{}/{shard1}/{shard2}/{sha256}.{}",
        fmt.as_str(),
        fmt.extension()
    )
}

pub fn resolve_external_path(data_dir: &str, rel_path: &str) -> String {
    Path::new(data_dir)
        .join(rel_path)
        .to_string_lossy()
        .into_owned()
}

pub fn write_file_atomic(dest_path: &str, data: &[u8]) -> std::io::Result<()> {
    let dest = Path::new(dest_path);
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            fs::create_dir_all(parent)?;
        }
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = format!("{dest_path}.tmp.{}.{seq}", std::process::id());
    if let Err(err) = fs::write(&tmp_path, data) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp_path, dest) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

pub fn remove_external_file(full_path: &str) -> std::io::Result<bool> {
    let p = Path::new(full_path);
    if !p.exists() {
        return Ok(false);
    }
    fs::remove_file(p)?;
    Ok(true)
}

pub fn remove_external_rel_paths(data_dir: &str, rel_paths: &[String]) -> ExternalRemoveSummary {
    let mut summary = ExternalRemoveSummary::default();
    for rel in rel_paths {
        let full = resolve_external_path(data_dir, rel);
        let p = Path::new(&full);
        if !p.exists() {
            summary.missing_files += 1;
            continue;
        }
        let fsize = fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        if let Ok(true) = remove_external_file(&full) {
            summary.freed_bytes += fsize;
            summary.removed_files += 1;
            if let Some(parent) = p.parent() {
                summary.removed_dirs += prune_empty_parent_dirs(parent, Path::new(data_dir));
            }
        }
    }
    summary
}

pub fn prune_empty_parent_dirs(start_dir: &Path, stop_at_dir: &Path) -> usize {
    let norm_stop = normalize_path(stop_at_dir);
    let mut current = normalize_path(start_dir);
    let mut removed = 0usize;

    while current != norm_stop && current.starts_with(&norm_stop) {
        if !current.exists() || !is_dir_empty(&current) {
            break;
        }
        if fs::remove_dir(&current).is_err() {
            break;
        }
        removed += 1;
        let Some(parent) = current.parent() else {
            break;
        };
        let next = parent.to_path_buf();
        if next == current {
            break;
        }
        current = next;
    }
    removed
}

fn normalize_path(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn is_dir_empty(dir: &Path) -> bool {
    fs::read_dir(dir)
        .map(|mut it| it.next().is_none())
        .unwrap_or(false)
}
