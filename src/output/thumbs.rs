use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use rusqlite::Connection;

use crate::model::EMPTY_HASH;
use crate::output::options::OutputThumbOptions;
use crate::thumb::db::connection::open_thumbs_database_read_only;
use crate::thumb::db::repo::{ThumbQuery, ThumbRepository};
use crate::thumb::model::{StorageKind, ThumbRecord};
use crate::thumb::storage::{resolve_external_path, write_file_atomic};
use crate::THUMB_SCHEMA_VERSION;

#[derive(Debug, Clone)]
pub struct ExportedThumb {
    pub href: String,
    pub width: u32,
    pub height: u32,
}

pub fn resolve_html_thumb_dir(html_output_path: &str) -> String {
    let p = Path::new(html_output_path);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| html_output_path.to_string());
    let dir_name = format!("{stem}_img");
    match p.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            parent.join(dir_name).to_string_lossy().into_owned()
        }
        _ => dir_name,
    }
}

pub fn resolve_html_thumb_dir_href(thumb_dir: &str) -> String {
    let name = Path::new(thumb_dir)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| thumb_dir.to_string());
    url_encode_component(&name)
}

fn url_encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

pub struct HtmlThumbExporter {
    conn: Connection,
    opts: OutputThumbOptions,
    export_dir: String,
    export_dir_href: String,
    available_hashes: HashSet<String>,
    cache: HashMap<String, Option<ExportedThumb>>,
    warned_missing: HashSet<String>,
    count: usize,
}

impl HtmlThumbExporter {
    pub fn open(opts: &OutputThumbOptions, html_output_path: &str) -> Result<Self, String> {
        let (conn, db_ver) =
            open_thumbs_database_read_only(&opts.thumbs_db_path, opts.busy_timeout_ms)?;
        if db_ver != THUMB_SCHEMA_VERSION {
            eprintln!(
                "Warning: Thumbnail DB schema version ({db_ver}) differs from expected ({THUMB_SCHEMA_VERSION})."
            );
        }
        let export_dir = resolve_html_thumb_dir(html_output_path);
        let export_dir_href = resolve_html_thumb_dir_href(&export_dir);
        let filter = ThumbQuery {
            sha256: String::new(),
            max_size: opts.size,
            has_size: opts.has_size,
            format: opts.format,
        };
        let available_hashes = ThumbRepository::new(&conn)
            .load_matching_hashes(&filter)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            conn,
            opts: opts.clone(),
            export_dir,
            export_dir_href,
            available_hashes,
            cache: HashMap::new(),
            warned_missing: HashSet::new(),
            count: 0,
        })
    }

    pub fn try_export(&mut self, sha256: &str) -> Option<ExportedThumb> {
        if sha256.is_empty() || sha256 == EMPTY_HASH {
            return None;
        }
        if let Some(cached) = self.cache.get(sha256) {
            return cached.clone();
        }
        if !self.available_hashes.contains(sha256) {
            self.cache.insert(sha256.to_string(), None);
            return None;
        }
        let query = ThumbQuery {
            sha256: sha256.to_string(),
            max_size: self.opts.size,
            has_size: self.opts.has_size,
            format: self.opts.format,
        };
        let rec = ThumbRepository::new(&self.conn)
            .find_best_thumbnail(&query)
            .ok()
            .flatten();
        let Some(rec) = rec else {
            self.cache.insert(sha256.to_string(), None);
            return None;
        };
        let Some(bytes) = self.read_thumb_bytes(&rec) else {
            self.cache.insert(sha256.to_string(), None);
            return None;
        };
        let file_name = format!("{sha256}.{}", rec.format.extension());
        let dest_path = Path::new(&self.export_dir)
            .join(&file_name)
            .to_string_lossy()
            .into_owned();
        if let Err(err) = write_file_atomic(&dest_path, &bytes) {
            eprintln!("Warning: Failed to export thumbnail '{dest_path}': {err}");
            self.cache.insert(sha256.to_string(), None);
            return None;
        }
        let exported = ExportedThumb {
            href: format!("{}/{}", self.export_dir_href, file_name),
            width: rec.width,
            height: rec.height,
        };
        self.cache.insert(sha256.to_string(), Some(exported.clone()));
        self.count += 1;
        Some(exported)
    }

    pub fn exported_count(&self) -> usize {
        self.count
    }

    pub fn export_directory(&self) -> &str {
        &self.export_dir
    }

    fn read_thumb_bytes(&mut self, rec: &ThumbRecord) -> Option<Vec<u8>> {
        if rec.storage_kind == StorageKind::Db {
            return Some(rec.data.clone());
        }
        let rel = rec.rel_path.as_deref()?;
        let src = resolve_external_path(&self.opts.data_dir, rel);
        if !Path::new(&src).exists() {
            if self.warned_missing.insert(rec.sha256.clone()) {
                eprintln!("Warning: External thumbnail file missing for {}: {src}", rec.sha256);
            }
            return None;
        }
        fs::read(&src).ok()
    }
}
