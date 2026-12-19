use rusqlite::Connection;

use crate::db::repo::{
    deduplicate_root_ids, EntryRepository, HashQueryFilter, ListEntriesFilter, RootRepository,
};
use crate::model::{group_duplicates, Entry, EntryType, Root, SortField, TargetSpec};
use crate::output::formatter::{output_duplicates, output_entries, output_unique};
use crate::output::options::OutputOptions;

pub fn handle_list(
    conn: &Connection,
    raw_targets: &[String],
    use_glob: bool,
    hash_pattern: Option<&str>,
    type_filter: EntryType,
    sort: SortField,
    opts: &OutputOptions,
) -> i32 {
    if raw_targets.is_empty() && hash_pattern.is_none() {
        eprintln!("Error: Specify at least one target or --hash <pattern>.");
        return 1;
    }

    let root_repo = RootRepository::new(conn);
    let entry_repo = EntryRepository::new(conn);

    let mut entries: Vec<Entry> = Vec::new();
    if raw_targets.is_empty() {
        let all_roots = match root_repo.list_all_roots() {
            Ok(r) => r,
            Err(err) => {
                eprintln!("Error: {err}");
                return 1;
            }
        };
        let ids = deduplicate_root_ids(&all_roots);
        let filter = ListEntriesFilter {
            subpath: None,
            type_filter,
            sort,
            use_glob,
            hash_pattern: hash_pattern.map(String::from),
        };
        match entry_repo.list_entries(&ids, &filter) {
            Ok(e) => entries = e,
            Err(err) => {
                eprintln!("Error: {err}");
                return 1;
            }
        }
    } else {
        for raw in raw_targets {
            let spec = TargetSpec::parse(raw, use_glob);
            let matched = match root_repo.find_roots_matching(&spec.root_name, use_glob) {
                Ok(r) if !r.is_empty() => r,
                Ok(_) => {
                    eprintln!("Error: No roots matching '{raw}'.");
                    return 1;
                }
                Err(err) => {
                    eprintln!("Error: {err}");
                    return 1;
                }
            };
            let ids = deduplicate_root_ids(&matched);
            let filter = ListEntriesFilter {
                subpath: spec.has_subpath.then_some(spec.subpath),
                type_filter,
                sort,
                use_glob,
                hash_pattern: hash_pattern.map(String::from),
            };
            match entry_repo.list_entries(&ids, &filter) {
                Ok(e) => entries.extend(e),
                Err(err) => {
                    eprintln!("Error: {err}");
                    return 1;
                }
            }
        }
    }

    match output_entries(&entries, opts) {
        Ok(()) => 0,
        Err(msg) => {
            eprintln!("Error: {msg}");
            1
        }
    }
}

pub fn handle_duplicates(
    conn: &Connection,
    raw_targets: &[String],
    use_glob: bool,
    type_filter: EntryType,
    skip_empty: bool,
    opts: &OutputOptions,
) -> i32 {
    let (ids, targets) = match resolve_hash_query_scope(conn, raw_targets, use_glob) {
        Ok(v) => v,
        Err(msg) => {
            eprintln!("Error: {msg}");
            return 1;
        }
    };
    let filter = HashQueryFilter {
        targets,
        type_filter,
        skip_empty,
        use_glob,
    };
    match EntryRepository::new(conn).find_duplicates(&ids, &filter) {
        Ok(entries) => {
            let groups = group_duplicates(&entries);
            match output_duplicates(&groups, opts) {
                Ok(()) => 0,
                Err(msg) => {
                    eprintln!("Error: {msg}");
                    1
                }
            }
        }
        Err(err) => {
            eprintln!("Error: {err}");
            1
        }
    }
}

pub fn handle_unique(
    conn: &Connection,
    raw_targets: &[String],
    use_glob: bool,
    type_filter: EntryType,
    skip_empty: bool,
    opts: &OutputOptions,
) -> i32 {
    let (ids, targets) = match resolve_hash_query_scope(conn, raw_targets, use_glob) {
        Ok(v) => v,
        Err(msg) => {
            eprintln!("Error: {msg}");
            return 1;
        }
    };
    let filter = HashQueryFilter {
        targets,
        type_filter,
        skip_empty,
        use_glob,
    };
    match EntryRepository::new(conn).find_unique(&ids, &filter) {
        Ok(entries) => match output_unique(&entries, opts) {
            Ok(()) => 0,
            Err(msg) => {
                eprintln!("Error: {msg}");
                1
            }
        },
        Err(err) => {
            eprintln!("Error: {err}");
            1
        }
    }
}

fn resolve_hash_query_scope(
    conn: &Connection,
    raw_targets: &[String],
    use_glob: bool,
) -> Result<(Vec<i64>, Vec<TargetSpec>), String> {
    let root_repo = RootRepository::new(conn);
    if raw_targets.is_empty() {
        let all = root_repo.list_all_roots().map_err(|e| e.to_string())?;
        return Ok((deduplicate_root_ids(&all), Vec::new()));
    }
    let mut roots: Vec<Root> = Vec::new();
    let mut targets: Vec<TargetSpec> = Vec::new();
    for raw in raw_targets {
        let spec = TargetSpec::parse(raw, use_glob);
        let matched = root_repo
            .find_roots_matching(&spec.root_name, use_glob)
            .map_err(|e| e.to_string())?;
        if matched.is_empty() {
            return Err(format!("No roots matching '{raw}'."));
        }
        roots.extend(matched);
        targets.push(spec);
    }
    Ok((deduplicate_root_ids(&roots), targets))
}
