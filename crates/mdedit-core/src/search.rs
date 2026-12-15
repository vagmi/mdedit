//! Full-text search over a vault with ripgrep's engine (the `grep-*` crates)
//! and the same ignore rules as the file tree.

use std::ops::Range;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use grep_matcher::Matcher as _;
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::{BinaryDetection, SearcherBuilder, sinks::UTF8};

use crate::paths;

/// Lines longer than this are cut down around the first match.
const MAX_LINE_CHARS: usize = 240;

#[derive(Debug, Clone)]
pub struct SearchOptions {
    /// Treat the query as a regular expression rather than literal text.
    pub regex: bool,
    /// `None` is ripgrep's smart case: case-insensitive unless the query has
    /// an uppercase letter.
    pub case_sensitive: Option<bool>,
    /// Stop after this many matching lines in total.
    pub max_lines: usize,
    /// What to search in place of a file's bytes: given the vault path and
    /// the file, the text it holds (a board's labels rather than its JSON),
    /// or None to search the file as it is.
    pub text_of: Option<TextOf>,
}

/// See [`SearchOptions::text_of`].
pub type TextOf = fn(&str, &Path) -> Option<String>;

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            regex: false,
            case_sensitive: None,
            max_lines: 2000,
            text_of: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineMatch {
    /// 1-based line number.
    pub line: u64,
    /// The line (possibly shortened), without its line ending.
    pub text: String,
    /// Byte ranges of the matches within `text`.
    pub ranges: Vec<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMatches {
    pub path: String,
    pub lines: Vec<LineMatch>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchResults {
    pub files: Vec<FileMatches>,
    /// True if `max_lines` cut the results short.
    pub truncated: bool,
}

/// Searches every non-hidden, non-ignored text file under `root`. Returns
/// early with what it has if `cancel` is set.
pub fn search(
    root: &Path,
    query: &str,
    opts: &SearchOptions,
    cancel: &AtomicBool,
) -> anyhow::Result<SearchResults> {
    let mut results = SearchResults::default();
    if query.is_empty() {
        return Ok(results);
    }
    let matcher = build_matcher(query, opts)?;
    let mut searcher = SearcherBuilder::new()
        .line_number(true)
        .binary_detection(BinaryDetection::quit(b'\x00'))
        .build();
    let mut total = 0usize;

    let walker = ignore::WalkBuilder::new(root)
        .hidden(true)
        .git_ignore(true)
        .require_git(false)
        .build();
    let mut entries: Vec<_> = walker
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .filter_map(|e| {
            let rel = paths::to_rel(root, e.path())?;
            (!paths::is_hidden(&rel)).then(|| (rel, e.into_path()))
        })
        .collect();
    entries.sort();

    for (rel, abs) in entries {
        if cancel.load(Ordering::Relaxed) || total >= opts.max_lines {
            break;
        }
        let mut lines = Vec::new();
        let sink = UTF8(|line_number, line| {
            let line = line.trim_end_matches(['\n', '\r']);
            let mut ranges = Vec::new();
            matcher.find_iter(line.as_bytes(), |m| {
                ranges.push(m.start()..m.end());
                true
            })?;
            lines.push(shorten(line_number, line, ranges));
            total += 1;
            Ok(total < opts.max_lines && !cancel.load(Ordering::Relaxed))
        });
        // Unreadable files are skipped rather than failing the whole search.
        let searched = match opts.text_of.and_then(|f| f(&rel, &abs)) {
            Some(text) => searcher.search_slice(&matcher, text.as_bytes(), sink),
            None => searcher.search_path(&matcher, &abs, sink),
        };
        if searched.is_ok() && !lines.is_empty() {
            results.files.push(FileMatches { path: rel, lines });
        }
    }
    // Hitting the cap means there may be more.
    results.truncated = total >= opts.max_lines;
    Ok(results)
}

fn build_matcher(query: &str, opts: &SearchOptions) -> anyhow::Result<RegexMatcher> {
    let mut builder = RegexMatcherBuilder::new();
    builder.fixed_strings(!opts.regex);
    match opts.case_sensitive {
        None => builder.case_smart(true),
        Some(sensitive) => builder.case_insensitive(!sensitive),
    };
    Ok(builder.build(query)?)
}

/// Keeps long lines readable: a window of text around the first match.
fn shorten(line: u64, text: &str, ranges: Vec<Range<usize>>) -> LineMatch {
    if text.chars().count() <= MAX_LINE_CHARS {
        return LineMatch {
            line,
            text: text.to_string(),
            ranges,
        };
    }
    let first = ranges.first().map(|r| r.start).unwrap_or(0);
    let mut start = first.saturating_sub(MAX_LINE_CHARS / 3);
    while !text.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = (start + MAX_LINE_CHARS).min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let prefix = if start > 0 { "…" } else { "" };
    let suffix = if end < text.len() { "…" } else { "" };
    let shift = prefix.len() as isize - start as isize;
    let ranges = ranges
        .into_iter()
        .filter(|r| r.start >= start && r.end <= end)
        .map(|r| ((r.start as isize + shift) as usize)..((r.end as isize + shift) as usize))
        .collect();
    LineMatch {
        line,
        text: format!("{prefix}{}{suffix}", &text[start..end]),
        ranges,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn vault() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("notes")).unwrap();
        fs::create_dir_all(root.join(".mdedit")).unwrap();
        fs::write(
            root.join("notes/a.md"),
            "Hello world\nnothing\nhello again, World\n",
        )
        .unwrap();
        fs::write(root.join("b.md"), "say HELLO\n").unwrap();
        fs::write(root.join(".mdedit/cache.md"), "hello hidden\n").unwrap();
        fs::write(root.join("bin.dat"), b"hello\x00binary").unwrap();
        dir
    }

    fn run(root: &Path, query: &str, opts: SearchOptions) -> SearchResults {
        search(root, query, &opts, &AtomicBool::new(false)).unwrap()
    }

    #[test]
    fn smart_case_literal_search() {
        let dir = vault();
        let res = run(dir.path(), "hello", SearchOptions::default());
        let paths: Vec<_> = res.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["b.md", "notes/a.md"]);
        let a = &res.files[1];
        assert_eq!(a.lines.iter().map(|l| l.line).collect::<Vec<_>>(), [1, 3]);
        assert_eq!(a.lines[0].ranges, vec![0..5]);

        // An uppercase letter makes smart case sensitive.
        let res = run(dir.path(), "Hello", SearchOptions::default());
        assert_eq!(res.files.len(), 1);
        assert_eq!(res.files[0].lines.len(), 1);
    }

    #[test]
    fn text_of_replaces_what_a_file_is_searched_as() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("a.board"), "{\"text\":\"hello\"}\n").unwrap();
        fs::write(root.join("b.md"), "hello\n").unwrap();
        fn text_of(rel: &str, _: &Path) -> Option<String> {
            rel.ends_with(".board")
                .then(|| "line one\nsays hello".to_string())
        }
        let opts = SearchOptions {
            text_of: Some(text_of),
            ..Default::default()
        };
        let r = search(root, "hello", &opts, &AtomicBool::new(false)).unwrap();
        let board = r.files.iter().find(|f| f.path == "a.board").unwrap();
        assert_eq!(board.lines[0].line, 2);
        assert_eq!(board.lines[0].text, "says hello");
        assert!(r.files.iter().any(|f| f.path == "b.md"));
    }

    #[test]
    fn regex_and_literal_modes() {
        let dir = vault();
        let regex = SearchOptions {
            regex: true,
            ..Default::default()
        };
        assert_eq!(run(dir.path(), "wor.d", regex.clone()).files.len(), 1);
        assert!(
            run(dir.path(), "wor.d", SearchOptions::default())
                .files
                .is_empty()
        );
        assert!(search(dir.path(), "(", &regex, &AtomicBool::new(false)).is_err());
    }

    #[test]
    fn caps_results() {
        let dir = vault();
        let res = run(
            dir.path(),
            "hello",
            SearchOptions {
                max_lines: 2,
                ..Default::default()
            },
        );
        assert_eq!(res.files.iter().map(|f| f.lines.len()).sum::<usize>(), 2);
        assert!(res.truncated);
    }

    #[test]
    fn shortens_long_lines_and_keeps_ranges_aligned() {
        let text = format!("{}needle{}", "x".repeat(400), "y".repeat(400));
        let ranges: Vec<Range<usize>> = std::iter::once(400..406).collect();
        let m = shorten(1, &text, ranges);
        let r = m.ranges[0].clone();
        assert_eq!(&m.text[r], "needle");
        assert!(m.text.starts_with('…') && m.text.ends_with('…'));
    }
}
