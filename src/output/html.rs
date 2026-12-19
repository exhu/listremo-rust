use std::io::{self, Write};

use crate::assets::{REPORT_CSS, REPORT_JS};
use crate::model::{
    count_entries, summarize_duplicates, DuplicateGroup, Entry, RootSummary,
};
use crate::os::current_unix_time;
use crate::output::thumbs::HtmlThumbExporter;
use crate::output::units::{
    format_entry_type, format_free_space, format_iso8601, format_last_sync, format_size_human,
    format_unix_time,
};

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn write_html_header(out: &mut (impl Write + ?Sized), title: &str, subtitle: &str) -> io::Result<()> {
    let gen_ts = format_unix_time(current_unix_time());
    writeln!(
        out,
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{}</title>\n<style>\n{REPORT_CSS}\n</style>\n</head>\n<body>\n\
         <header><h1>{}</h1><p class=\"subtitle\">{} — generated {gen_ts}</p></header>\n\
         <main>",
        escape_html(title),
        escape_html(title),
        escape_html(subtitle),
    )
}

fn write_html_footer(out: &mut (impl Write + ?Sized)) -> io::Result<()> {
    writeln!(out, "</main>\n<script>\n{REPORT_JS}\n</script>\n</body>\n</html>")
}

pub fn print_html_roots(summaries: &[RootSummary], out: &mut (impl Write + ?Sized)) -> io::Result<()> {
    write_html_header(
        out,
        "listremo — Storage Roots",
        &format!("{} roots", summaries.len()),
    )?;
    writeln!(
        out,
        "<table><thead><tr><th>Name</th><th>Path</th><th>Files</th><th>Dirs</th>\
         <th>Total Size</th><th>Free Space</th><th>Last Sync</th></tr></thead><tbody>"
    )?;
    for s in summaries {
        let sync_str = format_last_sync(s.root.last_sync, s.root.has_last_sync);
        writeln!(
            out,
            "<tr><td>{}</td><td>{}</td><td data-sort=\"{}\">{}</td><td data-sort=\"{}\">{}</td>\
             <td data-sort=\"{}\">{}</td><td data-sort=\"{}\">{}</td><td>{}</td></tr>",
            escape_html(&s.root.name),
            escape_html(&s.root.path),
            s.file_count,
            s.file_count,
            s.dir_count,
            s.dir_count,
            s.total_size,
            format_size_human(s.total_size),
            if s.root.has_free_space { s.root.free_space } else { 0 },
            format_free_space(s.root.free_space, s.root.has_free_space),
            escape_html(&sync_str),
        )?;
    }
    writeln!(out, "</tbody></table>")?;
    write_html_footer(out)
}

pub fn print_html_entries(
    entries: &[Entry],
    mut exporter: Option<&mut HtmlThumbExporter>,
    out: &mut (impl Write + ?Sized),
) -> io::Result<()> {
    let stats = count_entries(entries);
    write_html_header(
        out,
        "listremo — Entries",
        &format!(
            "{} files, {} dirs, {}",
            stats.file_count,
            stats.dir_count,
            format_size_human(stats.total_size)
        ),
    )?;
    let has_thumbs = exporter.is_some();
    write!(out, "<table><thead><tr>")?;
    if has_thumbs {
        write!(out, "<th>Thumb</th>")?;
    }
    writeln!(
        out,
        "<th>Type</th><th>Root</th><th>Path</th><th>Size</th><th>Modified</th><th>SHA-256</th></tr></thead><tbody>"
    )?;
    for e in entries {
        write!(out, "<tr>")?;
        if let Some(exp) = exporter.as_deref_mut() {
            write_thumb_cell(out, exp, e)?;
        }
        writeln!(
            out,
            "<td>{}</td><td>{}</td><td>{}</td><td data-sort=\"{}\">{}</td><td>{}</td><td class=\"hash\">{}</td></tr>",
            format_entry_type(e.is_dir, false),
            escape_html(&e.root_name),
            escape_html(&e.full_path()),
            e.size,
            format_size_human(e.size),
            escape_html(&format_iso8601(e.mtime)),
            escape_html(&e.sha256),
        )?;
    }
    writeln!(out, "</tbody></table>")?;
    write_html_footer(out)
}

pub fn print_html_duplicates(
    groups: &[DuplicateGroup],
    mut exporter: Option<&mut HtmlThumbExporter>,
    out: &mut (impl Write + ?Sized),
) -> io::Result<()> {
    let stats = summarize_duplicates(groups);
    write_html_header(
        out,
        "listremo — Duplicates",
        &format!(
            "{} groups, {} extra copies, {}",
            stats.group_count,
            stats.duplicate_copies,
            format_size_human(stats.duplicate_bytes)
        ),
    )?;
    for g in groups {
        writeln!(
            out,
            "<section class=\"dup-group\"><h2><span class=\"hash\">{}</span> — {} ({}, {} copies)</h2>",
            escape_html(&g.sha256),
            format_size_human(g.size),
            format_entry_type(g.is_dir, false),
            g.entries.len(),
        )?;
        if !g.is_dir {
            if let Some(exp) = exporter.as_deref_mut() {
                if let Some(t) = exp.try_export(&g.sha256) {
                    writeln!(
                        out,
                        "<img class=\"thumb\" loading=\"lazy\" src=\"{}\" width=\"{}\" height=\"{}\" alt=\"\">",
                        escape_html(&t.href),
                        t.width,
                        t.height,
                    )?;
                }
            }
        }
        writeln!(out, "<ul>")?;
        for e in &g.entries {
            writeln!(out, "<li>{}</li>", escape_html(&e.full_path()))?;
        }
        writeln!(out, "</ul></section>")?;
    }
    write_html_footer(out)
}

pub fn print_html_unique(
    entries: &[Entry],
    exporter: Option<&mut HtmlThumbExporter>,
    out: &mut (impl Write + ?Sized),
) -> io::Result<()> {
    print_html_entries(entries, exporter, out)
}

fn write_thumb_cell(
    out: &mut (impl Write + ?Sized),
    exporter: &mut HtmlThumbExporter,
    e: &Entry,
) -> io::Result<()> {
    if !e.is_dir {
        if let Some(t) = exporter.try_export(&e.sha256) {
            return write!(
                out,
                "<td><img class=\"thumb\" loading=\"lazy\" src=\"{}\" width=\"{}\" height=\"{}\" alt=\"\"></td>",
                escape_html(&t.href),
                t.width,
                t.height,
            );
        }
    }
    write!(out, "<td></td>")
}
