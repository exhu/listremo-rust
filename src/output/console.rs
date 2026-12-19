use std::io::{self, Write};

use crate::model::{
    count_entries, summarize_duplicates, DuplicateGroup, Entry, RootSummary,
};
use crate::os::is_stdout_tty;
use crate::output::options::{ColorMode, Styler};
use crate::output::units::{
    format_entry_type, format_free_space, format_hash, format_last_sync, format_size_human,
    format_unix_time,
};

pub fn should_colorize(mode: ColorMode) -> bool {
    match mode {
        ColorMode::Always => true,
        ColorMode::Never => false,
        ColorMode::Auto => is_stdout_tty() && std::env::var_os("NO_COLOR").is_none(),
    }
}

pub fn print_console_roots(
    summaries: &[RootSummary],
    styler: &Styler,
    out: &mut (impl Write + ?Sized),
) -> io::Result<()> {
    if summaries.is_empty() {
        return writeln!(out, "No storage roots registered.");
    }
    writeln!(
        out,
        "{}",
        styler.header(&format!(
            "{:<16} {:>7} {:>6} {:>12} {:>12} {:<20} PATH",
            "NAME", "FILES", "DIRS", "SIZE", "FREE", "LAST SYNC"
        ))
    )?;
    for s in summaries {
        let last_sync = format_last_sync(s.root.last_sync, s.root.has_last_sync);
        let size_s = format_size_human(s.total_size);
        let free_s = format_free_space(s.root.free_space, s.root.has_free_space);
        writeln!(
            out,
            "{:<16} {:>7} {:>6} {:>12} {:>12} {:<20} {}",
            styler.root(&s.root.name),
            s.file_count,
            s.dir_count,
            styler.size(&size_s),
            free_s,
            styler.date(&last_sync),
            s.root.path
        )?;
    }
    Ok(())
}

pub fn print_console_entries(
    entries: &[Entry],
    styler: &Styler,
    full_hash: bool,
    out: &mut (impl Write + ?Sized),
) -> io::Result<()> {
    if entries.is_empty() {
        return writeln!(out, "No entries found.");
    }
    let hash_w = if full_hash { 64 } else { 12 };
    writeln!(
        out,
        "{}",
        styler.header(&format!(
            "{:<4} {:>11} {:<19} {:<hash_w$} PATH",
            "TYPE", "SIZE", "MODIFIED", "SHA256"
        ))
    )?;
    for e in entries {
        let t = format_entry_type(e.is_dir, false);
        let size_s = format_size_human(e.size);
        let mtime_s = format_unix_time(e.mtime);
        let h = format_hash(&e.sha256, full_hash);
        let fp = e.full_path();
        let fp_styled = if e.is_dir {
            styler.dir(&fp)
        } else {
            fp
        };
        writeln!(
            out,
            "{:<4} {:>11} {:<19} {:<hash_w$} {}",
            t,
            styler.size(&size_s),
            styler.date(&mtime_s),
            styler.hash(h),
            fp_styled
        )?;
    }
    let stats = count_entries(entries);
    writeln!(
        out,
        "\nTotal: {} files, {} dirs, {}",
        stats.file_count,
        stats.dir_count,
        format_size_human(stats.total_size)
    )
}

pub fn print_console_duplicates(
    groups: &[DuplicateGroup],
    styler: &Styler,
    full_hash: bool,
    out: &mut (impl Write + ?Sized),
) -> io::Result<()> {
    if groups.is_empty() {
        return writeln!(out, "No duplicates found.");
    }
    for (idx, g) in groups.iter().enumerate() {
        if idx > 0 {
            writeln!(out)?;
        }
        let h = format_hash(&g.sha256, full_hash);
        let t = format_entry_type(g.is_dir, false);
        let size_s = format_size_human(g.size);
        writeln!(
            out,
            "{} ({t}, {}, {} copies)",
            styler.hash(h),
            styler.size(&size_s),
            g.entries.len()
        )?;
        for e in &g.entries {
            let fp = e.full_path();
            writeln!(
                out,
                "  {}",
                if e.is_dir { styler.dir(&fp) } else { fp }
            )?;
        }
    }
    let stats = summarize_duplicates(groups);
    writeln!(
        out,
        "\nDuplicate summary: {} groups, {} extra copies, {}",
        stats.group_count,
        stats.duplicate_copies,
        format_size_human(stats.duplicate_bytes)
    )
}

pub fn print_console_unique(
    entries: &[Entry],
    styler: &Styler,
    full_hash: bool,
    out: &mut (impl Write + ?Sized),
) -> io::Result<()> {
    if entries.is_empty() {
        return writeln!(out, "No unique entries found.");
    }
    print_console_entries(entries, styler, full_hash, out)
}
