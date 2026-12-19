use std::collections::{HashMap, HashSet};

use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};

use crate::db::sql::{
    build_entry_sort_sql, build_entry_upsert_sql, build_pattern_match_sql, build_subpath_sql,
    build_type_filter_sql, subpath_bind_values, ENTRY_SELECT_SQL,
};
use crate::model::{
    check_root_name_error, check_root_path_error, derive_entry_path, Entry, EntryType, Root,
    RootSummary, SortField, TargetSpec, EMPTY_HASH,
};
use crate::os::current_unix_time;
use crate::pattern::{user_pattern_to_like, NamePattern};

#[derive(Debug, Clone)]
pub struct CachedFileEntry {
    pub size: u64,
    pub mtime: i64,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct SyncSaveParams {
    pub root_id: i64,
    pub timestamp: i64,
    pub free_space: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct ListEntriesFilter {
    pub subpath: Option<String>,
    pub type_filter: EntryType,
    pub sort: SortField,
    pub use_glob: bool,
    pub hash_pattern: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct HashQueryFilter {
    pub targets: Vec<TargetSpec>,
    pub type_filter: EntryType,
    pub skip_empty: bool,
    pub use_glob: bool,
}

pub struct RootRepository<'a> {
    conn: &'a Connection,
}

impl<'a> RootRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn add_root(&self, name: &str, path: &str) -> Result<i64, String> {
        if let Some(err) = check_root_name_error(name) {
            return Err(err.to_string());
        }
        if let Some(err) = check_root_path_error(path) {
            return Err(err.to_string());
        }
        let now = current_unix_time();
        self.conn
            .execute(
                "INSERT INTO roots (name, path, created_at) VALUES (?1, ?2, ?3);",
                params![name, path, now],
            )
            .map_err(|e| e.to_string())?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn insert_imported_root(&self, src: &Root) -> Result<i64, String> {
        if let Some(err) = check_root_name_error(&src.name) {
            return Err(err.to_string());
        }
        if let Some(err) = check_root_path_error(&src.path) {
            return Err(err.to_string());
        }
        let last_sync = src.has_last_sync.then_some(src.last_sync);
        let free_space = src.has_free_space.then_some(src.free_space as i64);
        self.conn
            .execute(
                "INSERT INTO roots (name, path, created_at, last_sync, free_space)
                 VALUES (?1, ?2, ?3, ?4, ?5);",
                params![src.name, src.path, src.created_at, last_sync, free_space],
            )
            .map_err(|e| e.to_string())?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_imported_root(&self, target_root_id: i64, src: &Root) -> Result<(), String> {
        if let Some(err) = check_root_path_error(&src.path) {
            return Err(err.to_string());
        }
        let last_sync = src.has_last_sync.then_some(src.last_sync);
        let free_space = src.has_free_space.then_some(src.free_space as i64);
        self.conn
            .execute(
                "UPDATE roots SET path = ?1, last_sync = ?2, free_space = ?3 WHERE id = ?4;",
                params![src.path, last_sync, free_space, target_root_id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn remove_root(&self, name: &str) -> rusqlite::Result<bool> {
        let changed = self
            .conn
            .execute("DELETE FROM roots WHERE name = ?1;", [name])?;
        Ok(changed > 0)
    }

    pub fn set_path(&self, name: &str, new_path: &str) -> Result<bool, String> {
        if let Some(err) = check_root_path_error(new_path) {
            return Err(err.to_string());
        }
        let changed = self
            .conn
            .execute(
                "UPDATE roots SET path = ?1 WHERE name = ?2;",
                params![new_path, name],
            )
            .map_err(|e| e.to_string())?;
        Ok(changed > 0)
    }

    pub fn find_by_name(&self, name: &str) -> rusqlite::Result<Option<Root>> {
        self.conn
            .query_row(
                "SELECT id, name, path, created_at, last_sync, free_space FROM roots WHERE name = ?1;",
                [name],
                read_root_row,
            )
            .optional()
    }

    pub fn find_roots_matching(&self, pattern: &str, use_glob: bool) -> rusqlite::Result<Vec<Root>> {
        let pat = NamePattern::new(pattern, use_glob);
        if !pat.is_wildcard() {
            return Ok(self.find_by_name(pattern)?.into_iter().collect());
        }
        let sql = format!(
            "SELECT id, name, path, created_at, last_sync, free_space FROM roots
             WHERE {} ORDER BY name ASC;",
            build_pattern_match_sql("name", use_glob)
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([pat.to_sql_pattern()], read_root_row)?;
        rows.collect()
    }

    pub fn list_all_roots(&self) -> rusqlite::Result<Vec<Root>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, path, created_at, last_sync, free_space FROM roots ORDER BY name ASC;",
        )?;
        let rows = stmt.query_map([], read_root_row)?;
        rows.collect()
    }

    pub fn list_roots(&self, pattern: Option<&str>) -> rusqlite::Result<Vec<RootSummary>> {
        let mut sql = String::from(
            "SELECT r.id, r.name, r.path, r.created_at, r.last_sync, r.free_space,
                    COALESCE(SUM(CASE WHEN e.is_dir = 0 THEN 1 ELSE 0 END), 0) AS file_count,
                    COALESCE(SUM(CASE WHEN e.is_dir = 1 THEN 1 ELSE 0 END), 0) AS dir_count,
                    COALESCE(SUM(CASE WHEN e.is_dir = 0 THEN e.size ELSE 0 END), 0) AS total_size
             FROM roots r
             LEFT JOIN entries e ON e.root_id = r.id",
        );
        let mut binds: Vec<Value> = Vec::new();
        if let Some(p) = pattern.filter(|p| !p.is_empty()) {
            sql.push_str(" WHERE r.name LIKE ? ESCAPE '\\'");
            binds.push(Value::Text(user_pattern_to_like(p)));
        }
        sql.push_str(" GROUP BY r.id ORDER BY r.name ASC;");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(binds), |row| {
            let root = read_root_row(row)?;
            Ok(RootSummary {
                root,
                file_count: row.get::<_, i64>(6)? as u64,
                dir_count: row.get::<_, i64>(7)? as u64,
                total_size: row.get::<_, i64>(8)? as u64,
            })
        })?;
        rows.collect()
    }

    pub fn list_ignore_patterns(&self, root_id: i64) -> rusqlite::Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT pattern FROM root_ignores WHERE root_id = ?1 ORDER BY id ASC;",
        )?;
        let rows = stmt.query_map([root_id], |r| r.get(0))?;
        rows.collect()
    }

    pub fn add_ignore_patterns(
        &self,
        root_id: i64,
        patterns: &[String],
    ) -> rusqlite::Result<Vec<String>> {
        let tx = self.conn.unchecked_transaction()?;
        let mut added = Vec::new();
        {
            let mut stmt = tx.prepare(
                "INSERT OR IGNORE INTO root_ignores (root_id, pattern) VALUES (?1, ?2);",
            )?;
            for pat in patterns {
                let changed = stmt.execute(params![root_id, pat])?;
                if changed > 0 {
                    added.push(pat.clone());
                }
            }
        }
        tx.commit()?;
        Ok(added)
    }

    pub fn clear_ignore_patterns(&self, root_id: i64) -> rusqlite::Result<Vec<String>> {
        let tx = self.conn.unchecked_transaction()?;
        let existing: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT pattern FROM root_ignores WHERE root_id = ?1 ORDER BY id ASC;",
            )?;
            let rows = stmt.query_map([root_id], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        if !existing.is_empty() {
            tx.execute("DELETE FROM root_ignores WHERE root_id = ?1;", [root_id])?;
        }
        tx.commit()?;
        Ok(existing)
    }
}

pub struct EntryRepository<'a> {
    conn: &'a Connection,
}

impl<'a> EntryRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn has_cataloged_entries(&self, root_id: i64) -> rusqlite::Result<bool> {
        let exists: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM entries WHERE root_id = ?1 LIMIT 1;",
                [root_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(exists.is_some())
    }

    pub fn get_file_entries_map(
        &self,
        root_id: i64,
    ) -> rusqlite::Result<HashMap<String, CachedFileEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT rel_path, size, mtime, sha256 FROM entries WHERE root_id = ?1 AND is_dir = 0;",
        )?;
        let rows = stmt.query_map([root_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                CachedFileEntry {
                    size: row.get::<_, i64>(1)? as u64,
                    mtime: row.get::<_, i64>(2)?,
                    sha256: row.get::<_, String>(3)?,
                },
            ))
        })?;
        let mut map = HashMap::new();
        for item in rows {
            let (k, v) = item?;
            map.insert(k, v);
        }
        Ok(map)
    }

    pub fn get_dir_mtimes_map(&self, root_id: i64) -> rusqlite::Result<HashMap<String, i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT rel_path, mtime FROM entries WHERE root_id = ?1 AND is_dir = 1;",
        )?;
        let rows = stmt.query_map([root_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        let mut map = HashMap::new();
        for item in rows {
            let (k, v) = item?;
            map.insert(k, v);
        }
        Ok(map)
    }

    pub fn list_entries_by_root_id(&self, root_id: i64) -> rusqlite::Result<Vec<Entry>> {
        let sql = format!(
            "{ENTRY_SELECT_SQL} WHERE e.root_id = ?1 ORDER BY e.rel_path ASC;"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([root_id], read_entry_row)?;
        rows.collect()
    }

    pub fn ensure_staging_table(&self) -> rusqlite::Result<()> {
        self.conn.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS sync_stage (
                root_id     INTEGER NOT NULL,
                rel_path    TEXT NOT NULL,
                parent_path TEXT,
                name        TEXT NOT NULL,
                is_dir      INTEGER NOT NULL,
                size        INTEGER NOT NULL,
                mtime       INTEGER NOT NULL,
                sha256      TEXT NOT NULL,
                PRIMARY KEY (root_id, rel_path)
            );",
        )
    }

    pub fn clear_staged_entries(&self, root_id: i64) -> rusqlite::Result<()> {
        if has_temp_table(self.conn, "sync_stage")? {
            self.conn
                .execute("DELETE FROM sync_stage WHERE root_id = ?1;", [root_id])?;
        }
        Ok(())
    }

    pub fn stage_batch(&self, entries: &[Entry]) -> rusqlite::Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        self.ensure_staging_table()?;
        let sql = build_entry_upsert_sql("sync_stage");
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare(&sql)?;
            for e in entries {
                bind_and_exec_entry_upsert(&mut stmt, e)?;
            }
        }
        tx.commit()
    }

    pub fn commit_sync(&self, params: &SyncSaveParams) -> rusqlite::Result<()> {
        self.ensure_staging_table()?;
        let tx = self.conn.unchecked_transaction()?;
        let upsert_sql = "INSERT INTO entries (root_id, rel_path, parent_path, name, is_dir, size, mtime, sha256)
            SELECT root_id, rel_path, parent_path, name, is_dir, size, mtime, sha256
            FROM sync_stage WHERE root_id = ?1
            ON CONFLICT(root_id, rel_path) DO UPDATE SET
              parent_path = excluded.parent_path,
              name = excluded.name,
              is_dir = excluded.is_dir,
              size = excluded.size,
              mtime = excluded.mtime,
              sha256 = excluded.sha256;";
        tx.execute(upsert_sql, [params.root_id])?;
        tx.execute(
            "DELETE FROM entries
             WHERE root_id = ?1
               AND NOT EXISTS (
                 SELECT 1 FROM sync_stage s
                 WHERE s.root_id = entries.root_id
                   AND s.rel_path = entries.rel_path
               );",
            [params.root_id],
        )?;
        tx.execute("DELETE FROM sync_stage WHERE root_id = ?1;", [params.root_id])?;
        update_root_sync_metadata(&tx, params)?;
        tx.commit()
    }

    pub fn save_sync_entries(
        &self,
        root_id: i64,
        entries: &[Entry],
        timestamp: i64,
    ) -> rusqlite::Result<()> {
        self.clear_staged_entries(root_id)?;
        self.stage_batch(entries)?;
        self.commit_sync(&SyncSaveParams {
            root_id,
            timestamp,
            free_space: None,
        })
    }

    pub fn upsert_entries_batch(&self, entries: &[Entry]) -> rusqlite::Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let sql = build_entry_upsert_sql("entries");
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare(&sql)?;
            for e in entries {
                bind_and_exec_entry_upsert(&mut stmt, e)?;
            }
        }
        tx.commit()
    }

    pub fn list_entries(
        &self,
        root_ids: &[i64],
        filter: &ListEntriesFilter,
    ) -> rusqlite::Result<Vec<Entry>> {
        if root_ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut sql = format!("{ENTRY_SELECT_SQL} WHERE ");
        let mut binds: Vec<Value> = Vec::new();
        append_root_id_in(&mut sql, &mut binds, "e.root_id", root_ids);
        sql.push_str(&build_type_filter_sql(filter.type_filter, "e."));
        if let Some(sub) = filter.subpath.as_deref().filter(|s| !s.is_empty()) {
            sql.push_str(" AND ");
            sql.push_str(&build_subpath_sql(sub, filter.use_glob, "e."));
            for v in subpath_bind_values(sub, filter.use_glob) {
                binds.push(Value::Text(v));
            }
        }
        if let Some(hp) = filter.hash_pattern.as_deref().filter(|s| !s.is_empty()) {
            sql.push_str(" AND e.sha256 LIKE ? ESCAPE '\\'");
            binds.push(Value::Text(user_pattern_to_like(hp)));
        }
        sql.push_str(&build_entry_sort_sql(filter.sort, root_ids.len() > 1));
        sql.push(';');

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(binds), read_entry_row)?;
        rows.collect()
    }

    pub fn find_duplicates(
        &self,
        root_ids: &[i64],
        filter: &HashQueryFilter,
    ) -> rusqlite::Result<Vec<Entry>> {
        self.run_hash_query(root_ids, filter, true)
    }

    pub fn find_unique(
        &self,
        root_ids: &[i64],
        filter: &HashQueryFilter,
    ) -> rusqlite::Result<Vec<Entry>> {
        self.run_hash_query(root_ids, filter, false)
    }

    fn run_hash_query(
        &self,
        root_ids: &[i64],
        filter: &HashQueryFilter,
        duplicates: bool,
    ) -> rusqlite::Result<Vec<Entry>> {
        if root_ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut scope_sql = String::new();
        let mut scope_binds: Vec<Value> = Vec::new();
        append_root_id_in(&mut scope_sql, &mut scope_binds, "e.root_id", root_ids);
        scope_sql.push_str(&build_type_filter_sql(filter.type_filter, "e."));
        if filter.skip_empty {
            scope_sql.push_str(&format!(" AND e.sha256 != '{EMPTY_HASH}'"));
        }

        let target_clauses = build_target_scope_sql(&filter.targets, filter.use_glob);
        if let Some((clause, t_binds)) = target_clauses {
            scope_sql.push_str(" AND (");
            scope_sql.push_str(&clause);
            scope_sql.push(')');
            scope_binds.extend(t_binds);
        }

        let having = if duplicates { "HAVING COUNT(*) > 1" } else { "HAVING COUNT(*) = 1" };
        let order = "ORDER BY e.size DESC, e.is_dir ASC, e.sha256 ASC, e.root_name ASC, e.rel_path ASC";

        let sql = format!(
            "WITH scoped AS (
                SELECT e.id, e.root_id, r.name AS root_name, e.rel_path,
                       e.is_dir, e.size, e.mtime, e.sha256
                FROM entries e
                JOIN roots r ON r.id = e.root_id
                WHERE {scope_sql}
            ),
            matching_keys AS (
                SELECT is_dir, size, sha256
                FROM scoped
                GROUP BY is_dir, size, sha256
                {having}
            )
            SELECT e.id, e.root_id, e.root_name, e.rel_path,
                   e.is_dir, e.size, e.mtime, e.sha256
            FROM scoped e
            JOIN matching_keys k
              ON k.is_dir = e.is_dir AND k.size = e.size AND k.sha256 = e.sha256
            {order};"
        );

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(scope_binds), read_entry_row)?;
        rows.collect()
    }
}

pub fn deduplicate_root_ids(roots: &[Root]) -> Vec<i64> {
    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    for r in roots {
        if seen.insert(r.id) {
            ids.push(r.id);
        }
    }
    ids
}

fn has_temp_table(conn: &Connection, name: &str) -> rusqlite::Result<bool> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sqlite_temp_master WHERE type = 'table' AND name = ?1 LIMIT 1;",
            [name],
            |r| r.get(0),
        )
        .optional()?;
    Ok(exists.is_some())
}

fn update_root_sync_metadata(conn: &Connection, params: &SyncSaveParams) -> rusqlite::Result<()> {
    match params.free_space {
        Some(fs) => {
            conn.execute(
                "UPDATE roots SET last_sync = ?1, free_space = ?2 WHERE id = ?3;",
                params![params.timestamp, fs as i64, params.root_id],
            )?;
        }
        None => {
            conn.execute(
                "UPDATE roots SET last_sync = ?1 WHERE id = ?2;",
                params![params.timestamp, params.root_id],
            )?;
        }
    }
    Ok(())
}

fn bind_and_exec_entry_upsert(stmt: &mut rusqlite::Statement<'_>, e: &Entry) -> rusqlite::Result<()> {
    let (derived_parent, derived_name) = derive_entry_path(&e.rel_path);
    let parent = if e.parent_path.is_some() {
        e.parent_path.as_deref()
    } else {
        derived_parent.as_deref()
    };
    let name = if e.name.is_empty() {
        derived_name.as_str()
    } else {
        e.name.as_str()
    };
    stmt.execute(params![
        e.root_id,
        e.rel_path,
        parent,
        name,
        if e.is_dir { 1i64 } else { 0i64 },
        e.size as i64,
        e.mtime,
        e.sha256,
    ])?;
    Ok(())
}

fn append_root_id_in(sql: &mut String, binds: &mut Vec<Value>, column: &str, ids: &[i64]) {
    sql.push_str(column);
    sql.push_str(" IN (");
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            sql.push(',');
        }
        sql.push('?');
        binds.push(Value::Integer(*id));
    }
    sql.push(')');
}

fn build_target_scope_sql(targets: &[TargetSpec], use_glob: bool) -> Option<(String, Vec<Value>)> {
    if targets.is_empty() {
        return None;
    }
    // If any target matches all roots without a subpath, no extra restriction needed.
    let all_wildcard = if use_glob { "*" } else { "%" };
    if targets
        .iter()
        .any(|t| t.root_name == all_wildcard && !t.has_subpath)
    {
        return None;
    }
    let mut parts = Vec::new();
    let mut binds = Vec::new();
    for t in targets {
        let r_pat = NamePattern::new(&t.root_name, use_glob);
        let r_cond = if r_pat.is_wildcard() {
            binds.push(Value::Text(r_pat.to_sql_pattern()));
            build_pattern_match_sql("r.name", use_glob)
        } else {
            binds.push(Value::Text(t.root_name.clone()));
            "r.name = ?".to_string()
        };
        if t.has_subpath {
            let sub_sql = build_subpath_sql(&t.subpath, use_glob, "e.");
            for v in subpath_bind_values(&t.subpath, use_glob) {
                binds.push(Value::Text(v));
            }
            parts.push(format!("({r_cond} AND {sub_sql})"));
        } else {
            parts.push(format!("({r_cond})"));
        }
    }
    Some((parts.join(" OR "), binds))
}

fn read_root_row(row: &Row<'_>) -> rusqlite::Result<Root> {
    let last_sync: Option<i64> = row.get(4)?;
    let free_space: Option<i64> = row.get(5)?;
    Ok(Root {
        id: row.get(0)?,
        name: row.get(1)?,
        path: row.get(2)?,
        created_at: row.get(3)?,
        last_sync: last_sync.unwrap_or(0),
        has_last_sync: last_sync.is_some(),
        free_space: free_space.unwrap_or(0) as u64,
        has_free_space: free_space.is_some(),
    })
}

fn read_entry_row(row: &Row<'_>) -> rusqlite::Result<Entry> {
    let id: i64 = row.get(0)?;
    let root_id: i64 = row.get(1)?;
    let root_name: String = row.get(2)?;
    let rel_path: String = row.get(3)?;
    let is_dir: bool = row.get::<_, i64>(4)? != 0;
    let size: u64 = row.get::<_, i64>(5)? as u64;
    let mtime: i64 = row.get(6)?;
    let sha256: String = row.get(7)?;
    let (parent_path, name) = derive_entry_path(&rel_path);
    Ok(Entry {
        id,
        root_id,
        root_name,
        rel_path,
        parent_path,
        name,
        is_dir,
        size,
        mtime,
        sha256,
    })
}
