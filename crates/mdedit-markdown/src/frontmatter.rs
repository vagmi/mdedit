//! Locating YAML frontmatter: a `---` line at the very start of a note, up to
//! the next `---` (or `...`) line.

use std::ops::Range;

/// Byte range of the frontmatter, from the opening `---` to the end of the
/// closing fence line (without its line break). `None` if the note has none.
pub fn frontmatter_range(source: &str) -> Option<Range<usize>> {
    let first_end = source.find('\n')?;
    if source[..first_end].trim_end_matches('\r') != "---" {
        return None;
    }
    let mut offset = first_end + 1;
    for line in source[offset..].split_inclusive('\n') {
        let content = line.trim_end_matches('\n').trim_end_matches('\r');
        if content == "---" || content == "..." {
            return Some(0..offset + content.len());
        }
        offset += line.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_frontmatter() {
        let src = "---\ntags: [a]\n---\n# Title\n";
        let r = frontmatter_range(src).unwrap();
        assert_eq!(&src[r], "---\ntags: [a]\n---");
        let crlf = "---\r\ntitle: x\r\n...\r\nbody";
        assert_eq!(
            &crlf[frontmatter_range(crlf).unwrap()],
            "---\r\ntitle: x\r\n..."
        );
        assert_eq!(frontmatter_range("---\n---"), Some(0..7));
    }

    #[test]
    fn rejects_non_frontmatter() {
        assert_eq!(frontmatter_range("# Title\n---\nx\n---\n"), None);
        assert_eq!(frontmatter_range("---\nunclosed\n"), None);
        assert_eq!(frontmatter_range(" ---\nx\n---\n"), None);
        assert_eq!(frontmatter_range("---"), None);
    }
}

/// A frontmatter value, simplified for display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PropertyValue {
    /// A scalar, unquoted (block scalars joined).
    Text(String),
    /// `[a, b]` or a `- item` list.
    List(Vec<String>),
    /// Anything else (e.g. a nested mapping), as written.
    Raw(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Property {
    pub key: String,
    pub value: PropertyValue,
}

/// Reads the top-level `key: value` pairs of frontmatter YAML (without the
/// `---` fences). `None` if a line can't be read as part of a top-level pair,
/// in which case the caller shows the YAML as written.
pub fn parse_properties(yaml: &str) -> Option<Vec<Property>> {
    let lines: Vec<&str> = yaml.lines().collect();
    let mut props = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_end();
        i += 1;
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if line.starts_with([' ', '\t']) {
            return None; // indented line outside any key
        }
        let (key, rest) = split_key(line)?;
        // The indented lines that belong to this key.
        let start = i;
        while i < lines.len() && (lines[i].starts_with([' ', '\t']) || lines[i].trim().is_empty()) {
            i += 1;
        }
        let body: Vec<&str> = lines[start..i].iter().map(|l| l.trim_end()).collect();
        let value = parse_value(rest.trim(), &body)?;
        props.push(Property {
            key: key.to_string(),
            value,
        });
    }
    Some(props)
}

fn split_key(line: &str) -> Option<(&str, &str)> {
    let (key, rest) = line.split_once(':')?;
    let key = key.trim();
    if key.is_empty() || !(rest.is_empty() || rest.starts_with([' ', '\t'])) {
        return None;
    }
    Some((unquote(key), rest))
}

fn parse_value(inline: &str, body: &[&str]) -> Option<PropertyValue> {
    let body_nonblank: Vec<&str> = body
        .iter()
        .copied()
        .filter(|l| !l.trim().is_empty())
        .collect();
    let inline = strip_comment(inline);
    match inline {
        "" if body_nonblank.is_empty() => Some(PropertyValue::Text(String::new())),
        "" if body_nonblank
            .iter()
            .all(|l| l.trim_start().starts_with("- ") || l.trim() == "-") =>
        {
            Some(PropertyValue::List(
                body_nonblank
                    .iter()
                    .map(|l| unquote(l.trim_start().trim_start_matches('-').trim()).to_string())
                    .filter(|s| !s.is_empty())
                    .collect(),
            ))
        }
        "" => Some(PropertyValue::Raw(dedent(&body_nonblank))),
        "|" | "|-" | "|+" => Some(PropertyValue::Text(dedent(body).trim_end().to_string())),
        ">" | ">-" | ">+" => Some(PropertyValue::Text(fold(body))),
        v if v.starts_with('[') && v.ends_with(']') && body_nonblank.is_empty() => {
            Some(PropertyValue::List(
                v[1..v.len() - 1]
                    .split(',')
                    .map(|s| unquote(s.trim()).to_string())
                    .filter(|s| !s.is_empty())
                    .collect(),
            ))
        }
        v if v.starts_with(['{', '[', '&', '*', '!']) => {
            let mut raw = v.to_string();
            for l in &body_nonblank {
                raw.push('\n');
                raw.push_str(l.trim());
            }
            Some(PropertyValue::Raw(raw))
        }
        // A plain scalar may continue on indented lines.
        v => {
            let mut text = unquote(v).to_string();
            for l in &body_nonblank {
                text.push(' ');
                text.push_str(l.trim());
            }
            Some(PropertyValue::Text(text))
        }
    }
}

/// Drops a ` # comment` after an unquoted value.
fn strip_comment(v: &str) -> &str {
    if v.starts_with(['"', '\'']) {
        return v;
    }
    match v.find(" #") {
        Some(i) => v[..i].trim_end(),
        None => v,
    }
}

fn unquote(s: &str) -> &str {
    let s = s.trim();
    for q in ['"', '\''] {
        if s.len() >= 2 && s.starts_with(q) && s.ends_with(q) {
            return &s[1..s.len() - 1];
        }
    }
    s
}

fn dedent(lines: &[&str]) -> String {
    let indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|l| l.get(indent..).unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// YAML folded scalar: lines joined by spaces, blank lines kept as breaks.
fn fold(lines: &[&str]) -> String {
    let mut out = String::new();
    for l in lines {
        let l = l.trim();
        if l.is_empty() {
            out.push('\n');
        } else {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
            out.push_str(l);
        }
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod property_tests {
    use super::*;

    fn text(s: &str) -> PropertyValue {
        PropertyValue::Text(s.into())
    }

    fn list(items: &[&str]) -> PropertyValue {
        PropertyValue::List(items.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn parses_common_frontmatter() {
        let yaml = "title: Ideas for mdedit\ntags: [project, \"idea\"]\ncreated: 2026-12-15 # comment\nrelated: \"[[Plan]]\"\naliases:\n  - one\n  - 'two'\nsummary: >-\n  folded\n  text\nnotes: |\n  line 1\n  line 2\nmeta:\n  a: 1\n  b: 2\nempty:\n";
        let props = parse_properties(yaml).unwrap();
        let get = |k: &str| props.iter().find(|p| p.key == k).unwrap().value.clone();
        assert_eq!(get("title"), text("Ideas for mdedit"));
        assert_eq!(get("tags"), list(&["project", "idea"]));
        assert_eq!(get("created"), text("2026-12-15"));
        assert_eq!(get("related"), text("[[Plan]]"));
        assert_eq!(get("aliases"), list(&["one", "two"]));
        assert_eq!(get("summary"), text("folded text"));
        assert_eq!(get("notes"), text("line 1\nline 2"));
        assert_eq!(get("meta"), PropertyValue::Raw("a: 1\nb: 2".into()));
        assert_eq!(get("empty"), text(""));
        assert_eq!(props.len(), 9);
    }

    #[test]
    fn declines_what_it_cannot_read() {
        assert_eq!(parse_properties("  indented: first"), None);
        assert_eq!(parse_properties("just text"), None);
        assert_eq!(parse_properties("url:http://x"), None);
    }
}
