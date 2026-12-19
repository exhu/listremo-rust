use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct NamePattern {
    pub text: String,
    pub use_glob: bool,
}

impl NamePattern {
    pub fn new(text: impl Into<String>, use_glob: bool) -> Self {
        Self {
            text: text.into(),
            use_glob,
        }
    }

    pub fn is_wildcard(&self) -> bool {
        is_wildcard(&self.text, self.use_glob)
    }

    pub fn to_sql_pattern(&self) -> String {
        if self.use_glob {
            self.text.clone()
        } else {
            user_pattern_to_like(&self.text)
        }
    }
}

pub fn has_pattern_wildcard(s: &str) -> bool {
    let mut backslashes = 0usize;
    for b in s.bytes() {
        if b == b'\\' {
            backslashes += 1;
        } else {
            if b == b'%' && backslashes % 2 == 0 {
                return true;
            }
            backslashes = 0;
        }
    }
    false
}

pub fn has_glob_wildcard(s: &str) -> bool {
    s.bytes().any(|b| b == b'*' || b == b'?' || b == b'[')
}

pub fn is_wildcard(s: &str, use_glob: bool) -> bool {
    if use_glob {
        has_glob_wildcard(s)
    } else {
        has_pattern_wildcard(s)
    }
}

pub fn unescape_pattern_escapes(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && (bytes[i + 1] == b'%' || bytes[i + 1] == b'\\')
        {
            out.push(bytes[i + 1] as char);
            i += 2;
        } else {
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

pub fn user_pattern_to_like(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + 8);
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            if i + 1 < bytes.len() && (bytes[i + 1] == b'%' || bytes[i + 1] == b'\\') {
                out.push('\\');
                out.push(bytes[i + 1] as char);
                i += 2;
            } else {
                out.push_str("\\\\");
                i += 1;
            }
        } else if b == b'_' {
            out.push_str("\\_");
            i += 1;
        } else {
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

pub fn escape_like_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        if ch == '%' || ch == '_' || ch == '\\' {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

pub fn parse_ignore_patterns(content: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_string()) {
            result.push(trimmed.to_string());
        }
    }
    result
}

pub fn matches_ignore_list(rel_path: &str, is_dir: bool, patterns: &[String]) -> bool {
    if rel_path.is_empty() || rel_path == "." || patterns.is_empty() {
        return false;
    }
    patterns
        .iter()
        .any(|pat| matches_single_ignore_glob(rel_path, is_dir, pat))
}

fn matches_single_ignore_glob(rel_path: &str, is_dir: bool, raw_pat: &str) -> bool {
    let mut pat = raw_pat;
    while let Some(stripped) = pat.strip_prefix("./") {
        pat = stripped;
    }
    pat = pat.trim_start_matches('/');
    let mut dir_only = false;
    while let Some(stripped) = pat.strip_suffix('/') {
        dir_only = true;
        pat = stripped;
    }
    if pat.is_empty() {
        return false;
    }
    if dir_only && !is_dir {
        return false;
    }
    glob_match(rel_path, pat)
}

/// Glob matcher compatible with D's `std.path.globMatch` (`*`, `?`, `[...]`).
/// `*` matches any sequence of characters including `/`.
pub fn glob_match(text: &str, pattern: &str) -> bool {
    let t: Vec<char> = text.chars().collect();
    let p: Vec<char> = pattern.chars().collect();
    glob_match_chars(&t, &p)
}

fn glob_match_chars(t: &[char], p: &[char]) -> bool {
    let mut ti = 0usize;
    let mut pi = 0usize;
    let mut star_pi: Option<usize> = None;
    let mut star_ti = 0usize;

    while ti < t.len() {
        if pi < p.len() {
            match p[pi] {
                '*' => {
                    star_pi = Some(pi);
                    star_ti = ti;
                    pi += 1;
                    continue;
                }
                '?' => {
                    ti += 1;
                    pi += 1;
                    continue;
                }
                '[' => {
                    if let Some((matched, next_pi)) = match_char_class(&p[pi..], t[ti]) {
                        if matched {
                            ti += 1;
                            pi += next_pi;
                            continue;
                        }
                    } else if t[ti] == '[' {
                        ti += 1;
                        pi += 1;
                        continue;
                    }
                }
                c if c == t[ti] => {
                    ti += 1;
                    pi += 1;
                    continue;
                }
                _ => {}
            }
        }
        if let Some(sp) = star_pi {
            star_ti += 1;
            ti = star_ti;
            pi = sp + 1;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn match_char_class(p: &[char], ch: char) -> Option<(bool, usize)> {
    let mut i = 1usize;
    if i >= p.len() {
        return None;
    }
    let negated = p[i] == '!' || p[i] == '^';
    if negated {
        i += 1;
    }
    let mut matched = false;
    let mut first = true;
    while i < p.len() {
        if p[i] == ']' && !first {
            return Some((if negated { !matched } else { matched }, i + 1));
        }
        first = false;
        if i + 2 < p.len() && p[i + 1] == '-' && p[i + 2] != ']' {
            if ch >= p[i] && ch <= p[i + 2] {
                matched = true;
            }
            i += 3;
        } else {
            if ch == p[i] {
                matched = true;
            }
            i += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards_and_escaping() {
        assert!(has_pattern_wildcard("%"));
        assert!(has_pattern_wildcard("abc%"));
        assert!(!has_pattern_wildcard("abc"));
        assert!(!has_pattern_wildcard("abc\\%def"));
        assert!(has_pattern_wildcard("abc\\\\%def"));
        assert!(!has_pattern_wildcard("abc\\\\\\%def"));

        assert!(has_glob_wildcard("photos/*.jpg"));
        assert!(has_glob_wildcard("a?b"));
        assert!(has_glob_wildcard("[0-9]"));
        assert!(!has_glob_wildcard("normal_name"));

        assert_eq!(unescape_pattern_escapes("100\\%done"), "100%done");
        assert_eq!(unescape_pattern_escapes("path\\\\file"), "path\\file");
        assert_eq!(user_pattern_to_like("photo_1.jpg"), "photo\\_1.jpg");
        assert_eq!(user_pattern_to_like("100%_done"), "100%\\_done");
        assert_eq!(user_pattern_to_like("100\\%done"), "100\\%done");
        assert_eq!(user_pattern_to_like("path\\file"), "path\\\\file");
        assert_eq!(escape_like_literal("100%_done\\"), "100\\%\\_done\\\\");
    }

    #[test]
    fn ignore_patterns_and_globs() {
        let parsed = parse_ignore_patterns("  *~  \n\n#*#\r\n*~ \n  build/ \n");
        assert_eq!(parsed, vec!["*~", "#*#", "build/"]);

        let globs = vec!["*~".to_string(), "build/".to_string(), "tmp/*".to_string()];
        assert!(matches_ignore_list("abc.d~", false, &globs));
        assert!(matches_ignore_list("sub/abc.d~", false, &globs));
        assert!(!matches_ignore_list("abc.d", false, &globs));
        assert!(matches_ignore_list("build", true, &globs));
        assert!(!matches_ignore_list("build", false, &globs));
        assert!(!matches_ignore_list("tmp", true, &globs));
        assert!(matches_ignore_list("tmp/a.txt", false, &globs));
        assert!(matches_ignore_list("tmp/sub", true, &globs));
        assert!(!matches_ignore_list(".", true, &globs));
    }
}
