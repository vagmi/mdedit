//! The vault index: per-note outgoing links, tags and headings, used for
//! backlinks, the tag list and jumping to headings.
//!
//! Wikilinks are stored by name and resolved when queried, so they follow
//! notes being created, renamed or deleted without re-reading every note.

use std::collections::{BTreeMap, BTreeSet};

use mdedit_core::{NameIndex, Vault};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::links::{LinkTarget, classify_link};
use crate::wikilinks::find_wikilinks;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    /// 0-based line of the heading in the note.
    pub line: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NoteInfo {
    /// Names from `[[wikilinks]]` (and `![[embeds]]` of notes and boards), unresolved.
    pub wikilinks: Vec<String>,
    /// Vault paths of notes reached by ordinary relative links.
    pub links: Vec<String>,
    /// Tags without `#`, as first written in the note.
    pub tags: Vec<String>,
    pub headings: Vec<Heading>,
}

impl NoteInfo {
    /// The line of the first heading matching `heading` (case-insensitive).
    pub fn heading_line(&self, heading: &str) -> Option<u32> {
        let wanted = heading.trim().to_lowercase();
        self.headings
            .iter()
            .find(|h| h.text.to_lowercase() == wanted)
            .map(|h| h.line)
    }
}

/// Reads links, tags and headings from a note's source.
pub fn extract(source: &str, note_path: &str) -> NoteInfo {
    let mut info = NoteInfo::default();
    let mut tags = TagSet::default();

    for link in find_wikilinks(source) {
        // embeds of notes and boards are links; of other files (pictures), not
        let lower = link.name.to_lowercase();
        let is_note = !link.embed
            || !link.name.contains('.')
            || lower.ends_with(".md")
            || lower.ends_with(".excalidraw");
        if !link.name.is_empty() && is_note && !info.wikilinks.contains(&link.name) {
            info.wikilinks.push(link.name);
        }
    }

    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    let mut in_code = false;
    let mut in_metadata = false;
    let mut heading: Option<(u8, usize, String)> = None;
    for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(_)) => in_code = true,
            Event::End(TagEnd::CodeBlock) => in_code = false,
            Event::Start(Tag::MetadataBlock(_)) => in_metadata = true,
            Event::End(TagEnd::MetadataBlock(_)) => in_metadata = false,
            Event::Start(Tag::Heading { level, .. }) => {
                heading = Some((level_num(level), range.start, String::new()))
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some((level, start, text)) = heading.take() {
                    let line = source[..start].matches('\n').count() as u32;
                    info.headings.push(Heading {
                        level,
                        text: text.trim().to_string(),
                        line,
                    });
                }
            }
            Event::Start(Tag::Link { ref dest_url, .. })
            | Event::Start(Tag::Image { ref dest_url, .. }) => {
                // links to notes, and links to and pictures of boards
                let image = matches!(event, Event::Start(Tag::Image { .. }));
                let target = match classify_link(dest_url, note_path) {
                    Some(LinkTarget::Note { path, .. }) if !image => Some(path),
                    Some(LinkTarget::File { path })
                        if path.to_lowercase().ends_with(".excalidraw") =>
                    {
                        Some(path)
                    }
                    _ => None,
                };
                if let Some(path) = target
                    && path != note_path
                    && !info.links.contains(&path)
                {
                    info.links.push(path);
                }
            }
            Event::Text(text) if in_metadata => tags.extend(frontmatter_tags(&text)),
            Event::Text(text) | Event::Code(text) if heading.is_some() => {
                if let Some((_, _, buf)) = heading.as_mut() {
                    buf.push_str(&text);
                }
                if !in_code {
                    tags.extend(inline_tags(&text));
                }
            }
            Event::Text(text) if !in_code => tags.extend(inline_tags(&text)),
            _ => {}
        }
    }
    info.tags = tags.into_vec();
    info
}

fn level_num(level: HeadingLevel) -> u8 {
    level as u8
}

/// Keeps the first spelling of each tag, compared case-insensitively.
#[derive(Default)]
struct TagSet {
    seen: BTreeSet<String>,
    tags: Vec<String>,
}

impl TagSet {
    fn extend(&mut self, tags: impl IntoIterator<Item = String>) {
        for tag in tags {
            if self.seen.insert(tag.to_lowercase()) {
                self.tags.push(tag);
            }
        }
    }

    fn into_vec(self) -> Vec<String> {
        self.tags
    }
}

/// `#tag` and `#nested/tag` in prose. A tag needs a non-digit character and
/// must not follow a letter, digit, `&` or `/` (so URLs and `C#` don't count).
fn inline_tags(text: &str) -> Vec<String> {
    let mut tags = Vec::new();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for (i, &(at, c)) in chars.iter().enumerate() {
        if c != '#' {
            continue;
        }
        let prev_ok = i == 0 || {
            let p = chars[i - 1].1;
            !(p.is_alphanumeric() || matches!(p, '&' | '/' | '#' | ':' | '_'))
        };
        if !prev_ok {
            continue;
        }
        let body: String = text[at + 1..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '/'))
            .collect();
        let body = body.trim_end_matches('/');
        if !body.is_empty() && body.chars().any(|c| !c.is_ascii_digit()) {
            tags.push(body.to_string());
        }
    }
    tags
}

/// `tags: [a, b]`, `tags: a, b`, or a `tags:` list in YAML frontmatter.
fn frontmatter_tags(yaml: &str) -> Vec<String> {
    let mut tags = Vec::new();
    let mut in_list = false;
    for line in yaml.lines() {
        let trimmed = line.trim();
        if in_list {
            if let Some(item) = trimmed.strip_prefix("- ") {
                push_tag(&mut tags, item);
                continue;
            }
            if trimmed.is_empty() {
                continue;
            }
            in_list = false;
        }
        let Some((key, value)) = trimmed.split_once(':') else {
            continue;
        };
        if !matches!(key.trim(), "tags" | "tag") {
            continue;
        }
        let value = value.trim();
        if value.is_empty() {
            in_list = true;
            continue;
        }
        let value = value.trim_start_matches('[').trim_end_matches(']');
        for item in value.split([',', ' ']) {
            push_tag(&mut tags, item);
        }
    }
    tags
}

fn push_tag(tags: &mut Vec<String>, raw: &str) {
    let tag = raw
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .trim_start_matches('#');
    if !tag.is_empty() {
        tags.push(tag.to_string());
    }
}

/// One note that links to another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backlink {
    pub from: String,
}

#[derive(Debug, Clone, Default)]
pub struct VaultIndex {
    notes: BTreeMap<String, NoteInfo>,
}

impl VaultIndex {
    /// Reads and indexes every note in `paths` (unreadable ones are skipped).
    pub fn build(vault: &Vault, paths: impl IntoIterator<Item = String>) -> Self {
        let mut index = Self::default();
        for path in paths {
            if is_note(&path)
                && let Ok((text, _)) = vault.read_note(&path)
            {
                index.update(&path, &text);
            }
        }
        index
    }

    pub fn len(&self) -> usize {
        self.notes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    pub fn update(&mut self, path: &str, source: &str) {
        if is_note(path) {
            self.notes.insert(path.to_string(), extract(source, path));
        }
    }

    /// Drops `path` and, if it was a folder, every note inside it.
    pub fn remove(&mut self, path: &str) {
        self.notes
            .retain(|p, _| !mdedit_core::paths::is_within(p, path));
    }

    /// Re-keys notes at or under `from` to `to`.
    pub fn rename(&mut self, from: &str, to: &str) {
        let moved: Vec<String> = self
            .notes
            .keys()
            .filter(|p| mdedit_core::paths::is_within(p, from))
            .cloned()
            .collect();
        for old in moved {
            if let Some(info) = self.notes.remove(&old) {
                let new = format!("{to}{}", &old[from.len()..]);
                if is_note(&new) {
                    self.notes.insert(new, info);
                }
            }
        }
    }

    pub fn note(&self, path: &str) -> Option<&NoteInfo> {
        self.notes.get(path)
    }

    /// Notes linking to `path`, by wikilink or relative link.
    pub fn backlinks(&self, path: &str, names: &NameIndex) -> Vec<Backlink> {
        self.notes
            .iter()
            .filter(|(from, _)| from.as_str() != path)
            .filter(|(from, info)| {
                info.links.iter().any(|l| l == path)
                    || info
                        .wikilinks
                        .iter()
                        .any(|w| names.resolve(w, from).as_deref() == Some(path))
            })
            .map(|(from, _)| Backlink { from: from.clone() })
            .collect()
    }

    /// Notes `path` links to that exist, and wikilink names that don't.
    pub fn outgoing(&self, path: &str, names: &NameIndex) -> (Vec<String>, Vec<String>) {
        let Some(info) = self.notes.get(path) else {
            return (Vec::new(), Vec::new());
        };
        let mut resolved: Vec<String> = Vec::new();
        let mut unresolved = Vec::new();
        for name in &info.wikilinks {
            match names.resolve(name, path) {
                Some(target) if !resolved.contains(&target) => resolved.push(target),
                Some(_) => {}
                None => unresolved.push(name.clone()),
            }
        }
        for link in &info.links {
            if names.contains(link) && !resolved.contains(link) {
                resolved.push(link.clone());
            }
        }
        (resolved, unresolved)
    }

    /// Every tag with the number of notes using it, sorted by name.
    pub fn tags(&self) -> Vec<(String, usize)> {
        let mut counts: BTreeMap<String, (String, usize)> = BTreeMap::new();
        for info in self.notes.values() {
            for tag in &info.tags {
                counts
                    .entry(tag.to_lowercase())
                    .or_insert_with(|| (tag.clone(), 0))
                    .1 += 1;
            }
        }
        counts.into_values().collect()
    }

    /// Notes tagged `tag` or a nested tag under it (`#a` matches `#a/b`).
    pub fn notes_with_tag(&self, tag: &str) -> Vec<String> {
        let tag = tag.to_lowercase();
        let nested = format!("{tag}/");
        self.notes
            .iter()
            .filter(|(_, info)| {
                info.tags.iter().any(|t| {
                    let t = t.to_lowercase();
                    t == tag || t.starts_with(&nested)
                })
            })
            .map(|(p, _)| p.clone())
            .collect()
    }
}

fn is_note(path: &str) -> bool {
    path.to_lowercase().ends_with(".md")
}

#[cfg(test)]
mod tests {
    use super::*;
    use mdedit_core::Node;

    const NOTE: &str = "---\ntags: [project, Draft]\n---\n# Plan #urgent\n\nSee [[Ideas]], [[Ideas#Top|top]], ![[cat.png]] and [old](../old.md).\nIssue #42 is not a tag but #area/home is; so is #Project.\nhttp://x.org/#frag and C# are not.\n\n```\n#notatag [[NotALink]]\n```\n\n## Next steps\n";

    #[test]
    fn board_embeds_and_links_count() {
        let src = "![[plan.excalidraw]] and ![[cat.png]], [flow](boards/flow.excalidraw), ![](sketch.excalidraw)\n";
        let info = extract(src, "Notes.md");
        assert_eq!(info.wikilinks, ["plan.excalidraw"]);
        assert_eq!(info.links, ["boards/flow.excalidraw", "sketch.excalidraw"]);
    }

    #[test]
    fn extracts_links_tags_and_headings() {
        let info = extract(NOTE, "projects/Plan.md");
        assert_eq!(info.wikilinks, ["Ideas"]);
        assert_eq!(info.links, ["old.md"]);
        assert_eq!(info.tags, ["project", "Draft", "urgent", "area/home"]);
        assert_eq!(
            info.headings,
            vec![
                Heading {
                    level: 1,
                    text: "Plan #urgent".into(),
                    line: 3
                },
                Heading {
                    level: 2,
                    text: "Next steps".into(),
                    line: 13
                },
            ]
        );
        assert_eq!(info.heading_line("next STEPS"), Some(13));
    }

    #[test]
    fn frontmatter_list_tags() {
        assert_eq!(
            frontmatter_tags("title: x\ntags:\n  - one\n  - \"#two\"\nother: y"),
            ["one", "two"]
        );
        assert_eq!(frontmatter_tags("tags: a, b"), ["a", "b"]);
    }

    fn node(path: &str) -> Node {
        Node {
            path: path.into(),
            name: mdedit_core::paths::file_name(path).into(),
            children: None,
        }
    }

    #[test]
    fn backlinks_outgoing_and_tags() {
        let names =
            NameIndex::from_nodes(&[node("Ideas.md"), node("old.md"), node("projects/Plan.md")]);
        let mut index = VaultIndex::default();
        index.update("projects/Plan.md", NOTE);
        index.update("Ideas.md", "Back to [[plan]] #project/sub\n");
        index.update("old.md", "nothing here");

        assert_eq!(
            index.backlinks("Ideas.md", &names),
            vec![Backlink {
                from: "projects/Plan.md".into()
            }]
        );
        assert_eq!(
            index.backlinks("old.md", &names),
            vec![Backlink {
                from: "projects/Plan.md".into()
            }]
        );
        assert_eq!(
            index.backlinks("projects/Plan.md", &names),
            vec![Backlink {
                from: "Ideas.md".into()
            }]
        );
        let (resolved, unresolved) = index.outgoing("projects/Plan.md", &names);
        assert_eq!(resolved, ["Ideas.md", "old.md"]);
        assert!(unresolved.is_empty());

        let tags = index.tags();
        assert!(tags.contains(&("project".into(), 1)));
        assert!(tags.contains(&("project/sub".into(), 1)));
        assert_eq!(
            index.notes_with_tag("PROJECT"),
            ["Ideas.md", "projects/Plan.md"]
        );

        index.rename("projects", "work");
        assert!(index.note("work/Plan.md").is_some());
        index.remove("work");
        assert!(index.note("work/Plan.md").is_none());
    }
}
