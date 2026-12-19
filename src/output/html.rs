use std::collections::HashMap;
use std::io::{self, Write};

use crate::assets::{REPORT_CSS, REPORT_JS};
use crate::model::{
    count_entries, summarize_duplicates, DuplicateGroup, Entry, RootSummary,
};
use crate::output::options::OutputOptions;
use crate::output::thumbs::{ExportedThumb, HtmlThumbExporter};
use crate::output::units::{
    format_entry_type, format_free_space, format_hash, format_last_sync, format_size_human,
    format_unix_time,
};

pub fn print_html_roots(
    summaries: &[RootSummary],
    _options: &OutputOptions,
    out: &mut (impl Write + ?Sized),
) -> io::Result<()> {
    write_html_doc_header(out, "listremo - Roots")?;
    write_page_header(
        out,
        &PageHeader {
            title: "Storage Roots",
            badge_text: &format!("{} root(s)", summaries.len()),
            with_tree_controls: false,
        },
    )?;

    if summaries.is_empty() {
        writeln!(out, "  <p class=\"empty\">No storage roots registered.</p>")?;
    } else {
        render_roots_table(summaries, out)?;
    }

    write_html_doc_footer(out)
}

/// `thumb_exporter` may be `None` to render without thumbnails.
pub fn print_html_entries(
    entries: &[Entry],
    options: &OutputOptions,
    thumb_exporter: Option<&mut HtmlThumbExporter>,
    out: &mut (impl Write + ?Sized),
) -> io::Result<()> {
    write_html_doc_header(out, "listremo - Entries")?;

    let stats = count_entries(entries);
    let badge_text = format!(
        "{} files, {} dirs ({})",
        stats.file_count,
        stats.dir_count,
        format_size_human(stats.total_size),
    );
    write_page_header(
        out,
        &PageHeader {
            title: "Catalog Entries",
            badge_text: &badge_text,
            with_tree_controls: true,
        },
    )?;

    if entries.is_empty() {
        writeln!(out, "  <p class=\"empty\">No entries found.</p>")?;
    } else {
        let mut writer = HtmlWriter {
            out,
            options,
            thumb_exporter,
        };
        render_entry_trees(entries, &mut writer)?;
    }

    write_html_doc_footer(out)
}

/// `thumb_exporter` may be `None` to render without thumbnails.
pub fn print_html_duplicates(
    groups: &[DuplicateGroup],
    options: &OutputOptions,
    thumb_exporter: Option<&mut HtmlThumbExporter>,
    out: &mut (impl Write + ?Sized),
) -> io::Result<()> {
    write_html_doc_header(out, "listremo - Duplicates")?;

    let stats = summarize_duplicates(groups);
    let badge_text = format!(
        "{} groups, {} duplicate copies ({})",
        stats.group_count,
        stats.duplicate_copies,
        format_size_human(stats.duplicate_bytes),
    );
    write_page_header(
        out,
        &PageHeader {
            title: "Duplicate Entries",
            badge_text: &badge_text,
            with_tree_controls: true,
        },
    )?;

    if groups.is_empty() {
        writeln!(out, "  <p class=\"empty\">No duplicate entries found.</p>")?;
    } else {
        let mut writer = HtmlWriter {
            out,
            options,
            thumb_exporter,
        };
        for (idx, g) in groups.iter().enumerate() {
            render_duplicate_group(g, idx + 1, &mut writer)?;
        }
    }

    write_html_doc_footer(out)
}

/// `thumb_exporter` may be `None` to render without thumbnails.
pub fn print_html_unique(
    entries: &[Entry],
    options: &OutputOptions,
    thumb_exporter: Option<&mut HtmlThumbExporter>,
    out: &mut (impl Write + ?Sized),
) -> io::Result<()> {
    write_html_doc_header(out, "listremo - Unique Entries")?;

    let stats = count_entries(entries);
    let badge_text = format!(
        "{} unique ({} files, {} dirs, {})",
        entries.len(),
        stats.file_count,
        stats.dir_count,
        format_size_human(stats.total_size),
    );
    write_page_header(
        out,
        &PageHeader {
            title: "Unique Entries",
            badge_text: &badge_text,
            with_tree_controls: true,
        },
    )?;

    if entries.is_empty() {
        writeln!(out, "  <p class=\"empty\">No unique entries found.</p>")?;
    } else {
        let mut writer = HtmlWriter {
            out,
            options,
            thumb_exporter,
        };
        render_entry_trees(entries, &mut writer)?;
    }

    write_html_doc_footer(out)
}

pub fn escape_html(s: &str) -> String {
    if !s
        .bytes()
        .any(|b| matches!(b, b'&' | b'<' | b'>' | b'"' | b'\''))
    {
        return s.to_string();
    }

    let mut out = String::with_capacity(s.len() + 16);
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

struct HtmlWriter<'a, W: Write + ?Sized> {
    out: &'a mut W,
    options: &'a OutputOptions,
    thumb_exporter: Option<&'a mut HtmlThumbExporter>,
}

#[derive(Clone, Default)]
struct HtmlNodeMeta {
    size: u64,
    mtime: i64,
    sha256: String,
    has_meta: bool,
}

struct HtmlFileLeaf {
    name: String,
    meta: HtmlNodeMeta,
}

struct HtmlDirNode {
    name: String,
    meta: HtmlNodeMeta,
    dirs: Vec<HtmlDirNode>,
    files: Vec<HtmlFileLeaf>,
    dir_index_by_name: HashMap<String, usize>,
}

impl HtmlDirNode {
    fn new(name: String) -> Self {
        Self {
            name,
            meta: HtmlNodeMeta::default(),
            dirs: Vec::new(),
            files: Vec::new(),
            dir_index_by_name: HashMap::new(),
        }
    }

    fn set_meta(&mut self, e: &Entry) {
        self.meta = HtmlNodeMeta {
            size: e.size,
            mtime: e.mtime,
            sha256: e.sha256.clone(),
            has_meta: true,
        };
    }

    fn get_or_create_dir(&mut self, dir_name: &str) -> &mut HtmlDirNode {
        if let Some(&idx) = self.dir_index_by_name.get(dir_name) {
            return &mut self.dirs[idx];
        }
        let new_idx = self.dirs.len();
        self.dirs.push(HtmlDirNode::new(dir_name.to_string()));
        self.dir_index_by_name.insert(dir_name.to_string(), new_idx);
        &mut self.dirs[new_idx]
    }

    fn add_file(&mut self, file_leaf: HtmlFileLeaf) {
        self.files.push(file_leaf);
    }

    fn sort_children(&mut self) {
        self.dirs.sort_by(|a, b| a.name.cmp(&b.name));
        self.files.sort_by(|a, b| a.name.cmp(&b.name));
        for d in &mut self.dirs {
            d.sort_children();
        }
    }
}

struct HtmlTreeRoot {
    root_name: String,
    root_node: HtmlDirNode,
}

struct PageHeader<'a> {
    title: &'a str,
    badge_text: &'a str,
    with_tree_controls: bool,
}

fn write_page_header(out: &mut (impl Write + ?Sized), header: &PageHeader<'_>) -> io::Result<()> {
    writeln!(out, "  <div class=\"header\">")?;
    writeln!(out, "    <h1 class=\"title\">{}</h1>", escape_html(header.title))?;
    if header.with_tree_controls {
        writeln!(out, "    <div class=\"toolbar\">")?;
        writeln!(
            out,
            "      <span class=\"badge\">{}</span>",
            escape_html(header.badge_text),
        )?;
        writeln!(
            out,
            "      <button type=\"button\" class=\"btn\" onclick=\"toggleAll(true)\">Expand All</button>"
        )?;
        writeln!(
            out,
            "      <button type=\"button\" class=\"btn\" onclick=\"toggleAll(false)\">Collapse All</button>"
        )?;
        writeln!(out, "    </div>")?;
    } else {
        writeln!(
            out,
            "    <span class=\"badge\">{}</span>",
            escape_html(header.badge_text),
        )?;
    }
    writeln!(out, "  </div>")
}

fn render_roots_table(
    summaries: &[RootSummary],
    out: &mut (impl Write + ?Sized),
) -> io::Result<()> {
    writeln!(out, "  <table class=\"roots-table\">")?;
    writeln!(out, "    <thead><tr>")?;
    writeln!(out, "      <th>NAME</th>")?;
    writeln!(out, "      <th>PATH</th>")?;
    writeln!(out, "      <th>LAST SYNC</th>")?;
    writeln!(out, "      <th style=\"text-align:right\">FILES</th>")?;
    writeln!(out, "      <th style=\"text-align:right\">DIRS</th>")?;
    writeln!(out, "      <th style=\"text-align:right\">TOTAL SIZE</th>")?;
    writeln!(out, "      <th style=\"text-align:right\">FREE SPACE</th>")?;
    writeln!(out, "    </tr></thead>")?;
    writeln!(out, "    <tbody>")?;

    for s in summaries {
        render_root_row(s, out)?;
    }

    writeln!(out, "    </tbody>")?;
    writeln!(out, "  </table>")
}

fn render_root_row(s: &RootSummary, out: &mut (impl Write + ?Sized)) -> io::Result<()> {
    let sync_str = format_last_sync(s.root.last_sync, s.root.has_last_sync);
    let free_str = format_free_space(s.root.free_space, s.root.has_free_space);
    writeln!(out, "      <tr>")?;
    writeln!(out, "        <td><strong>{}</strong></td>", escape_html(&s.root.name))?;
    writeln!(out, "        <td><code>{}</code></td>", escape_html(&s.root.path))?;
    writeln!(out, "        <td>{}</td>", escape_html(&sync_str))?;
    writeln!(out, "        <td style=\"text-align:right\">{}</td>", s.file_count)?;
    writeln!(out, "        <td style=\"text-align:right\">{}</td>", s.dir_count)?;
    writeln!(
        out,
        "        <td style=\"text-align:right\">{}</td>",
        escape_html(&format_size_human(s.total_size)),
    )?;
    writeln!(
        out,
        "        <td style=\"text-align:right\">{}</td>",
        escape_html(&free_str),
    )?;
    writeln!(out, "      </tr>")
}

fn render_duplicate_group<W: Write + ?Sized>(
    g: &DuplicateGroup,
    group_num: usize,
    writer: &mut HtmlWriter<'_, W>,
) -> io::Result<()> {
    let type_str = format_entry_type(g.is_dir, false);
    let h_str = format_hash(&g.sha256, writer.options.full_hash);
    let size_str = format_size_human(g.size);

    writeln!(writer.out, "  <details class=\"tree-dir dup-group\" open>")?;
    writeln!(writer.out, "    <summary class=\"dir-summary\">")?;
    writeln!(writer.out, "      <span class=\"chevron\">&#9654;</span>")?;
    if !g.is_dir {
        if let Some(exp) = writer.thumb_exporter.as_deref_mut() {
            if let Some(thumb) = exp.try_export(&g.sha256) {
                render_thumbnail(&thumb, &format!("Group {group_num}"), writer.out)?;
            }
        }
    }
    writeln!(
        writer.out,
        "      <span class=\"name\">[{type_str}] Group {group_num}: <span class=\"hash-text\" title=\"{}\">{}</span></span>",
        escape_html(&g.sha256),
        escape_html(h_str),
    )?;
    writeln!(writer.out, "      <span class=\"meta\">")?;
    writeln!(
        writer.out,
        "        <span class=\"meta-size\">{}</span>",
        escape_html(&size_str),
    )?;
    writeln!(
        writer.out,
        "        <span class=\"meta-copies\">{} copies</span>",
        g.entries.len(),
    )?;
    writeln!(writer.out, "      </span>")?;
    writeln!(writer.out, "    </summary>")?;
    writeln!(writer.out, "    <div class=\"dup-content\">")?;
    render_entry_trees(&g.entries, writer)?;
    writeln!(writer.out, "    </div>")?;
    writeln!(writer.out, "  </details>")
}

fn render_entry_trees<W: Write + ?Sized>(
    entries: &[Entry],
    writer: &mut HtmlWriter<'_, W>,
) -> io::Result<()> {
    let trees = build_html_tree(entries);
    for tree in &trees {
        render_tree_root(tree, writer)?;
    }
    Ok(())
}

fn build_html_tree(entries: &[Entry]) -> Vec<HtmlTreeRoot> {
    let mut root_map: HashMap<String, HtmlDirNode> = HashMap::new();
    let mut root_order: Vec<String> = Vec::new();

    for e in entries {
        let r_name = if e.root_name.is_empty() {
            "/"
        } else {
            e.root_name.as_str()
        };
        if !root_map.contains_key(r_name) {
            root_map.insert(r_name.to_string(), HtmlDirNode::new(r_name.to_string()));
            root_order.push(r_name.to_string());
        }
        let root_node = root_map.get_mut(r_name).unwrap();

        if e.rel_path == "." || e.rel_path.is_empty() {
            root_node.set_meta(e);
            continue;
        }

        insert_entry(root_node, e);
    }

    let mut result = Vec::with_capacity(root_order.len());
    for r_name in root_order {
        let mut root_node = root_map.remove(&r_name).unwrap();
        root_node.sort_children();
        result.push(HtmlTreeRoot {
            root_name: r_name,
            root_node,
        });
    }
    result
}

fn insert_entry(root_node: &mut HtmlDirNode, e: &Entry) {
    let mut current = root_node;
    let mut last_part = "";
    for part in e.rel_path.split('/') {
        if part.is_empty() {
            continue;
        }
        if !last_part.is_empty() {
            current = current.get_or_create_dir(last_part);
        }
        last_part = part;
    }
    if last_part.is_empty() {
        return;
    }

    if e.is_dir {
        let dir_node = current.get_or_create_dir(last_part);
        dir_node.set_meta(e);
    } else {
        let meta = HtmlNodeMeta {
            size: e.size,
            mtime: e.mtime,
            sha256: e.sha256.clone(),
            has_meta: true,
        };
        current.add_file(HtmlFileLeaf {
            name: last_part.to_string(),
            meta,
        });
    }
}

fn render_tree_root<W: Write + ?Sized>(
    tree: &HtmlTreeRoot,
    writer: &mut HtmlWriter<'_, W>,
) -> io::Result<()> {
    writeln!(writer.out, "  <div class=\"root-tree\">")?;
    let label_html = format!("<strong>{}:/</strong>", escape_html(&tree.root_name));
    render_dir_details(&tree.root_node, &label_html, writer)?;
    writeln!(writer.out, "  </div>")
}

fn render_directory_node<W: Write + ?Sized>(
    node: &HtmlDirNode,
    writer: &mut HtmlWriter<'_, W>,
) -> io::Result<()> {
    writeln!(writer.out, "        <li class=\"tree-node\">")?;
    let label_html = escape_html(&node.name);
    render_dir_details(node, &label_html, writer)?;
    writeln!(writer.out, "        </li>")
}

fn render_dir_details<W: Write + ?Sized>(
    node: &HtmlDirNode,
    label_html: &str,
    writer: &mut HtmlWriter<'_, W>,
) -> io::Result<()> {
    writeln!(writer.out, "    <details class=\"tree-dir\" open>")?;
    writeln!(writer.out, "      <summary class=\"dir-summary\">")?;
    writeln!(writer.out, "        <span class=\"chevron\">&#9654;</span>")?;
    writeln!(writer.out, "        <span class=\"icon\">&#128193;</span>")?;
    writeln!(writer.out, "        <span class=\"name\">{label_html}</span>")?;
    render_node_meta(&node.meta, writer.options, writer.out)?;
    writeln!(writer.out, "      </summary>")?;
    writeln!(writer.out, "      <ul class=\"tree-children\">")?;

    for d in &node.dirs {
        render_directory_node(d, writer)?;
    }
    for f in &node.files {
        render_file_leaf(f, writer)?;
    }

    writeln!(writer.out, "      </ul>")?;
    writeln!(writer.out, "    </details>")
}

fn render_file_leaf<W: Write + ?Sized>(
    leaf: &HtmlFileLeaf,
    writer: &mut HtmlWriter<'_, W>,
) -> io::Result<()> {
    writeln!(writer.out, "        <li class=\"tree-leaf\">")?;
    writeln!(writer.out, "          <div class=\"tree-file\">")?;
    writeln!(writer.out, "            <span class=\"spacer\"></span>")?;
    let mut rendered_thumb = false;
    if leaf.meta.has_meta {
        if let Some(exp) = writer.thumb_exporter.as_deref_mut() {
            if let Some(thumb) = exp.try_export(&leaf.meta.sha256) {
                render_thumbnail(&thumb, &leaf.name, writer.out)?;
                rendered_thumb = true;
            }
        }
    }
    if !rendered_thumb {
        writeln!(writer.out, "            <span class=\"icon\">&#128196;</span>")?;
    }
    writeln!(
        writer.out,
        "            <span class=\"name\">{}</span>",
        escape_html(&leaf.name),
    )?;
    render_node_meta(&leaf.meta, writer.options, writer.out)?;
    writeln!(writer.out, "          </div>")?;
    writeln!(writer.out, "        </li>")
}

fn render_thumbnail(
    thumb: &ExportedThumb,
    alt_text: &str,
    out: &mut (impl Write + ?Sized),
) -> io::Result<()> {
    let esc_href = escape_html(&thumb.href);
    let esc_alt = escape_html(alt_text);
    if thumb.width > 0 && thumb.height > 0 {
        writeln!(
            out,
            "            <a class=\"thumb-link\" href=\"{esc_href}\" target=\"_blank\" rel=\"noopener\"><img class=\"thumb-img\" src=\"{esc_href}\" alt=\"{esc_alt}\" loading=\"lazy\" width=\"{}\" height=\"{}\"></a>",
            thumb.width, thumb.height,
        )
    } else {
        writeln!(
            out,
            "            <a class=\"thumb-link\" href=\"{esc_href}\" target=\"_blank\" rel=\"noopener\"><img class=\"thumb-img\" src=\"{esc_href}\" alt=\"{esc_alt}\" loading=\"lazy\"></a>",
        )
    }
}

fn render_node_meta(
    meta: &HtmlNodeMeta,
    options: &OutputOptions,
    out: &mut (impl Write + ?Sized),
) -> io::Result<()> {
    writeln!(out, "            <span class=\"meta\">")?;
    if meta.has_meta {
        let size_str = format_size_human(meta.size);
        let mtime_str = format_unix_time(meta.mtime);
        let h_str = format_hash(&meta.sha256, options.full_hash);
        writeln!(out, "              <span class=\"meta-size\">{size_str}</span>")?;
        writeln!(out, "              <span class=\"meta-mtime\">{mtime_str}</span>")?;
        writeln!(
            out,
            "              <span class=\"meta-hash\" title=\"{}\">{}</span>",
            escape_html(&meta.sha256),
            escape_html(h_str),
        )?;
    } else {
        writeln!(out, "              <span class=\"meta-size\">-</span>")?;
        writeln!(out, "              <span class=\"meta-mtime\">-</span>")?;
        writeln!(out, "              <span class=\"meta-hash\">-</span>")?;
    }
    writeln!(out, "            </span>")
}

fn write_html_doc_header(out: &mut (impl Write + ?Sized), page_title: &str) -> io::Result<()> {
    writeln!(out, "<!DOCTYPE html>")?;
    writeln!(out, "<html lang=\"en\">")?;
    writeln!(out, "<head>")?;
    writeln!(out, "  <meta charset=\"utf-8\">")?;
    writeln!(
        out,
        "  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">"
    )?;
    writeln!(out, "  <title>{}</title>", escape_html(page_title))?;
    writeln!(out, "  <style>")?;
    write!(out, "{REPORT_CSS}")?;
    writeln!(out, "  </style>")?;
    writeln!(out, "</head>")?;
    writeln!(out, "<body>")?;
    writeln!(out, "  <div class=\"container\">")
}

fn write_html_doc_footer(out: &mut (impl Write + ?Sized)) -> io::Result<()> {
    writeln!(out, "  </div>")?;
    writeln!(out, "  <script>")?;
    write!(out, "{REPORT_JS}")?;
    writeln!(out, "  </script>")?;
    writeln!(out, "</body>")?;
    writeln!(out, "</html>")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Root;

    fn sample_entries() -> Vec<Entry> {
        vec![
            Entry {
                id: 1,
                root_id: 1,
                root_name: "r1".into(),
                rel_path: ".".into(),
                parent_path: None,
                name: "r1".into(),
                is_dir: true,
                size: 1000,
                mtime: 100,
                sha256: "dir_hash".into(),
            },
            Entry {
                id: 2,
                root_id: 1,
                root_name: "r1".into(),
                rel_path: "/docs/".into(),
                parent_path: Some(".".into()),
                name: "docs".into(),
                is_dir: true,
                size: 600,
                mtime: 100,
                sha256: "docs_hash".into(),
            },
            Entry {
                id: 3,
                root_id: 1,
                root_name: "r1".into(),
                rel_path: "docs/a.txt".into(),
                parent_path: Some("docs".into()),
                name: "a.txt".into(),
                is_dir: false,
                size: 300,
                mtime: 100,
                sha256: "a_hash".into(),
            },
            Entry {
                id: 4,
                root_id: 1,
                root_name: "r1".into(),
                rel_path: "docs/b.txt".into(),
                parent_path: Some("docs".into()),
                name: "b.txt".into(),
                is_dir: false,
                size: 300,
                mtime: 100,
                sha256: "b_hash".into(),
            },
            Entry {
                id: 5,
                root_id: 1,
                root_name: "r1".into(),
                rel_path: "root_file.txt".into(),
                parent_path: Some(".".into()),
                name: "root_file.txt".into(),
                is_dir: false,
                size: 400,
                mtime: 100,
                sha256: "rf".into(),
            },
        ]
    }

    #[test]
    fn escape_html_cases() {
        assert_eq!(escape_html("hello"), "hello");
        assert_eq!(
            escape_html("<b>\"one\" & 'two'</b>"),
            "&lt;b&gt;&quot;one&quot; &amp; &#39;two&#39;&lt;/b&gt;"
        );
        assert_eq!(
            escape_html("<тест> & '日本語'"),
            "&lt;тест&gt; &amp; &#39;日本語&#39;"
        );
    }

    #[test]
    fn build_html_tree_structure() {
        let entries = sample_entries();
        let trees = build_html_tree(&entries);
        assert_eq!(trees.len(), 1);
        assert_eq!(trees[0].root_name, "r1");
        assert_eq!(trees[0].root_node.dirs.len(), 1);
        assert_eq!(trees[0].root_node.dirs[0].name, "docs");
        assert_eq!(trees[0].root_node.dirs[0].files.len(), 2);
        assert_eq!(trees[0].root_node.dirs[0].files[0].name, "a.txt");
        assert_eq!(trees[0].root_node.dirs[0].files[1].name, "b.txt");
        assert_eq!(trees[0].root_node.files.len(), 1);
        assert_eq!(trees[0].root_node.files[0].name, "root_file.txt");
    }

    #[test]
    fn html_rendering_matches_d_structure() {
        let entries = sample_entries();
        let opts = OutputOptions::default();

        let mut buf = Vec::new();
        print_html_entries(&entries, &opts, None, &mut buf).unwrap();
        let entries_html = String::from_utf8(buf).unwrap();
        assert!(entries_html.contains("<!DOCTYPE html>"));
        assert!(entries_html.contains("<title>listremo - Entries</title>"));
        assert!(entries_html.contains("class=\"container\""));
        assert!(entries_html.contains("class=\"toolbar\""));
        assert!(entries_html.contains("onclick=\"toggleAll(true)\""));
        assert!(entries_html.contains("class=\"tree-dir\""));
        assert!(entries_html.contains("class=\"tree-file\""));
        assert!(entries_html.contains("a.txt"));
        assert!(entries_html.contains("docs"));

        let roots = vec![RootSummary {
            root: Root {
                id: 1,
                name: "backup".into(),
                path: "/mnt/backup".into(),
                has_last_sync: true,
                last_sync: 1_700_000_000,
                has_free_space: true,
                free_space: 1024 * 1024 * 500,
                created_at: 0,
            },
            file_count: 10,
            dir_count: 2,
            total_size: 1024 * 1024 * 50,
        }];
        let mut buf = Vec::new();
        print_html_roots(&roots, &opts, &mut buf).unwrap();
        let roots_html = String::from_utf8(buf).unwrap();
        assert!(roots_html.contains("class=\"roots-table\""));
        assert!(roots_html.contains("<th>LAST SYNC</th>"));
        assert!(roots_html.contains("backup"));

        let dups = vec![DuplicateGroup {
            sha256: "dup_hash_123456789".into(),
            size: 300,
            is_dir: false,
            entries: vec![entries[2].clone(), entries[3].clone()],
        }];
        let mut buf = Vec::new();
        print_html_duplicates(&dups, &opts, None, &mut buf).unwrap();
        let dups_html = String::from_utf8(buf).unwrap();
        assert!(dups_html.contains("class=\"tree-dir dup-group\""));
        assert!(dups_html.contains("title=\"dup_hash_123456789\""));
        assert!(dups_html.contains(">dup_hash_123<"));

        let mut buf = Vec::new();
        print_html_unique(&entries[2..4], &opts, None, &mut buf).unwrap();
        let uniq_html = String::from_utf8(buf).unwrap();
        assert!(uniq_html.contains("<title>listremo - Unique Entries</title>"));
        assert!(uniq_html.contains("Unique Entries"));
    }

    #[test]
    fn html_empty_states() {
        let opts = OutputOptions::default();

        let mut buf = Vec::new();
        print_html_roots(&[], &opts, &mut buf).unwrap();
        assert!(String::from_utf8(buf)
            .unwrap()
            .contains("No storage roots registered."));

        let mut buf = Vec::new();
        print_html_entries(&[], &opts, None, &mut buf).unwrap();
        assert!(String::from_utf8(buf)
            .unwrap()
            .contains("No entries found."));

        let mut buf = Vec::new();
        print_html_duplicates(&[], &opts, None, &mut buf).unwrap();
        assert!(String::from_utf8(buf)
            .unwrap()
            .contains("No duplicate entries found."));

        let mut buf = Vec::new();
        print_html_unique(&[], &opts, None, &mut buf).unwrap();
        assert!(String::from_utf8(buf)
            .unwrap()
            .contains("No unique entries found."));
    }
}
