pub mod context;
pub mod delete_cmd;
pub mod export_cmd;
pub mod generate_cmd;
pub mod migrate_cmd;
pub mod prune_cmd;
pub mod status_cmd;

use clap::{Parser, Subcommand};

use crate::cli::context::DbContext;
use crate::config::{resolve_db_path, resolve_thumbs_data_dir, resolve_thumbs_db_path};
use crate::db::connection::DEFAULT_BUSY_TIMEOUT_MS;
use crate::thumb::db::connection::open_thumbs_database_checked;
use crate::{APP_VERSION, THUMB_SCHEMA_VERSION};

use context::ThumbContext;

#[derive(Debug, Parser)]
#[command(name = "listremo-thumb", version = APP_VERSION, about = "Thumbnail generator for listremo")]
pub struct ThumbCli {
    #[arg(long, global = true, help = "Path to listremo catalog DB (read-only)")]
    pub db: Option<String>,

    #[arg(long, global = true, help = "Path to thumbnails SQLite DB")]
    pub thumbs_db: Option<String>,

    #[arg(long, global = true, help = "Directory for external thumbnails")]
    pub data_dir: Option<String>,

    #[arg(long, global = true, default_value_t = DEFAULT_BUSY_TIMEOUT_MS, help = "SQLite busy timeout in ms")]
    pub busy_timeout: u32,

    #[command(subcommand)]
    pub command: ThumbCommands,
}

#[derive(Debug, Subcommand)]
pub enum ThumbCommands {
    /// Generate missing thumbnails incrementally
    Generate {
        /// Target roots or paths
        targets: Vec<String>,
        /// Process all cataloged roots
        #[arg(long)]
        all: bool,
        /// Interpret target patterns as globs
        #[arg(long)]
        glob: bool,
        /// Comma-separated sizes or presets (tiny, normal, large, xlarge, xxlarge)
        #[arg(long, default_value = "256")]
        sizes: String,
        /// Output thumbnail format (webp, jpeg, png, jxl)
        #[arg(long, default_value = "webp")]
        format: String,
        /// Encoding quality (1-100)
        #[arg(long, default_value_t = 80)]
        quality: u32,
        /// Storage mode (db, dir, mixed)
        #[arg(long, default_value = "mixed")]
        storage: String,
        /// Max bytes stored inline in mixed mode
        #[arg(long, default_value_t = 102_400)]
        inline_threshold: usize,
        /// Encoder backend (auto, ffmpeg)
        #[arg(long, default_value = "auto")]
        backend: String,
        /// Media filter (all, image, video)
        #[arg(long, default_value = "all")]
        media: String,
        /// Parallel workers (0 = CPUs)
        #[arg(short = 'j', long, default_value_t = 1)]
        jobs: usize,
        /// Regenerate existing thumbnails
        #[arg(long)]
        force: bool,
        /// Show planned work without writing
        #[arg(long)]
        dry_run: bool,
        /// Disable progress output
        #[arg(long)]
        no_progress: bool,
    },
    /// Delete thumbnails by size, format, or storage
    Delete {
        /// Comma-separated sizes or presets
        #[arg(long, alias = "size")]
        sizes: Option<String>,
        /// Comma-separated formats (webp, jpeg, png, jxl)
        #[arg(long, alias = "format")]
        formats: Option<String>,
        /// Storage kind filter (all, db, dir)
        #[arg(long, default_value = "all")]
        storage: String,
        /// Required if neither --sizes nor --formats is set
        #[arg(long)]
        all: bool,
        /// Report matching thumbnails without deleting
        #[arg(long)]
        dry_run: bool,
        /// Run VACUUM on thumbs.db after deletion
        #[arg(long)]
        vacuum: bool,
        /// Skip backup before deleting
        #[arg(long)]
        no_backup: bool,
    },
    /// Remove unreferenced thumbnails and orphan files
    Prune {
        /// Report removals without deleting
        #[arg(long)]
        dry_run: bool,
        /// Only delete orphan files in --data-dir
        #[arg(long)]
        orphans_only: bool,
        /// Run VACUUM on thumbs.db after deletion
        #[arg(long)]
        vacuum: bool,
        /// Skip backup before pruning
        #[arg(long)]
        no_backup: bool,
    },
    /// Show thumbnail DB stats and coverage
    Status {
        /// List catalog paths that have thumbnails
        #[arg(long)]
        paths: bool,
    },
    /// Export a thumbnail or print its external file path
    Export {
        /// SHA-256 hash of cataloged file
        sha256: String,
        /// Thumbnail size (preset or pixels)
        #[arg(long, default_value = "256")]
        size: String,
        /// Thumbnail format (webp, jpeg, png, jxl)
        #[arg(long, default_value = "webp")]
        format: String,
        /// Write thumbnail bytes to file
        #[arg(short = 'o', long)]
        output: Option<String>,
        /// Print external file path (dir storage)
        #[arg(long)]
        print_path: bool,
    },
    /// Upgrade thumbs.db schema to latest version
    Migrate {
        /// Skip backup before migrating
        #[arg(long)]
        no_backup: bool,
    },
}

pub fn run_thumb_app(cli: ThumbCli) -> i32 {
    let thumbs_db_path = resolve_thumbs_db_path(cli.thumbs_db.as_deref());
    let catalog_db_path = resolve_db_path(cli.db.as_deref());
    let data_dir = resolve_thumbs_data_dir(&thumbs_db_path, cli.data_dir.as_deref());

    let open_res = match open_thumbs_database_checked(&thumbs_db_path, cli.busy_timeout) {
        Ok(r) => r,
        Err(msg) => {
            eprintln!("Failed to open thumbnail database '{thumbs_db_path}': {msg}");
            return 1;
        }
    };

    if open_res.is_read_only {
        eprintln!(
            "Warning: Thumbnail database schema version ({}) does not match expected version ({THUMB_SCHEMA_VERSION}).",
            open_res.db_schema_version
        );
        eprintln!("Working in read-only mode. Run 'listremo-thumb migrate' to update the database.");
    }

    let mut ctx = ThumbContext {
        db_ctx: DbContext {
            conn: open_res.conn,
            db_path: thumbs_db_path,
            db_schema_version: open_res.db_schema_version,
            is_read_only: open_res.is_read_only,
            busy_timeout_ms: cli.busy_timeout,
        },
        catalog_db_path,
        data_dir,
    };

    match cli.command {
        ThumbCommands::Generate {
            targets,
            all,
            glob,
            sizes,
            format,
            quality,
            storage,
            inline_threshold,
            backend,
            media,
            jobs,
            force,
            dry_run,
            no_progress,
        } => generate_cmd::handle_generate(
            &ctx,
            generate_cmd::GenerateArgs {
                targets,
                all,
                glob,
                sizes,
                format,
                quality,
                storage,
                inline_threshold,
                backend,
                media,
                jobs,
                force,
                dry_run,
                no_progress,
            },
        ),
        ThumbCommands::Delete {
            sizes,
            formats,
            storage,
            all,
            dry_run,
            vacuum,
            no_backup,
        } => delete_cmd::handle_delete(
            &ctx,
            sizes.as_deref(),
            formats.as_deref(),
            &storage,
            all,
            dry_run,
            vacuum,
            no_backup,
        ),
        ThumbCommands::Prune {
            dry_run,
            orphans_only,
            vacuum,
            no_backup,
        } => prune_cmd::handle_prune(&ctx, dry_run, orphans_only, vacuum, no_backup),
        ThumbCommands::Status { paths } => status_cmd::handle_status(&ctx, paths),
        ThumbCommands::Export {
            sha256,
            size,
            format,
            output,
            print_path,
        } => export_cmd::handle_export(&ctx, &sha256, &size, &format, output.as_deref(), print_path),
        ThumbCommands::Migrate { no_backup } => migrate_cmd::handle_migrate(&mut ctx, no_backup),
    }
}
