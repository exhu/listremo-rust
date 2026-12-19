#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncPhase {
    Scanning,
    Hashing,
    Saving,
}

#[derive(Debug, Clone)]
pub struct SyncProgress {
    pub root_name: String,
    pub phase: SyncPhase,
    pub current_path: String,
    pub files_seen: u64,
    pub dirs_seen: u64,
    pub bytes_processed: u64,
    pub reused_hashes: u64,
    pub current_file_hashed: u64,
    pub current_file_size: u64,
    pub errors_seen: u64,
}

#[derive(Debug, Clone)]
pub struct SyncIssue {
    pub rel_path: String,
    pub message: String,
}
