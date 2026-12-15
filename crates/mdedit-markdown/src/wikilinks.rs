//! `[[wikilinks]]` and `![[embeds]]` -> CommonMark links with `mdedit:` URLs.
//!
//! - `[[Note]]`, `[[Note|label]]`, `[[Note#Heading]]` -> `mdedit://note/<path>`
//! - an unresolved `[[Name]]` -> `mdedit://new/<Name>` (clicking creates it)
//! - `![[image.png]]` -> an image at `mdedit://file/<path>`
//!
//! Text inside code spans, code blocks and raw HTML is left alone.

use std::ops::Range;

use pulldown_cmark::{Event, Options, Parser, Tag};

use crate::links::{encode, scheme};

/// Rewrites every wikilink in `source`. `resolve(target)` maps a link target
/// (without `#heading` or `|label`) to a vault path.
pub fn rewrite_wikilinks(source: &str, resolve: impl Fn(&str) -> Option<String>) -> String {
    if !source.contains("[[") {
        return source.to_string();
    }
    let skip = code_ranges(source);
    let mut out = String::with_capacity(source.len() + 64);
    let mut last = 0;
    let mut search = 0;
    while let Some(found) = source[search..].find("[[") {
        let open = search + found;
        search = open + 2;
        let Some(len) = source[open + 2..].find("]]") else {
            break;
        };
        let close = open + 2 + len;
        let inner = &source[open + 2..close];
        if inner.is_empty() || inner.contains('\n') || inner.contains("[[") {
            continue;
        }
        let embed = open > 0 && source.as_bytes()[open - 1] == b'!';
        let start = if embed { open - 1 } else { open };
        if start < last || skip.iter().any(|r| r.start < close + 2 && start < r.end) {
            continue;
        }
        out.push_str(&source[last..start]);
        out.push_str(&render(inner, embed, &resolve));
        last = close + 2;
        search = last;
    }
    out.push_str(&source[last..]);
    out
}

fn render(inner: &str, embed: bool, resolve: &impl Fn(&str) -> Option<String>) -> String {
    let (target, label) = match inner.split_once('|') {
        Some((t, l)) => (t.trim(), Some(l.trim())),
        None => (inner.trim(), None),
    };
    let (name, heading) = match target.split_once('#') {
        Some((n, h)) => (n.trim(), Some(h.trim())),
        None => (target, None),
    };
    let display = label.unwrap_or(if name.is_empty() { target } else { name });
    let display = escape_label(display);
    let resolved = if name.is_empty() { None } else { resolve(name) };

    if embed
        && let Some(path) = &resolved
        && !path.to_lowercase().ends_with(".md")
    {
        return format!("![{display}]({}{})", scheme::FILE, encode(path));
    }
    let url = match resolved {
        Some(path) => {
            let fragment = heading
                .map(|h| format!("#{}", encode(h)))
                .unwrap_or_default();
            format!("{}{}{fragment}", scheme::NOTE, encode(&path))
        }
        None => format!("{}{}", scheme::NEW, encode(name)),
    };
    format!("[{display}]({url})")
}

fn escape_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for c in label.chars() {
        if matches!(c, '[' | ']' | '\\' | '*' | '_' | '`') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Byte ranges of code spans, code blocks and HTML, where `[[` is literal.
fn code_ranges(source: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(_))
            | Event::Code(_)
            | Event::Html(_)
            | Event::InlineHtml(_) => ranges.push(range),
            _ => {}
        }
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(name: &str) -> Option<String> {
        match name.to_lowercase().as_str() {
            "plan" => Some("projects/My Plan.md".into()),
            "cat.png" => Some("assets/cat.png".into()),
            _ => None,
        }
    }

    #[test]
    fn rewrites_links_labels_headings_and_embeds() {
        assert_eq!(
            rewrite_wikilinks("see [[Plan]] now", resolve),
            "see [Plan](mdedit://note/projects/My%20Plan.md) now"
        );
        assert_eq!(
            rewrite_wikilinks("[[plan#Next steps|the plan]]", resolve),
            "[the plan](mdedit://note/projects/My%20Plan.md#Next%20steps)"
        );
        assert_eq!(
            rewrite_wikilinks("![[cat.png]]", resolve),
            "![cat.png](mdedit://file/assets/cat.png)"
        );
        assert_eq!(
            rewrite_wikilinks("[[Someday]]", resolve),
            "[Someday](mdedit://new/Someday)"
        );
    }

    #[test]
    fn leaves_code_and_malformed_links_alone() {
        let src = "`[[Plan]]` and\n\n```\n[[Plan]]\n```\n\n[[ unclosed and [[]]";
        assert_eq!(rewrite_wikilinks(src, resolve), src);
    }

    #[test]
    fn escapes_markdown_in_labels() {
        assert_eq!(
            rewrite_wikilinks("[[x_y]]", |_| None),
            "[x\\_y](mdedit://new/x_y)"
        );
    }
}
