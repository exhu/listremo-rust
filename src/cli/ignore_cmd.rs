use std::fs;
use std::path::Path;

use crate::cli::context::{require_writable, DbContext};
use crate::db::repo::RootRepository;
use crate::pattern::parse_ignore_patterns;

pub fn handle_ignore(ctx: &DbContext, pattern: &str, file: Option<&str>) -> i32 {
    if pattern.is_empty() {
        eprintln!("Error: Root name pattern cannot be empty.");
        return 1;
    }
    if file.is_some() && !require_writable(ctx) {
        return 1;
    }
    let repo = RootRepository::new(&ctx.conn);
    let matched = match repo.find_roots_matching(pattern, false) {
        Ok(r) if !r.is_empty() => r,
        Ok(_) => {
            eprintln!("Error: No roots matching '{pattern}'.");
            return 1;
        }
        Err(err) => {
            eprintln!("Error: {err}");
            return 1;
        }
    };

    if let Some(file_path) = file {
        let p = Path::new(file_path);
        if !p.exists() || !p.is_file() {
            eprintln!("Error: Ignore list file '{file_path}' does not exist.");
            return 1;
        }
        let content = match fs::read_to_string(p) {
            Ok(c) => c,
            Err(err) => {
                eprintln!("Error reading ignore list file '{file_path}': {err}");
                return 1;
            }
        };
        let patterns = parse_ignore_patterns(&content);
        for root in &matched {
            match repo.add_ignore_patterns(root.id, &patterns) {
                Ok(added) if !added.is_empty() => {
                    println!(
                        "Updated ignore list for root '{}' (added {}):",
                        root.name,
                        added.len()
                    );
                    for pat in added {
                        println!("  + {pat}");
                    }
                }
                Ok(_) => {
                    println!(
                        "Ignore list for root '{}' already contains all specified patterns.",
                        root.name
                    );
                }
                Err(err) => {
                    eprintln!("Error: {err}");
                    return 1;
                }
            }
        }
        0
    } else {
        for root in &matched {
            match repo.list_ignore_patterns(root.id) {
                Ok(pats) if pats.is_empty() => {
                    println!("{}: (no ignore patterns)", root.name);
                }
                Ok(pats) => {
                    println!("{} ({}):", root.name, pats.len());
                    for pat in pats {
                        println!("  {pat}");
                    }
                }
                Err(err) => {
                    eprintln!("Error: {err}");
                    return 1;
                }
            }
        }
        0
    }
}

pub fn handle_ignore_delete(ctx: &DbContext, pattern: &str) -> i32 {
    if pattern.is_empty() {
        eprintln!("Error: Root name pattern cannot be empty.");
        return 1;
    }
    if !require_writable(ctx) {
        return 1;
    }
    let repo = RootRepository::new(&ctx.conn);
    let matched = match repo.find_roots_matching(pattern, false) {
        Ok(r) if !r.is_empty() => r,
        Ok(_) => {
            eprintln!("Error: No roots matching '{pattern}'.");
            return 1;
        }
        Err(err) => {
            eprintln!("Error: {err}");
            return 1;
        }
    };
    for root in &matched {
        match repo.clear_ignore_patterns(root.id) {
            Ok(removed) if !removed.is_empty() => {
                println!(
                    "Deleted ignore list for root '{}' (removed {}):",
                    root.name,
                    removed.len()
                );
                for pat in removed {
                    println!("  - {pat}");
                }
            }
            Ok(_) => {
                println!("Root '{}' has no ignore patterns to delete.", root.name);
            }
            Err(err) => {
                eprintln!("Error: {err}");
                return 1;
            }
        }
    }
    0
}
