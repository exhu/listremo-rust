use std::collections::{HashMap, HashSet};
use std::path::Path;

use rusqlite::Connection;

use crate::db::connection::{has_table, open_read_only_database, read_db_schema_version};
use crate::db::repo::{EntryRepository, ListEntriesFilter, RootRepository};
use crate::model::{Entry, EntryType, Root, TargetSpec, EMPTY_HASH};
use crate::thumb::model::{is_supported_media_name, MediaFilter, ThumbCandidate, ThumbSourceFile};
use crate::SCHEMA_VERSION;

pub fn open_catalog_read_only(
    catalog_db_path: &str,
    busy_timeout_ms: u32,
) -> Result<Connection, String> {
    if catalog_db_path.is_empty() || !Path::new(catalog_db_path).exists() {
        return Err(format!("Catalog database does not exist: {catalog_db_path}"));
    }
    let conn = open_read_only_database(catalog_db_path, busy_timeout_ms)
        .map_err(|e| format!("Failed to open catalog database: {e}"))?;
    if !has_table(&conn, "roots").map_err(|e| e.to_string())?
        || !has_table(&conn, "entries").map_err(|e| e.to_string())?
    {
        return Err("Catalog database is missing required tables ('roots', 'entries').".to_string());
    }
    let ver = read_db_schema_version(&conn).map_err(|e| e.to_string())?;
    if ver != SCHEMA_VERSION {
        eprintln!(
            "Warning: Catalog DB schema version ({ver}) differs from expected ({SCHEMA_VERSION})."
        );
    }
    Ok(conn)
}

pub fn load_all_catalog_hashes(conn: &Connection) -> Result<HashSet<String>, String> {
    let mut stmt = conn
        .prepare("SELECT DISTINCT sha256 FROM entries WHERE is_dir = 0 AND sha256 != ?1;")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([EMPTY_HASH], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    let mut set = HashSet::new();
    for item in rows {
        set.insert(item.map_err(|e| e.to_string())?);
    }
    Ok(set)
}

pub fn load_catalog_paths_for_hashes(
    conn: &Connection,
    hashes: &HashSet<String>,
) -> Result<Vec<String>, String> {
    if hashes.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = conn
        .prepare(
            "SELECT r.name, e.rel_path, e.sha256
             FROM entries e
             JOIN roots r ON r.id = e.root_id
             WHERE e.is_dir = 0 AND e.sha256 != ?1
             ORDER BY r.name ASC, e.rel_path ASC;",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([EMPTY_HASH], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for item in rows {
        let (rname, rel_path, sha) = item.map_err(|e| e.to_string())?;
        if hashes.contains(&sha) {
            out.push(format!("{rname}:/{rel_path}"));
        }
    }
    Ok(out)
}

pub fn load_thumb_candidates(
    conn: &Connection,
    all: bool,
    targets: &[String],
    use_glob: bool,
    media_filter: MediaFilter,
) -> Result<Vec<ThumbCandidate>, String> {
    let root_repo = RootRepository::new(conn);
    let entry_repo = EntryRepository::new(conn);

    let all_roots = root_repo.list_all_roots().map_err(|e| e.to_string())?;
    let root_map: HashMap<i64, Root> = all_roots.iter().map(|r| (r.id, r.clone())).collect();

    let mut entries: Vec<Entry> = Vec::new();
    if all {
        let ids: Vec<i64> = all_roots.iter().map(|r| r.id).collect();
        let filter = ListEntriesFilter {
            type_filter: EntryType::File,
            ..Default::default()
        };
        entries = entry_repo
            .list_entries(&ids, &filter)
            .map_err(|e| e.to_string())?;
    } else {
        for raw in targets {
            let spec = TargetSpec::parse(raw, use_glob);
            let matched = root_repo
                .find_roots_matching(&spec.root_name, use_glob)
                .map_err(|e| e.to_string())?;
            if matched.is_empty() {
                return Err(format!("No roots matching '{raw}'."));
            }
            let ids: Vec<i64> = matched.iter().map(|r| r.id).collect();
            let filter = ListEntriesFilter {
                subpath: spec.has_subpath.then_some(spec.subpath),
                type_filter: EntryType::File,
                use_glob,
                ..Default::default()
            };
            entries.extend(
                entry_repo
                    .list_entries(&ids, &filter)
                    .map_err(|e| e.to_string())?,
            );
        }
    }

    let mut by_sha: HashMap<String, Vec<ThumbSourceFile>> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for e in entries {
        if e.sha256.is_empty() || e.sha256 == EMPTY_HASH {
            continue;
        }
        if !is_supported_media_name(&e.name, media_filter) {
            continue;
        }
        let Some(root) = root_map.get(&e.root_id) else {
            continue;
        };
        let full_path = Path::new(&root.path)
            .join(&e.rel_path)
            .to_string_lossy()
            .into_owned();
        let sources = by_sha.entry(e.sha256.clone()).or_insert_with(|| {
            order.push(e.sha256.clone());
            Vec::new()
        });
        sources.push(ThumbSourceFile {
            full_path,
            size: e.size,
            mtime: e.mtime,
        });
    }

    Ok(order
        .into_iter()
        .map(|sha256| {
            let sources = by_sha.remove(&sha256).unwrap_or_default();
            ThumbCandidate { sha256, sources }
        })
        .collect())
}
