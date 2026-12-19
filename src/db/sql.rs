use crate::model::{EntryType, SortField};
use crate::pattern::{
    escape_like_literal, is_wildcard, unescape_pattern_escapes, user_pattern_to_like,
};

pub const ENTRY_SELECT_SQL: &str = "
    SELECT e.id, e.root_id, r.name AS root_name, e.rel_path,
           e.is_dir, e.size, e.mtime, e.sha256
    FROM entries e
    JOIN roots r ON r.id = e.root_id
";

pub const ENTRY_COLUMNS_SQL: &str =
    "root_id, rel_path, parent_path, name, is_dir, size, mtime, sha256";

pub fn build_entry_upsert_sql(table_name: &str) -> String {
    format!(
        "INSERT INTO {table_name} ({ENTRY_COLUMNS_SQL}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(root_id, rel_path) DO UPDATE SET
           parent_path = excluded.parent_path,
           name = excluded.name,
           is_dir = excluded.is_dir,
           size = excluded.size,
           mtime = excluded.mtime,
           sha256 = excluded.sha256;"
    )
}

pub fn build_pattern_match_sql(column: &str, use_glob: bool) -> String {
    if use_glob {
        format!("{column} GLOB ?")
    } else {
        format!("{column} LIKE ? ESCAPE '\\'")
    }
}

pub fn build_type_filter_sql(type_filter: EntryType, entry_prefix: &str) -> String {
    match type_filter {
        EntryType::File => format!(" AND {entry_prefix}is_dir = 0"),
        EntryType::Dir => format!(" AND {entry_prefix}is_dir = 1"),
        EntryType::All => String::new(),
    }
}

pub fn build_subpath_sql(subpath: &str, use_glob: bool, entry_prefix: &str) -> String {
    let wildcard = is_wildcard(subpath, use_glob);
    let match_expr = build_pattern_match_sql(&format!("{entry_prefix}rel_path"), use_glob);
    if wildcard {
        match_expr
    } else {
        format!("({entry_prefix}rel_path = ? OR {match_expr})")
    }
}

pub fn build_entry_sort_sql(sort: SortField, include_root_name: bool) -> String {
    let root_order = if include_root_name { "r.name ASC, " } else { "" };
    match sort {
        SortField::Size => format!(" ORDER BY e.size DESC, {root_order}e.rel_path ASC"),
        SortField::Mtime => format!(" ORDER BY e.mtime DESC, {root_order}e.rel_path ASC"),
        SortField::Path => format!(" ORDER BY {root_order}e.rel_path ASC"),
    }
}

pub fn subpath_bind_values(subpath: &str, use_glob: bool) -> Vec<String> {
    let wildcard = is_wildcard(subpath, use_glob);
    if use_glob {
        if wildcard {
            vec![subpath.to_string()]
        } else {
            vec![subpath.to_string(), format!("{subpath}/*")]
        }
    } else if wildcard {
        vec![user_pattern_to_like(subpath)]
    } else {
        let unescaped = unescape_pattern_escapes(subpath);
        let prefix = format!("{}/%", escape_like_literal(&unescaped));
        vec![unescaped, prefix]
    }
}
