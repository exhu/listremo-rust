use std::time::Duration;

use crate::model::EMPTY_HASH;
use crate::os::format_local_timestamp;

pub fn format_hash(h: &str, full_hash: bool) -> &str {
    if full_hash || h == EMPTY_HASH || h.len() <= 12 {
        h
    } else {
        &h[..12]
    }
}

pub fn format_entry_type(is_dir: bool, short_form: bool) -> &'static str {
    if short_form {
        if is_dir {
            "D"
        } else {
            "F"
        }
    } else if is_dir {
        "DIR"
    } else {
        "FILE"
    }
}

pub fn format_free_space(bytes: u64, has_free_space: bool) -> String {
    if has_free_space {
        format_size_human(bytes)
    } else {
        "-".to_string()
    }
}

pub fn format_size_human(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    const UNITS: &[&str] = &["KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut d = bytes as f64 / 1024.0;
    let mut u = 0usize;
    while d >= 1024.0 && u + 1 < UNITS.len() {
        d /= 1024.0;
        u += 1;
    }
    format!("{d:.2} {}", UNITS[u])
}

pub fn format_unix_time(ts: i64) -> String {
    format_local_timestamp(ts, ' ')
}

pub fn format_last_sync(ts: i64, has_last_sync: bool) -> String {
    if !has_last_sync {
        "never".to_string()
    } else {
        format_unix_time(ts)
    }
}

pub fn format_iso8601(unix_ts: i64) -> String {
    if unix_ts <= 0 {
        String::new()
    } else {
        format_local_timestamp(unix_ts, 'T')
    }
}

pub fn format_duration(d: Duration) -> String {
    let msecs = d.as_millis();
    if msecs < 1000 {
        return format!("{msecs} ms");
    }
    let secs = d.as_secs();
    if secs < 60 {
        return format!("{:.2} s", msecs as f64 / 1000.0);
    }
    let mins = secs / 60;
    let rem_secs = secs % 60;
    if mins < 60 {
        return format!("{mins}m {rem_secs:02}s");
    }
    let hours = mins / 60;
    let rem_mins = mins % 60;
    format!("{hours}h {rem_mins:02}m {rem_secs:02}s")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_formatting() {
        assert_eq!(format_size_human(500), "500 B");
        assert_eq!(format_size_human(1024), "1.00 KiB");
        assert_eq!(format_size_human(1_048_576), "1.00 MiB");
        assert_eq!(format_last_sync(0, false), "never");
        assert_eq!(format_iso8601(0), "");
        assert_eq!(format_iso8601(1_700_000_000).len(), 19);
        assert_eq!(format_duration(Duration::from_millis(450)), "450 ms");
        assert_eq!(format_duration(Duration::from_millis(1500)), "1.50 s");
        assert_eq!(format_duration(Duration::from_secs(65)), "1m 05s");
        assert_eq!(format_duration(Duration::from_secs(3665)), "1h 01m 05s");
        assert_eq!(format_hash("0", false), "0");
        assert_eq!(format_hash("e3b0c44298fc1c149afbf4c8996fb924", false), "e3b0c44298fc");
    }
}
