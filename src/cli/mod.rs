pub mod context;
pub mod ignore_cmd;
pub mod import_cmd;
pub mod migrate_cmd;
pub mod query_cmd;
pub mod root_cmd;
pub mod sync_cmd;

use clap::{Parser, Subcommand, ValueEnum};

use crate::config::{resolve_db_path, resolve_thumbs_data_dir};
use crate::db::connection::{open_database_checked, DEFAULT_BUSY_TIMEOUT_MS};
use crate::output::console::should_colorize;
use crate::output::options::{ColorMode, OutputFormat, OutputOptions, OutputThumbOptions, Styler};
use crate::thumb::db::connection::open_thumbs_database_read_only;
use crate::thumb::model::{parse_size_token, parse_thumb_format};
use crate::{APP_VERSION, SCHEMA_VERSION};

use context::DbContext;

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CliFormat {
    Console,
    Csv,
    Html,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CliColor {
    Auto,
    Always,
    Never,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CliEntryType {
    All,
    File,
    Dir,
}

impl CliEntryType {
    pub fn to_model(self) -> crate::model::EntryType {
        match self {
            Self::All => crate::model::EntryType::All,
            Self::File => crate::model::EntryType::File,
            Self::Dir => crate::model::EntryType::Dir,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CliSortField {
    Path,
    Size,
    Mtime,
}

impl CliSortField {
    pub fn to_model(self) -> crate::model::SortField {
        match self {
            Self::Path => crate::model::SortField::Path,
            Self::Size => crate::model::SortField::Size,
            Self::Mtime => crate::model::SortField::Mtime,
        }
    }
}

#[derive(Debug, Parser)]
#[command(name = "listremo", version = APP_VERSION, about = "Catalog and query files across offline storage roots")]
pub struct Cli {
    #[arg(long, global = true, help = "SQLite database path")]
    pub db: Option<String>,

    #[arg(long, global = true, value_enum, default_value_t = CliFormat::Console, help = "Output format")]
    pub format: CliFormat,

    #[arg(long, global = true, help = "Shorthand for --format csv")]
    pub csv: bool,

    #[arg(long, global = true, help = "Shorthand for --format html")]
    pub html: bool,

    #[arg(short = 'o', long, global = true, help = "Write formatted output to file")]
    pub output: Option<String>,

    #[arg(long, global = true, help = "Thumbnails SQLite DB (HTML + --output only)")]
    pub thumbs_db: Option<String>,

    #[arg(long, global = true, help = "Thumbnail size filter (preset or pixels)")]
    pub thumb_size: Option<String>,

    #[arg(long, global = true, help = "Thumbnail format filter (webp, jpeg, png, jxl)")]
    pub thumb_format: Option<String>,

    #[arg(long, global = true, help = "Directory for external thumbnail files")]
    pub thumbs_data_dir: Option<String>,

    #[arg(long, global = true, value_enum, default_value_t = CliColor::Auto, help = "Control ANSI colors")]
    pub color: CliColor,

    #[arg(long, global = true, help = "Show full 64-char SHA-256 hashes")]
    pub full_hash: bool,

    #[arg(long, global = true, default_value_t = DEFAULT_BUSY_TIMEOUT_MS, help = "SQLite busy timeout in ms")]
    pub busy_timeout: u32,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Manage registered storage roots
    Root {
        #[command(subcommand)]
        action: RootAction,
    },
    /// View or add ignore globs for roots
    Ignore {
        /// Root name or wildcard pattern
        pattern: String,
        /// Optional file containing ignore globs (one per line)
        file: Option<String>,
    },
    /// Clear ignore globs for roots
    IgnoreDelete {
        /// Root name or wildcard pattern
        pattern: String,
    },
    /// Synchronize one or more storage roots
    Sync {
        /// Root name or pattern
        target: Option<String>,
        /// Synchronize matching storage roots
        #[arg(long)]
        all: bool,
        /// Preview paths to sync without modifying DB
        #[arg(long)]
        dry_run: bool,
        /// Skip saving a database backup
        #[arg(long)]
        no_backup: bool,
        /// Sync when root path is empty but database is not
        #[arg(long)]
        force: bool,
        /// Recompute SHA-256 for all files
        #[arg(long)]
        force_hash: bool,
        /// Disable in-place progress display
        #[arg(long)]
        no_progress: bool,
        /// Break active sync lock if present
        #[arg(long)]
        break_lock: bool,
        /// Parallel sync jobs for --all
        #[arg(short = 'j', long, default_value_t = 1)]
        jobs: usize,
        /// Progress refresh interval (ms)
        #[arg(long, default_value_t = 1000)]
        progress_interval: u64,
    },
    /// List cataloged files and directories
    #[command(visible_alias = "files")]
    List {
        /// One or more target roots / paths
        targets: Vec<String>,
        /// Match target with SQLite GLOB (*, ?, [...])
        #[arg(long)]
        glob: bool,
        /// Filter entries by SHA-256 via SQLite LIKE
        #[arg(long)]
        hash: Option<String>,
        /// Filter entry type
        #[arg(long = "type", value_enum, default_value_t = CliEntryType::All)]
        entry_type: CliEntryType,
        /// Sort entries
        #[arg(long, value_enum, default_value_t = CliSortField::Path)]
        sort: CliSortField,
    },
    /// Find duplicate files/dirs
    Duplicates {
        /// One or more target roots / paths
        targets: Vec<String>,
        /// Match target with SQLite GLOB (*, ?, [...])
        #[arg(long)]
        glob: bool,
        /// Filter entry type
        #[arg(long = "type", value_enum, default_value_t = CliEntryType::File)]
        entry_type: CliEntryType,
        /// Skip empty files and directories
        #[arg(long)]
        skip_empty: bool,
    },
    /// Find unique files/dirs
    Unique {
        /// One or more target roots / paths
        targets: Vec<String>,
        /// Match target with SQLite GLOB (*, ?, [...])
        #[arg(long)]
        glob: bool,
        /// Filter entry type
        #[arg(long = "type", value_enum, default_value_t = CliEntryType::File)]
        entry_type: CliEntryType,
        /// Skip empty files and directories
        #[arg(long)]
        skip_empty: bool,
    },
    /// Import roots from another database
    Import {
        /// Source SQLite database path
        db_path: String,
        /// Optional root name patterns
        patterns: Vec<String>,
        /// Skip saving a database backup
        #[arg(long)]
        no_backup: bool,
        /// Only import new roots; skip updates
        #[arg(long)]
        no_update: bool,
    },
    /// Migrate database schema to latest version
    Migrate {
        /// Skip saving a database backup
        #[arg(long)]
        no_backup: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum RootAction {
    /// Register a new storage root
    Add {
        name: String,
        path: String,
    },
    /// Remove a root and its cataloged entries
    Remove {
        name: String,
    },
    /// Update mount path of a root
    SetPath {
        name: String,
        path: String,
    },
    /// List registered storage roots
    List {
        pattern: Option<String>,
    },
}

pub fn run_app(cli: Cli) -> i32 {
    let opts = match build_output_options(&cli) {
        Ok(o) => o,
        Err(msg) => {
            eprintln!("Error: {msg}");
            return 1;
        }
    };

    if !opts.thumbs.thumbs_db_path.is_empty() {
        if let Err(msg) =
            open_thumbs_database_read_only(&opts.thumbs.thumbs_db_path, opts.thumbs.busy_timeout_ms)
        {
            eprintln!("Error: {msg}");
            return 1;
        }
    }

    let db_path = resolve_db_path(cli.db.as_deref());
    let open_res = match open_database_checked(&db_path, cli.busy_timeout) {
        Ok(r) => r,
        Err(msg) => {
            eprintln!("Failed to open database '{db_path}': {msg}");
            return 1;
        }
    };

    if open_res.is_read_only {
        eprintln!(
            "Warning: Database schema version ({}) does not match application schema version ({SCHEMA_VERSION}).",
            open_res.db_schema_version
        );
        eprintln!("Working in read-only mode. Run 'listremo migrate' to update the database.");
    }

    let mut ctx = DbContext {
        conn: open_res.conn,
        db_path,
        db_schema_version: open_res.db_schema_version,
        is_read_only: open_res.is_read_only,
        busy_timeout_ms: cli.busy_timeout,
    };

    match cli.command {
        Commands::Root { action } => root_cmd::handle_root(&ctx, action, &opts),
        Commands::Ignore { pattern, file } => {
            ignore_cmd::handle_ignore(&ctx, &pattern, file.as_deref())
        }
        Commands::IgnoreDelete { pattern } => ignore_cmd::handle_ignore_delete(&ctx, &pattern),
        Commands::Sync {
            target,
            all,
            dry_run,
            no_backup,
            force,
            force_hash,
            no_progress,
            break_lock,
            jobs,
            progress_interval,
        } => sync_cmd::handle_sync(
            &ctx,
            sync_cmd::SyncCmdArgs {
                target,
                all,
                dry_run,
                no_backup,
                force,
                force_hash,
                no_progress,
                break_lock,
                jobs,
                progress_interval_ms: progress_interval,
            },
            &opts,
        ),
        Commands::List {
            targets,
            glob,
            hash,
            entry_type,
            sort,
        } => query_cmd::handle_list(&ctx.conn, &targets, glob, hash.as_deref(), entry_type.to_model(), sort.to_model(), &opts),
        Commands::Duplicates {
            targets,
            glob,
            entry_type,
            skip_empty,
        } => query_cmd::handle_duplicates(&ctx.conn, &targets, glob, entry_type.to_model(), skip_empty, &opts),
        Commands::Unique {
            targets,
            glob,
            entry_type,
            skip_empty,
        } => query_cmd::handle_unique(&ctx.conn, &targets, glob, entry_type.to_model(), skip_empty, &opts),
        Commands::Import {
            db_path,
            patterns,
            no_backup,
            no_update,
        } => import_cmd::handle_import(&ctx, &db_path, &patterns, no_backup, no_update, &opts),
        Commands::Migrate { no_backup } => migrate_cmd::handle_migrate(&mut ctx, no_backup, &opts),
    }
}

fn build_output_options(cli: &Cli) -> Result<OutputOptions, String> {
    if cli.csv && cli.html {
        return Err("Cannot specify both --csv and --html.".to_string());
    }
    let format = if cli.html {
        OutputFormat::Html
    } else if cli.csv {
        OutputFormat::Csv
    } else {
        match cli.format {
            CliFormat::Console => OutputFormat::Console,
            CliFormat::Csv => OutputFormat::Csv,
            CliFormat::Html => OutputFormat::Html,
        }
    };
    let color_mode = match cli.color {
        CliColor::Auto => ColorMode::Auto,
        CliColor::Always => ColorMode::Always,
        CliColor::Never => ColorMode::Never,
    };
    let styler = Styler {
        enabled: format == OutputFormat::Console
            && cli.output.is_none()
            && should_colorize(color_mode),
    };

    let mut thumbs = OutputThumbOptions {
        busy_timeout_ms: cli.busy_timeout,
        ..Default::default()
    };

    match cli.thumbs_db.as_deref() {
        None => {
            if cli.thumb_size.is_some() {
                return Err("--thumb-size requires --thumbs-db.".to_string());
            }
            if cli.thumb_format.is_some() {
                return Err("--thumb-format requires --thumbs-db.".to_string());
            }
            if cli.thumbs_data_dir.is_some() {
                return Err("--thumbs-data-dir requires --thumbs-db.".to_string());
            }
        }
        Some(tdb) => {
            if format != OutputFormat::Html {
                return Err(
                    "--thumbs-db is only supported with HTML output (--html or --format html)."
                        .to_string(),
                );
            }
            if cli.output.is_none() {
                return Err("--thumbs-db requires -o / --output <path> for HTML output.".to_string());
            }
            thumbs.thumbs_db_path = tdb.to_string();
            thumbs.data_dir = resolve_thumbs_data_dir(tdb, cli.thumbs_data_dir.as_deref());
            if let Some(sz) = cli.thumb_size.as_deref() {
                let parsed = parse_size_token(sz)
                    .ok_or_else(|| format!("Invalid --thumb-size '{sz}'."))?;
                thumbs.size = parsed;
                thumbs.has_size = true;
            }
            if let Some(fm) = cli.thumb_format.as_deref() {
                let parsed = parse_thumb_format(fm)
                    .ok_or_else(|| format!("Invalid --thumb-format '{fm}'."))?;
                thumbs.format = Some(parsed);
            }
        }
    }

    Ok(OutputOptions {
        format,
        styler,
        full_hash: cli.full_hash,
        output_path: cli.output.clone(),
        thumbs,
    })
}
