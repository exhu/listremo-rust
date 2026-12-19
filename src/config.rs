use std::fs;
use std::path::{Path, PathBuf};

pub fn resolve_db_path(cli_db: Option<&str>) -> String {
    resolve_data_file_path(cli_db, "LISTREMO_DB", "listremo.db")
}

pub fn resolve_thumbs_db_path(cli_db: Option<&str>) -> String {
    resolve_data_file_path(cli_db, "LISTREMO_THUMBS_DB", "thumbs.db")
}

pub fn resolve_thumbs_data_dir(thumbs_db_path: &str, cli_dir: Option<&str>) -> String {
    if let Some(dir) = cli_dir {
        if !dir.is_empty() {
            return dir.to_string();
        }
    }
    if let Ok(env_dir) = std::env::var("LISTREMO_THUMBS_DIR") {
        if !env_dir.is_empty() {
            return env_dir;
        }
    }
    if !thumbs_db_path.is_empty() && thumbs_db_path != ":memory:" {
        if let Some(parent) = Path::new(thumbs_db_path).parent() {
            let parent_str = parent.to_string_lossy();
            if !parent_str.is_empty() && parent_str != "." {
                return parent.join("thumbs_data").to_string_lossy().into_owned();
            }
        }
    }
    PathBuf::from(resolve_data_dir())
        .join("thumbs_data")
        .to_string_lossy()
        .into_owned()
}

pub fn ensure_db_directory(db_path: &str) -> std::io::Result<()> {
    if db_path == ":memory:" {
        return Ok(());
    }
    if let Some(dir) = Path::new(db_path).parent() {
        if !dir.as_os_str().is_empty() && !dir.exists() {
            fs::create_dir_all(dir)?;
        }
    }
    Ok(())
}

fn resolve_data_dir() -> String {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg)
                .join("listremo")
                .to_string_lossy()
                .into_owned();
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home)
        .join(".local/share/listremo")
        .to_string_lossy()
        .into_owned()
}

fn resolve_data_file_path(cli_path: Option<&str>, env_var: &str, file_name: &str) -> String {
    if let Some(p) = cli_path {
        if !p.is_empty() {
            return p.to_string();
        }
    }
    if let Ok(env_p) = std::env::var(env_var) {
        if !env_p.is_empty() {
            return env_p;
        }
    }
    PathBuf::from(resolve_data_dir())
        .join(file_name)
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_override_precedence() {
        assert_eq!(resolve_db_path(Some("/custom/path.db")), "/custom/path.db");
        assert_eq!(
            resolve_thumbs_db_path(Some("/custom/thumbs.db")),
            "/custom/thumbs.db"
        );
        assert_eq!(
            resolve_thumbs_data_dir("/custom/thumbs.db", None),
            "/custom/thumbs_data"
        );
        assert_eq!(
            resolve_thumbs_data_dir("/custom/thumbs.db", Some("/override/dir")),
            "/override/dir"
        );
        ensure_db_directory(":memory:").unwrap();
    }
}
