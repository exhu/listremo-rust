use std::collections::HashSet;

pub const DEFAULT_THUMB_SIZE: u32 = 256;
pub const DEFAULT_THUMB_QUALITY: u32 = 80;
pub const DEFAULT_INLINE_THRESHOLD: usize = 100 * 1024;
pub const DEFAULT_BATCH_SIZE: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ThumbFormat {
    Webp,
    Jpeg,
    Png,
    Jxl,
}

impl ThumbFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Webp => "webp",
            Self::Jpeg => "jpeg",
            Self::Png => "png",
            Self::Jxl => "jxl",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Webp => "webp",
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Jxl => "jxl",
        }
    }

    pub fn rank(self) -> i32 {
        match self {
            Self::Webp => 0,
            Self::Jpeg => 1,
            Self::Png => 2,
            Self::Jxl => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageMode {
    Db,
    Dir,
    Mixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StorageKind {
    Db,
    Dir,
}

impl StorageKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Db => "db",
            Self::Dir => "dir",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StorageFilter {
    #[default]
    All,
    Db,
    Dir,
}

impl StorageFilter {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Db => "db",
            Self::Dir => "dir",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EncoderBackend {
    #[default]
    Auto,
    Ffmpeg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MediaFilter {
    #[default]
    All,
    Image,
    Video,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ThumbKey {
    pub sha256: String,
    pub max_size: u32,
    pub format: ThumbFormat,
}

#[derive(Debug, Clone)]
pub struct ThumbExisting {
    pub key: ThumbKey,
    pub storage_kind: StorageKind,
    pub rel_path: String,
}

#[derive(Debug, Clone)]
pub struct ThumbRecord {
    pub sha256: String,
    pub max_size: u32,
    pub format: ThumbFormat,
    pub width: u32,
    pub height: u32,
    pub byte_size: u64,
    pub quality: u32,
    pub storage_kind: StorageKind,
    pub rel_path: Option<String>,
    pub data: Vec<u8>,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct ThumbSourceFile {
    pub full_path: String,
    pub size: u64,
    pub mtime: i64,
}

#[derive(Debug, Clone)]
pub struct ThumbCandidate {
    pub sha256: String,
    pub sources: Vec<ThumbSourceFile>,
}

#[derive(Debug, Clone)]
pub struct ThumbStatsRow {
    pub max_size: u32,
    pub format: ThumbFormat,
    pub storage_kind: StorageKind,
    pub count: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct ThumbStats {
    pub rows: Vec<ThumbStatsRow>,
    pub total_count: u64,
    pub db_count: u64,
    pub db_bytes: u64,
    pub dir_count: u64,
    pub dir_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct GenerateSummary {
    pub total_candidates: usize,
    pub generated: usize,
    pub skipped_existing: usize,
    pub skipped_offline: usize,
    pub skipped_stale: usize,
    pub failed: usize,
    pub failed_files: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct PruneSummary {
    pub removed_rows: usize,
    pub removed_files: usize,
    pub missing_files: usize,
    pub removed_orphans: usize,
    pub removed_dirs: usize,
    pub freed_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct ThumbDeleteFilter {
    pub sizes: Vec<u32>,
    pub formats: Vec<ThumbFormat>,
    pub storage: StorageFilter,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ThumbDeletePlan {
    pub db_count: u64,
    pub db_bytes: u64,
    pub dir_count: u64,
    pub dir_bytes: u64,
}

impl ThumbDeletePlan {
    pub fn total_count(&self) -> u64 {
        self.db_count + self.dir_count
    }
}

#[derive(Debug, Clone, Default)]
pub struct ThumbDeleteResult {
    pub removed_rows: u64,
    pub external_rel_paths: Vec<String>,
}

pub fn parse_thumb_format(raw: &str) -> Option<ThumbFormat> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "webp" => Some(ThumbFormat::Webp),
        "jpeg" | "jpg" => Some(ThumbFormat::Jpeg),
        "png" => Some(ThumbFormat::Png),
        "jxl" | "jpeg-xl" | "jpegxl" => Some(ThumbFormat::Jxl),
        _ => None,
    }
}

pub fn parse_storage_kind(raw: &str) -> Option<StorageKind> {
    match raw {
        "db" => Some(StorageKind::Db),
        "dir" => Some(StorageKind::Dir),
        _ => None,
    }
}

pub fn parse_storage_mode(raw: &str) -> Option<StorageMode> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "db" => Some(StorageMode::Db),
        "dir" => Some(StorageMode::Dir),
        "mixed" => Some(StorageMode::Mixed),
        _ => None,
    }
}

pub fn parse_storage_filter(raw: &str) -> Option<StorageFilter> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "all" => Some(StorageFilter::All),
        "db" => Some(StorageFilter::Db),
        "dir" => Some(StorageFilter::Dir),
        _ => None,
    }
}

pub fn parse_encoder_backend(raw: &str) -> Option<EncoderBackend> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "auto" => Some(EncoderBackend::Auto),
        "ffmpeg" => Some(EncoderBackend::Ffmpeg),
        _ => None,
    }
}

pub fn parse_media_filter(raw: &str) -> Option<MediaFilter> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "all" => Some(MediaFilter::All),
        "image" => Some(MediaFilter::Image),
        "video" => Some(MediaFilter::Video),
        _ => None,
    }
}

fn file_extension_lower(file_name: &str) -> Option<String> {
    let dot = file_name.rfind('.')?;
    if dot + 1 >= file_name.len() {
        return None;
    }
    Some(file_name[dot + 1..].to_ascii_lowercase())
}

pub fn is_supported_image_name(file_name: &str) -> bool {
    matches!(
        file_extension_lower(file_name).as_deref(),
        Some("jpg" | "jpeg" | "jpe" | "png" | "webp" | "jxl")
    )
}

pub fn is_supported_video_name(file_name: &str) -> bool {
    matches!(
        file_extension_lower(file_name).as_deref(),
        Some(
            "mp4"
                | "m4v"
                | "mov"
                | "webm"
                | "mkv"
                | "avi"
                | "mpg"
                | "mpeg"
                | "wmv"
                | "flv"
                | "ts"
                | "m2ts"
                | "mts"
                | "3gp"
                | "ogv"
                | "vob"
                | "gif"
        )
    )
}

pub fn is_supported_media_name(file_name: &str, filter: MediaFilter) -> bool {
    match filter {
        MediaFilter::All => is_supported_image_name(file_name) || is_supported_video_name(file_name),
        MediaFilter::Image => is_supported_image_name(file_name),
        MediaFilter::Video => is_supported_video_name(file_name),
    }
}

pub fn parse_size_token(token: &str) -> Option<u32> {
    let lower = token.trim().to_ascii_lowercase();
    match lower.as_str() {
        "tiny" => return Some(64),
        "normal" => return Some(128),
        "large" => return Some(256),
        "xlarge" => return Some(512),
        "xxlarge" => return Some(1024),
        _ => {}
    }
    let parsed: u32 = lower.parse().ok()?;
    (parsed > 0 && parsed <= 16_384).then_some(parsed)
}

pub fn parse_sizes_list(raw: &str) -> Option<Vec<u32>> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for part in raw.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            return None;
        }
        let val = parse_size_token(trimmed)?;
        if seen.insert(val) {
            out.push(val);
        }
    }
    if out.is_empty() {
        return None;
    }
    out.sort();
    Some(out)
}

pub fn parse_formats_list(raw: &str) -> Option<Vec<ThumbFormat>> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for part in raw.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            return None;
        }
        let val = parse_thumb_format(trimmed)?;
        if seen.insert(val) {
            out.push(val);
        }
    }
    if out.is_empty() {
        return None;
    }
    out.sort_by_key(|f| f.as_str());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_formats_and_sizes() {
        assert_eq!(parse_thumb_format("webp"), Some(ThumbFormat::Webp));
        assert_eq!(parse_thumb_format("JPG"), Some(ThumbFormat::Jpeg));
        assert_eq!(parse_thumb_format("jpeg-xl"), Some(ThumbFormat::Jxl));
        assert_eq!(parse_thumb_format("gif"), None);
        assert_eq!(ThumbFormat::Jpeg.extension(), "jpg");

        assert_eq!(
            parse_sizes_list("512,normal,256,512,tiny"),
            Some(vec![64, 128, 256, 512])
        );
        assert_eq!(parse_sizes_list(""), None);
        assert_eq!(parse_sizes_list("256,"), None);

        assert_eq!(
            parse_formats_list("webp,JPG,jxl,jpeg-xl,webp"),
            Some(vec![ThumbFormat::Jpeg, ThumbFormat::Jxl, ThumbFormat::Webp])
        );
    }
}
