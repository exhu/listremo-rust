use std::collections::{HashMap, HashSet};

use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};

use crate::thumb::model::{
    parse_storage_kind, parse_thumb_format, StorageFilter, StorageKind, ThumbDeleteFilter,
    ThumbDeletePlan, ThumbDeleteResult, ThumbExisting, ThumbFormat, ThumbKey, ThumbRecord,
    ThumbStats, ThumbStatsRow, DEFAULT_THUMB_SIZE,
};

#[derive(Debug, Clone, Default)]
pub struct ThumbQuery {
    pub sha256: String,
    pub max_size: u32,
    pub has_size: bool,
    pub format: Option<ThumbFormat>,
}

#[derive(Debug, Clone, Copy)]
pub struct ThumbVariant {
    pub max_size: u32,
    pub format: ThumbFormat,
}

pub fn pick_best_thumb_variant(variants: &[ThumbVariant], target_size: u32) -> ThumbVariant {
    assert!(!variants.is_empty(), "variants cannot be empty");
    let mut best = variants[0];
    for &cand in &variants[1..] {
        if is_better_variant(cand, best, target_size) {
            best = cand;
        }
    }
    best
}

fn is_better_variant(cand: ThumbVariant, best: ThumbVariant, target_size: u32) -> bool {
    let cand_dist = cand.max_size.abs_diff(target_size);
    let best_dist = best.max_size.abs_diff(target_size);
    if cand_dist != best_dist {
        return cand_dist < best_dist;
    }
    if cand.max_size != best.max_size {
        return cand.max_size > best.max_size;
    }
    cand.format.rank() < best.format.rank()
}

pub struct ThumbRepository<'a> {
    conn: &'a Connection,
}

impl<'a> ThumbRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn get_thumbnail(&self, key: &ThumbKey) -> rusqlite::Result<Option<ThumbRecord>> {
        self.conn
            .query_row(
                "SELECT sha256, max_size, format, width, height, byte_size,
                        quality, storage_kind, rel_path, data, created_at
                 FROM thumbnails
                 WHERE sha256 = ?1 AND max_size = ?2 AND format = ?3
                 LIMIT 1;",
                params![key.sha256, key.max_size as i64, key.format.as_str()],
                |row| {
                    let fmt_str: String = row.get(2)?;
                    let kind_str: String = row.get(7)?;
                    let format = parse_thumb_format(&fmt_str).unwrap_or(ThumbFormat::Webp);
                    let storage_kind = parse_storage_kind(&kind_str).unwrap_or(StorageKind::Db);
                    let rel_path: Option<String> = row.get(8)?;
                    let data: Option<Vec<u8>> = row.get(9)?;
                    Ok(ThumbRecord {
                        sha256: row.get(0)?,
                        max_size: row.get::<_, i64>(1)? as u32,
                        format,
                        width: row.get::<_, i64>(3)? as u32,
                        height: row.get::<_, i64>(4)? as u32,
                        byte_size: row.get::<_, i64>(5)? as u64,
                        quality: row.get::<_, i64>(6)? as u32,
                        storage_kind,
                        rel_path,
                        data: data.unwrap_or_default(),
                        created_at: row.get(10)?,
                    })
                },
            )
            .optional()
    }

    pub fn load_matching_hashes(&self, filter: &ThumbQuery) -> rusqlite::Result<HashSet<String>> {
        let mut sql = String::from("SELECT DISTINCT sha256 FROM thumbnails WHERE 1 = 1");
        let mut binds: Vec<Value> = Vec::new();
        if filter.has_size {
            sql.push_str(" AND max_size = ?");
            binds.push(Value::Integer(filter.max_size as i64));
        }
        if let Some(fmt) = filter.format {
            sql.push_str(" AND format = ?");
            binds.push(Value::Text(fmt.as_str().to_string()));
        }
        sql.push(';');
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(binds), |r| r.get::<_, String>(0))?;
        let mut set = HashSet::new();
        for item in rows {
            set.insert(item?);
        }
        Ok(set)
    }

    pub fn find_best_thumbnail(&self, query: &ThumbQuery) -> rusqlite::Result<Option<ThumbRecord>> {
        if query.has_size {
            if let Some(fmt) = query.format {
                let key = ThumbKey {
                    sha256: query.sha256.clone(),
                    max_size: query.max_size,
                    format: fmt,
                };
                return self.get_thumbnail(&key);
            }
        }
        let variants = self.list_variants(query)?;
        if variants.is_empty() {
            return Ok(None);
        }
        let target = if query.has_size {
            query.max_size
        } else {
            DEFAULT_THUMB_SIZE
        };
        let best = pick_best_thumb_variant(&variants, target);
        let key = ThumbKey {
            sha256: query.sha256.clone(),
            max_size: best.max_size,
            format: best.format,
        };
        self.get_thumbnail(&key)
    }

    pub fn load_all_existing(&self) -> rusqlite::Result<HashMap<ThumbKey, ThumbExisting>> {
        let mut stmt = self
            .conn
            .prepare("SELECT sha256, max_size, format, storage_kind, rel_path FROM thumbnails;")?;
        let rows = stmt.query_map([], |row| {
            let sha256: String = row.get(0)?;
            let max_size = row.get::<_, i64>(1)? as u32;
            let fmt_str: String = row.get(2)?;
            let kind_str: String = row.get(3)?;
            let rel_path: Option<String> = row.get(4)?;
            Ok((sha256, max_size, fmt_str, kind_str, rel_path))
        })?;
        let mut map = HashMap::new();
        for item in rows {
            let (sha256, max_size, fmt_str, kind_str, rel_path) = item?;
            let (Some(format), Some(storage_kind)) =
                (parse_thumb_format(&fmt_str), parse_storage_kind(&kind_str))
            else {
                continue;
            };
            let key = ThumbKey {
                sha256,
                max_size,
                format,
            };
            map.insert(
                key.clone(),
                ThumbExisting {
                    key,
                    storage_kind,
                    rel_path: rel_path.unwrap_or_default(),
                },
            );
        }
        Ok(map)
    }

    pub fn upsert_batch(&self, records: &[ThumbRecord]) -> rusqlite::Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO thumbnails (
                    sha256, max_size, format, width, height, byte_size,
                    quality, storage_kind, rel_path, data, created_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                ON CONFLICT(sha256, max_size, format) DO UPDATE SET
                    width = excluded.width,
                    height = excluded.height,
                    byte_size = excluded.byte_size,
                    quality = excluded.quality,
                    storage_kind = excluded.storage_kind,
                    rel_path = excluded.rel_path,
                    data = excluded.data,
                    created_at = excluded.created_at;",
            )?;
            for rec in records {
                let (rel_path, data): (Option<&str>, Option<&[u8]>) = match rec.storage_kind {
                    StorageKind::Dir => (rec.rel_path.as_deref(), None),
                    StorageKind::Db => (None, Some(&rec.data)),
                };
                stmt.execute(params![
                    rec.sha256,
                    rec.max_size as i64,
                    rec.format.as_str(),
                    rec.width as i64,
                    rec.height as i64,
                    rec.byte_size as i64,
                    rec.quality as i64,
                    rec.storage_kind.as_str(),
                    rel_path,
                    data,
                    rec.created_at,
                ])?;
            }
        }
        tx.commit()
    }

    pub fn delete_by_keys(&self, keys: &[ThumbKey]) -> rusqlite::Result<()> {
        if keys.is_empty() {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare(
                "DELETE FROM thumbnails WHERE sha256 = ?1 AND max_size = ?2 AND format = ?3;",
            )?;
            for key in keys {
                stmt.execute(params![key.sha256, key.max_size as i64, key.format.as_str()])?;
            }
        }
        tx.commit()
    }

    pub fn plan_delete(&self, filter: &ThumbDeleteFilter) -> rusqlite::Result<ThumbDeletePlan> {
        let (where_sql, binds) = build_delete_where(filter, false);
        let sql = format!(
            "SELECT storage_kind, COUNT(*), COALESCE(SUM(byte_size), 0)
             FROM thumbnails WHERE {where_sql} GROUP BY storage_kind;"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(binds), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)? as u64,
                row.get::<_, i64>(2)? as u64,
            ))
        })?;
        let mut plan = ThumbDeletePlan::default();
        for item in rows {
            let (kind_str, count, bytes) = item?;
            match parse_storage_kind(&kind_str) {
                Some(StorageKind::Db) => {
                    plan.db_count = count;
                    plan.db_bytes = bytes;
                }
                Some(StorageKind::Dir) => {
                    plan.dir_count = count;
                    plan.dir_bytes = bytes;
                }
                None => {}
            }
        }
        Ok(plan)
    }

    pub fn delete_by_filter(
        &self,
        filter: &ThumbDeleteFilter,
    ) -> rusqlite::Result<ThumbDeleteResult> {
        let tx = self.conn.unchecked_transaction()?;
        let mut result = ThumbDeleteResult::default();
        if filter.storage != StorageFilter::Db {
            let (path_where, path_binds) = build_delete_where(filter, true);
            let path_sql = format!("SELECT rel_path FROM thumbnails WHERE {path_where};");
            let mut stmt = tx.prepare(&path_sql)?;
            let rows = stmt.query_map(params_from_iter(path_binds), |r| r.get::<_, String>(0))?;
            result.external_rel_paths = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        }
        let (del_where, del_binds) = build_delete_where(filter, false);
        let del_sql = format!("DELETE FROM thumbnails WHERE {del_where};");
        let changed = tx.execute(&del_sql, params_from_iter(del_binds))?;
        result.removed_rows = changed as u64;
        tx.commit()?;
        Ok(result)
    }

    pub fn list_all_external_paths(&self) -> rusqlite::Result<HashSet<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT rel_path FROM thumbnails WHERE storage_kind = 'dir';")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut set = HashSet::new();
        for item in rows {
            set.insert(item?);
        }
        Ok(set)
    }

    pub fn collect_stats(&self) -> rusqlite::Result<ThumbStats> {
        let mut stmt = self.conn.prepare(
            "SELECT max_size, format, storage_kind, COUNT(*), SUM(byte_size)
             FROM thumbnails
             GROUP BY max_size, format, storage_kind
             ORDER BY max_size ASC, format ASC, storage_kind ASC;",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)? as u32,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)? as u64,
                row.get::<_, i64>(4)? as u64,
            ))
        })?;
        let mut stats = ThumbStats::default();
        for item in rows {
            let (max_size, fmt_str, kind_str, count, total_bytes) = item?;
            let (Some(format), Some(storage_kind)) =
                (parse_thumb_format(&fmt_str), parse_storage_kind(&kind_str))
            else {
                continue;
            };
            stats.total_count += count;
            match storage_kind {
                StorageKind::Db => {
                    stats.db_count += count;
                    stats.db_bytes += total_bytes;
                }
                StorageKind::Dir => {
                    stats.dir_count += count;
                    stats.dir_bytes += total_bytes;
                }
            }
            stats.rows.push(ThumbStatsRow {
                max_size,
                format,
                storage_kind,
                count,
                total_bytes,
            });
        }
        Ok(stats)
    }

    pub fn vacuum(&self) -> rusqlite::Result<()> {
        self.conn.execute_batch("VACUUM;")
    }

    fn list_variants(&self, query: &ThumbQuery) -> rusqlite::Result<Vec<ThumbVariant>> {
        let mut sql = String::from("SELECT max_size, format FROM thumbnails WHERE sha256 = ?");
        let mut binds: Vec<Value> = vec![Value::Text(query.sha256.clone())];
        if query.has_size {
            sql.push_str(" AND max_size = ?");
            binds.push(Value::Integer(query.max_size as i64));
        }
        if let Some(fmt) = query.format {
            sql.push_str(" AND format = ?");
            binds.push(Value::Text(fmt.as_str().to_string()));
        }
        sql.push(';');
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(binds), |row| {
            Ok((row.get::<_, i64>(0)? as u32, row.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for item in rows {
            let (max_size, fmt_str) = item?;
            if let Some(format) = parse_thumb_format(&fmt_str) {
                out.push(ThumbVariant { max_size, format });
            }
        }
        Ok(out)
    }
}

fn build_delete_where(filter: &ThumbDeleteFilter, external_only: bool) -> (String, Vec<Value>) {
    let mut clauses = Vec::new();
    let mut binds = Vec::new();
    if !filter.sizes.is_empty() {
        let placeholders = vec!["?"; filter.sizes.len()].join(",");
        clauses.push(format!("max_size IN ({placeholders})"));
        for &s in &filter.sizes {
            binds.push(Value::Integer(s as i64));
        }
    }
    if !filter.formats.is_empty() {
        let placeholders = vec!["?"; filter.formats.len()].join(",");
        clauses.push(format!("format IN ({placeholders})"));
        for &f in &filter.formats {
            binds.push(Value::Text(f.as_str().to_string()));
        }
    }
    if external_only {
        clauses.push("storage_kind = 'dir'".to_string());
    } else if filter.storage != StorageFilter::All {
        clauses.push("storage_kind = ?".to_string());
        binds.push(Value::Text(filter.storage.as_str().to_string()));
    }
    if clauses.is_empty() {
        ("1 = 1".to_string(), binds)
    } else {
        (clauses.join(" AND "), binds)
    }
}
