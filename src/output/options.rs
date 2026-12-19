use crate::thumb::model::{ThumbFormat, DEFAULT_THUMB_SIZE};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutputFormat {
    #[default]
    Console,
    Csv,
    Html,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorMode {
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Styler {
    pub enabled: bool,
}

impl Styler {
    fn wrap(&self, text: &str, code: &str) -> String {
        if self.enabled {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    pub fn bold(&self, s: &str) -> String {
        self.wrap(s, "1")
    }

    pub fn header(&self, s: &str) -> String {
        self.wrap(s, "1;36")
    }

    pub fn root(&self, s: &str) -> String {
        self.wrap(s, "1;35")
    }

    pub fn dir(&self, s: &str) -> String {
        self.wrap(s, "1;34")
    }

    pub fn size(&self, s: &str) -> String {
        self.wrap(s, "33")
    }

    pub fn hash(&self, s: &str) -> String {
        self.wrap(s, "2;37")
    }

    pub fn date(&self, s: &str) -> String {
        self.wrap(s, "32")
    }
}

#[derive(Debug, Clone)]
pub struct OutputThumbOptions {
    pub thumbs_db_path: String,
    pub data_dir: String,
    pub size: u32,
    pub has_size: bool,
    pub format: Option<ThumbFormat>,
    pub busy_timeout_ms: u32,
}

impl Default for OutputThumbOptions {
    fn default() -> Self {
        Self {
            thumbs_db_path: String::new(),
            data_dir: String::new(),
            size: DEFAULT_THUMB_SIZE,
            has_size: false,
            format: None,
            busy_timeout_ms: 60_000,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct OutputOptions {
    pub format: OutputFormat,
    pub styler: Styler,
    pub full_hash: bool,
    pub output_path: Option<String>,
    pub thumbs: OutputThumbOptions,
}

pub fn info(opts: &OutputOptions, msg: &str) {
    if opts.format == OutputFormat::Console {
        println!("{msg}");
    }
}
