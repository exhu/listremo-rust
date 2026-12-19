use std::io::{self, Write};

use crate::model::{DuplicateGroup, Entry, RootSummary};
use crate::output::units::{format_entry_type, format_iso8601};

pub fn print_csv_roots(summaries: &[RootSummary], out: &mut (impl Write + ?Sized)) -> io::Result<()> {
    writeln!(out, "name,path,last_sync,file_count,dir_count,total_size,free_space")?;
    for s in summaries {
        let sync_str = if s.root.has_last_sync {
            format_iso8601(s.root.last_sync)
        } else {
            String::new()
        };
        write_csv_field(out, &s.root.name)?;
        write!(out, ",")?;
        write_csv_field(out, &s.root.path)?;
        write!(
            out,
            ",{sync_str},{},{},{},",
            s.file_count, s.dir_count, s.total_size
        )?;
        if s.root.has_free_space {
            writeln!(out, "{}", s.root.free_space)?;
        } else {
            writeln!(out)?;
        }
    }
    Ok(())
}

pub fn print_csv_entries(entries: &[Entry], out: &mut (impl Write + ?Sized)) -> io::Result<()> {
    writeln!(out, "root,full_path,rel_path,type,size,mtime,sha256")?;
    for e in entries {
        write_csv_field(out, &e.root_name)?;
        write!(out, ",")?;
        write_csv_field(out, &e.full_path())?;
        write!(out, ",")?;
        write_csv_field(out, &e.rel_path)?;
        write!(
            out,
            ",{},{},{},",
            format_entry_type(e.is_dir, true),
            e.size,
            format_iso8601(e.mtime)
        )?;
        write_csv_field(out, &e.sha256)?;
        writeln!(out)?;
    }
    Ok(())
}

pub fn print_csv_duplicates(groups: &[DuplicateGroup], out: &mut (impl Write + ?Sized)) -> io::Result<()> {
    writeln!(out, "sha256,size,type,root,full_path,rel_path,mtime")?;
    for g in groups {
        for e in &g.entries {
            write_hash_query_row(e, out)?;
        }
    }
    Ok(())
}

pub fn print_csv_unique(entries: &[Entry], out: &mut (impl Write + ?Sized)) -> io::Result<()> {
    writeln!(out, "sha256,size,type,root,full_path,rel_path,mtime")?;
    for e in entries {
        write_hash_query_row(e, out)?;
    }
    Ok(())
}

fn write_hash_query_row(e: &Entry, out: &mut (impl Write + ?Sized)) -> io::Result<()> {
    write_csv_field(out, &e.sha256)?;
    write!(out, ",{},{},", e.size, format_entry_type(e.is_dir, true))?;
    write_csv_field(out, &e.root_name)?;
    write!(out, ",")?;
    write_csv_field(out, &e.full_path())?;
    write!(out, ",")?;
    write_csv_field(out, &e.rel_path)?;
    writeln!(out, ",{}", format_iso8601(e.mtime))
}

fn needs_csv_quoting(val: &str) -> bool {
    val.bytes()
        .any(|b| b == b',' || b == b'"' || b == b'\n' || b == b'\r')
}

fn write_csv_field(out: &mut (impl Write + ?Sized), val: &str) -> io::Result<()> {
    if !needs_csv_quoting(val) {
        return out.write_all(val.as_bytes());
    }
    out.write_all(b"\"")?;
    for ch in val.chars() {
        if ch == '"' {
            out.write_all(b"\"\"")?;
        } else {
            let mut buf = [0u8; 4];
            out.write_all(ch.encode_utf8(&mut buf).as_bytes())?;
        }
    }
    out.write_all(b"\"")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{make_entry, Root};

    #[test]
    fn csv_escaping_and_headers() {
        let r1 = Root {
            id: 1,
            name: "r1".into(),
            path: "/mnt/r1".into(),
            created_at: 1000,
            last_sync: 1_700_000_000,
            free_space: 5000,
            has_last_sync: true,
            has_free_space: true,
        };
        let mut buf = Vec::new();
        print_csv_roots(
            &[RootSummary {
                root: r1,
                file_count: 5,
                dir_count: 1,
                total_size: 100,
            }],
            &mut buf,
        )
        .unwrap();
        let out = String::from_utf8(buf).unwrap();
        assert!(out.starts_with("name,path,last_sync,file_count,dir_count,total_size,free_space\n"));
        assert!(out.trim_end().ends_with(",5000"));

        let e_plain = make_entry(1, 1, "r1", "doc.txt", false, 10, 1_700_000_000, "abc");
        let e_quoted = make_entry(2, 1, "r1", "a,b\"c.txt", false, 20, 1_700_000_000, "def");
        let mut ebuf = Vec::new();
        print_csv_entries(&[e_plain, e_quoted], &mut ebuf).unwrap();
        let eout = String::from_utf8(ebuf).unwrap();
        assert!(eout.contains("r1,r1:/doc.txt,doc.txt,F,10,"));
        assert!(eout.contains(r#"r1,"r1:/a,b""c.txt","a,b""c.txt",F,20,"#));
    }
}
