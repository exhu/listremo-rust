pub const EMPTY_HASH: &str = "0";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EntryType {
    #[default]
    All,
    File,
    Dir,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortField {
    #[default]
    Path,
    Size,
    Mtime,
}

#[derive(Debug, Clone, Default)]
pub struct Root {
    pub id: i64,
    pub name: String,
    pub path: String,
    pub created_at: i64,
    pub last_sync: i64,
    pub free_space: u64,
    pub has_last_sync: bool,
    pub has_free_space: bool,
}

pub fn check_root_name_error(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        return Some("Root name cannot be empty.");
    }
    if name.contains(':') {
        return Some("Root name cannot contain ':'.");
    }
    None
}

pub fn check_root_path_error(path: &str) -> Option<&'static str> {
    if path.is_empty() {
        Some("Root path cannot be empty.")
    } else {
        None
    }
}

#[derive(Debug, Clone)]
pub struct RootSummary {
    pub root: Root,
    pub file_count: u64,
    pub dir_count: u64,
    pub total_size: u64,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub id: i64,
    pub root_id: i64,
    pub root_name: String,
    pub rel_path: String,
    pub parent_path: Option<String>,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: i64,
    pub sha256: String,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            id: 0,
            root_id: 0,
            root_name: String::new(),
            rel_path: ".".to_string(),
            parent_path: None,
            name: ".".to_string(),
            is_dir: false,
            size: 0,
            mtime: 0,
            sha256: EMPTY_HASH.to_string(),
        }
    }
}

impl Entry {
    pub fn full_path(&self) -> String {
        if self.root_name.is_empty() {
            return if self.rel_path == "." {
                "/".to_string()
            } else {
                self.rel_path.clone()
            };
        }
        if self.rel_path == "." || self.rel_path.is_empty() {
            format!("{}:/", self.root_name)
        } else {
            format!("{}:/{}", self.root_name, self.rel_path)
        }
    }
}

pub fn derive_entry_path(rel_path: &str) -> (Option<String>, String) {
    if rel_path == "." || rel_path.is_empty() {
        return (None, ".".to_string());
    }
    if let Some(pos) = rel_path.rfind('/') {
        let parent = rel_path[..pos].to_string();
        let name = rel_path[pos + 1..].to_string();
        (Some(parent), name)
    } else {
        (Some(".".to_string()), rel_path.to_string())
    }
}

pub fn make_entry(
    id: i64,
    root_id: i64,
    root_name: impl Into<String>,
    rel_path: impl Into<String>,
    is_dir: bool,
    size: u64,
    mtime: i64,
    sha256: impl Into<String>,
) -> Entry {
    let rel_path = rel_path.into();
    let (parent_path, name) = derive_entry_path(&rel_path);
    Entry {
        id,
        root_id,
        root_name: root_name.into(),
        rel_path,
        parent_path,
        name,
        is_dir,
        size,
        mtime,
        sha256: sha256.into(),
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct EntryStats {
    pub file_count: usize,
    pub dir_count: usize,
    pub total_size: u64,
}

pub fn count_entries(entries: &[Entry]) -> EntryStats {
    let mut stats = EntryStats::default();
    for e in entries {
        if e.is_dir {
            stats.dir_count += 1;
        } else {
            stats.file_count += 1;
            stats.total_size += e.size;
        }
    }
    stats
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DuplicateStats {
    pub group_count: usize,
    pub duplicate_copies: usize,
    pub duplicate_bytes: u64,
}

pub fn summarize_duplicates(groups: &[DuplicateGroup]) -> DuplicateStats {
    let mut stats = DuplicateStats {
        group_count: groups.len(),
        ..Default::default()
    };
    for g in groups {
        let copies = g.entries.len();
        if copies > 1 {
            stats.duplicate_copies += copies - 1;
            stats.duplicate_bytes += (copies - 1) as u64 * g.size;
        }
    }
    stats
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetSpec {
    pub root_name: String,
    pub subpath: String,
    pub has_subpath: bool,
}

impl TargetSpec {
    pub fn parse(spec: &str, use_glob: bool) -> Self {
        let wildcard = if use_glob { "*" } else { "%" };
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return Self {
                root_name: wildcard.to_string(),
                subpath: String::new(),
                has_subpath: false,
            };
        }
        let Some(colon_idx) = trimmed.find(':') else {
            return Self {
                root_name: trimmed.to_string(),
                subpath: String::new(),
                has_subpath: false,
            };
        };
        let r_name = trimmed[..colon_idx].trim();
        let root_name = if r_name.is_empty() {
            wildcard.to_string()
        } else {
            r_name.to_string()
        };
        let mut sub = &trimmed[colon_idx + 1..];
        sub = sub.trim_start_matches('/').trim_end_matches('/');
        if sub.is_empty() || sub == "." {
            Self {
                root_name,
                subpath: String::new(),
                has_subpath: false,
            }
        } else {
            Self {
                root_name,
                subpath: sub.to_string(),
                has_subpath: true,
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct DuplicateGroup {
    pub sha256: String,
    pub size: u64,
    pub is_dir: bool,
    pub entries: Vec<Entry>,
}

/// Groups consecutive entries sharing `(is_dir, size, sha256)`.
pub fn group_duplicates(entries: &[Entry]) -> Vec<DuplicateGroup> {
    if entries.is_empty() {
        return Vec::new();
    }
    let mut groups = Vec::new();
    let mut cur_sha = entries[0].sha256.clone();
    let mut cur_size = entries[0].size;
    let mut cur_is_dir = entries[0].is_dir;
    let mut cur_entries = vec![entries[0].clone()];

    for e in &entries[1..] {
        if e.is_dir == cur_is_dir && e.size == cur_size && e.sha256 == cur_sha {
            cur_entries.push(e.clone());
        } else {
            groups.push(DuplicateGroup {
                sha256: cur_sha,
                size: cur_size,
                is_dir: cur_is_dir,
                entries: cur_entries,
            });
            cur_sha = e.sha256.clone();
            cur_size = e.size;
            cur_is_dir = e.is_dir;
            cur_entries = vec![e.clone()];
        }
    }
    groups.push(DuplicateGroup {
        sha256: cur_sha,
        size: cur_size,
        is_dir: cur_is_dir,
        entries: cur_entries,
    });
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_spec_parsing() {
        let t = TargetSpec::parse("", false);
        assert_eq!(t.root_name, "%");
        assert!(!t.has_subpath);

        let t = TargetSpec::parse("", true);
        assert_eq!(t.root_name, "*");
        assert!(!t.has_subpath);

        let t = TargetSpec::parse("backup", false);
        assert_eq!(t.root_name, "backup");
        assert!(!t.has_subpath);

        let t = TargetSpec::parse("backup:/photos/2025/", false);
        assert_eq!(t.root_name, "backup");
        assert!(t.has_subpath);
        assert_eq!(t.subpath, "photos/2025");

        let t = TargetSpec::parse(":/photos/*", true);
        assert_eq!(t.root_name, "*");
        assert!(t.has_subpath);
        assert_eq!(t.subpath, "photos/*");

        let t = TargetSpec::parse(":photos/100\\%done", false);
        assert_eq!(t.root_name, "%");
        assert!(t.has_subpath);
        assert_eq!(t.subpath, "photos/100\\%done");
    }

    #[test]
    fn derive_and_full_path() {
        assert_eq!(derive_entry_path("."), (None, ".".to_string()));
        assert_eq!(
            derive_entry_path("test.txt"),
            (Some(".".to_string()), "test.txt".to_string())
        );
        assert_eq!(
            derive_entry_path("docs/sub/readme.md"),
            (Some("docs/sub".to_string()), "readme.md".to_string())
        );
        let e = make_entry(1, 1, "drive1", ".", true, 0, 0, EMPTY_HASH);
        assert_eq!(e.full_path(), "drive1:/");
        let e2 = make_entry(2, 1, "drive1", "docs/readme.txt", false, 5, 0, "abc");
        assert_eq!(e2.full_path(), "drive1:/docs/readme.txt");
    }

    #[test]
    fn group_duplicates_respects_size() {
        let e1 = make_entry(1, 1, "r", "f1.txt", false, 100, 1, "abc");
        let e2 = make_entry(2, 1, "r", "f2.txt", false, 100, 1, "abc");
        let e3 = make_entry(3, 1, "r", "f3.txt", false, 150, 1, "abc");
        let groups = group_duplicates(&[e3, e1, e2]);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].size, 150);
        assert_eq!(groups[1].size, 100);
        assert_eq!(groups[1].entries.len(), 2);
        let stats = summarize_duplicates(&groups);
        assert_eq!(stats.group_count, 2);
        assert_eq!(stats.duplicate_copies, 1);
        assert_eq!(stats.duplicate_bytes, 100);
    }
}
