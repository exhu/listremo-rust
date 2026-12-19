use std::path::PathBuf;

use crate::cli::context::{require_writable, DbContext};
use crate::cli::RootAction;
use crate::db::repo::RootRepository;
use crate::model::{check_root_name_error, check_root_path_error};
use crate::output::formatter::output_roots;
use crate::output::options::{info, OutputOptions};

pub fn handle_root(ctx: &DbContext, action: RootAction, opts: &OutputOptions) -> i32 {
    let repo = RootRepository::new(&ctx.conn);
    match action {
        RootAction::Add { name, path } => {
            if !require_writable(ctx) {
                return 1;
            }
            if let Some(err) = check_root_name_error(&name) {
                eprintln!("Error: {err}");
                return 1;
            }
            let norm = match normalize_root_path(&path) {
                Ok(p) => p,
                Err(msg) => {
                    eprintln!("Error: {msg}");
                    return 1;
                }
            };
            match repo.add_root(&name, &norm) {
                Ok(_) => {
                    info(opts, &format!("Registered root '{name}' -> '{norm}'"));
                    0
                }
                Err(msg) => {
                    eprintln!("Error: {msg}");
                    1
                }
            }
        }
        RootAction::Remove { name } => {
            if !require_writable(ctx) {
                return 1;
            }
            match repo.remove_root(&name) {
                Ok(true) => {
                    info(opts, &format!("Removed root '{name}' and cataloged entries."));
                    0
                }
                Ok(false) => {
                    eprintln!("Error: Root '{name}' not found.");
                    1
                }
                Err(msg) => {
                    eprintln!("Error: {msg}");
                    1
                }
            }
        }
        RootAction::SetPath { name, path } => {
            if !require_writable(ctx) {
                return 1;
            }
            if name.is_empty() {
                eprintln!("Error: Root name cannot be empty.");
                return 1;
            }
            let norm = match normalize_root_path(&path) {
                Ok(p) => p,
                Err(msg) => {
                    eprintln!("Error: {msg}");
                    return 1;
                }
            };
            match repo.set_path(&name, &norm) {
                Ok(true) => {
                    info(opts, &format!("Updated path for '{name}' -> '{norm}'"));
                    0
                }
                Ok(false) => {
                    eprintln!("Error: Root '{name}' not found.");
                    1
                }
                Err(msg) => {
                    eprintln!("Error: {msg}");
                    1
                }
            }
        }
        RootAction::List { pattern } => match repo.list_roots(pattern.as_deref()) {
            Ok(summaries) => match output_roots(&summaries, opts) {
                Ok(()) => 0,
                Err(msg) => {
                    eprintln!("Error: {msg}");
                    1
                }
            },
            Err(msg) => {
                eprintln!("Error: {msg}");
                1
            }
        },
    }
}

fn normalize_root_path(raw: &str) -> Result<String, String> {
    if let Some(err) = check_root_path_error(raw) {
        return Err(err.to_string());
    }
    let pb = PathBuf::from(raw);
    let abs = if pb.is_absolute() {
        pb
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(pb)
    };
    let mut normalized = PathBuf::new();
    for comp in abs.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    Ok(normalized.to_string_lossy().into_owned())
}
