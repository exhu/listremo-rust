use std::fs::File;
use std::io::{self, BufWriter, Write};

use crate::model::{DuplicateGroup, Entry, RootSummary};
use crate::output::console::{
    print_console_duplicates, print_console_entries, print_console_roots, print_console_unique,
};
use crate::output::csv::{
    print_csv_duplicates, print_csv_entries, print_csv_roots, print_csv_unique,
};
use crate::output::html::{
    print_html_duplicates, print_html_entries, print_html_roots, print_html_unique,
};
use crate::output::options::{OutputFormat, OutputOptions};
use crate::output::thumbs::HtmlThumbExporter;

fn with_output<F>(opts: &OutputOptions, f: F) -> Result<(), String>
where
    F: FnOnce(&mut dyn Write) -> io::Result<()>,
{
    match opts.output_path.as_deref() {
        Some(path) => {
            let file = File::create(path)
                .map_err(|e| format!("Failed to open output file '{path}': {e}"))?;
            let mut writer = BufWriter::new(file);
            f(&mut writer).map_err(|e| format!("Failed writing output: {e}"))?;
            writer.flush().map_err(|e| format!("Failed flushing output: {e}"))
        }
        None => {
            let stdout = io::stdout();
            let mut handle = stdout.lock();
            f(&mut handle).map_err(|e| format!("Failed writing stdout: {e}"))?;
            handle.flush().map_err(|e| format!("Failed flushing stdout: {e}"))
        }
    }
}

fn open_exporter(opts: &OutputOptions) -> Result<Option<HtmlThumbExporter>, String> {
    if opts.format != OutputFormat::Html || opts.thumbs.thumbs_db_path.is_empty() {
        return Ok(None);
    }
    let out_path = opts.output_path.as_deref().unwrap_or("");
    Ok(Some(HtmlThumbExporter::open(&opts.thumbs, out_path)?))
}

pub fn output_roots(summaries: &[RootSummary], opts: &OutputOptions) -> Result<(), String> {
    with_output(opts, |out| match opts.format {
        OutputFormat::Console => print_console_roots(summaries, &opts.styler, out),
        OutputFormat::Csv => print_csv_roots(summaries, out),
        OutputFormat::Html => print_html_roots(summaries, opts, out),
    })
}

pub fn output_entries(entries: &[Entry], opts: &OutputOptions) -> Result<(), String> {
    let mut exporter = open_exporter(opts)?;
    with_output(opts, |out| match opts.format {
        OutputFormat::Console => print_console_entries(entries, &opts.styler, opts.full_hash, out),
        OutputFormat::Csv => print_csv_entries(entries, out),
        OutputFormat::Html => print_html_entries(entries, opts, exporter.as_mut(), out),
    })
}

pub fn output_duplicates(groups: &[DuplicateGroup], opts: &OutputOptions) -> Result<(), String> {
    let mut exporter = open_exporter(opts)?;
    with_output(opts, |out| match opts.format {
        OutputFormat::Console => {
            print_console_duplicates(groups, &opts.styler, opts.full_hash, out)
        }
        OutputFormat::Csv => print_csv_duplicates(groups, out),
        OutputFormat::Html => print_html_duplicates(groups, opts, exporter.as_mut(), out),
    })
}

pub fn output_unique(entries: &[Entry], opts: &OutputOptions) -> Result<(), String> {
    let mut exporter = open_exporter(opts)?;
    with_output(opts, |out| match opts.format {
        OutputFormat::Console => print_console_unique(entries, &opts.styler, opts.full_hash, out),
        OutputFormat::Csv => print_csv_unique(entries, out),
        OutputFormat::Html => print_html_unique(entries, opts, exporter.as_mut(), out),
    })
}
