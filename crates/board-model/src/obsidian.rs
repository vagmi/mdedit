//! Obsidian Excalidraw drawings (`*.excalidraw.md`), read and written.
//!
//! The format belongs to the Obsidian Excalidraw plugin
//! (github.com/zsviczian/obsidian-excalidraw-plugin). This module is written
//! from the format as the plugin writes and reads it, not from the plugin's
//! code (which is AGPL-3.0). A drawing is a Markdown note:
//!
//! ~~~text
//! ---
//! excalidraw-plugin: parsed
//! …other frontmatter…
//! ---
//! …any Markdown…
//! # Excalidraw Data
//!
//! ## Text Elements
//! <text, possibly several lines> ^<id>
//!
//! ## Element Links
//! <id>: <link>
//!
//! ## Embedded Files
//! <file id>: [[<vault path>]]
//!
//! %%
//! ## Drawing
//! ```compressed-json
//! <lz-string base64 of the scene JSON, 256 characters a line, blank lines between>
//! ```
//! %%
//! ~~~
//!
//! The scene block may be ` ```json ` instead. `%%` may also open before
//! `# Excalidraw Data`, hiding the text sections in Obsidian's reading view.
//! Older drawings have `# Text Elements` or `## Text Elements` without
//! `# Excalidraw Data`, or `# Drawing`.
//!
//! **Reading** keeps everything before the data (the frontmatter and the
//! user's Markdown) byte for byte, and lists the images under
//! `## Embedded Files` as files with a `path`, for the host to read
//! (`BoardFile::with_inline_files`).
//!
//! **Writing** returns the original bytes when the board hasn't changed.
//! Otherwise it regenerates the data sections as the plugin does: a text
//! element whose text is unchanged keeps the raw text it had (the plugin keeps
//! Markdown, such as wikilinks, there and shows it parsed); a changed one is
//! written as its `originalText`. Images that have a vault path are listed
//! under `## Embedded Files` and left out of the scene's `files`; images that
//! only have a data URL stay in `files` (the host can give them a path first:
//! `ObsidianDrawing::files_without_path`).
//!
//! Known gap: the plugin finds text and element-link entries by 8-character
//! ids. Elements with other ids (Excalidraw makes 20) are written all the
//! same and load in the plugin from the scene JSON, without the plugin's
//! raw-text features. Editors should make 8-character ids for these boards.

use crate::file::BoardFile;
use crate::types::{FileData, Kind};
use serde_json::Value;

/// One `*.excalidraw.md` as read: the board and what surrounds it.
#[derive(Clone, Debug, PartialEq)]
pub struct ObsidianDrawing {
    /// The board in the drawing (images under `## Embedded Files` have a
    /// `path` and no data until the host reads them).
    pub board: BoardFile,
    /// Whether the scene is stored compressed (` ```compressed-json `).
    pub compressed: bool,
    /// Everything before the data: frontmatter and the user's Markdown.
    head: String,
    /// `%%` opens before `# Excalidraw Data`.
    data_hidden: bool,
    /// Whether the data starts with `# Excalidraw Data` (else an older layout).
    has_data_heading: bool,
    /// Raw text of each text element, by id, in file order.
    texts: Vec<(String, String)>,
    /// `## Element Links`, in file order.
    links: Vec<(String, String)>,
    /// `## Embedded Files`, in file order: id and the rest of the line.
    embedded: Vec<(String, String)>,
    /// The scene's `source`.
    source: String,
    /// What follows the drawing's closing `%%`.
    tail: String,
    /// The file as read, and the board it held: written back unchanged when
    /// the board is.
    original: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObsidianError {
    /// No drawing in the note.
    NoDrawing,
    /// The compressed scene doesn't decompress.
    BadCompression,
    /// The scene isn't Excalidraw JSON.
    BadScene(String),
}

impl std::fmt::Display for ObsidianError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ObsidianError::NoDrawing => write!(f, "no Excalidraw drawing in this note"),
            ObsidianError::BadCompression => write!(f, "the compressed drawing can't be read"),
            ObsidianError::BadScene(e) => write!(f, "the drawing isn't Excalidraw data: {e}"),
        }
    }
}

impl std::error::Error for ObsidianError {}

/// Whether a note's frontmatter marks it as an Obsidian Excalidraw drawing
/// (`excalidraw-plugin:` set).
pub fn is_obsidian_drawing(text: &str) -> bool {
    frontmatter(text).is_some_and(|fm| fm.lines().any(|l| l.trim_start().strip_prefix("excalidraw-plugin:").is_some_and(|v| !v.trim().is_empty())))
}

fn frontmatter(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n"))?;
    let end = rest.find("\n---")?;
    Some(&rest[..end])
}

/// The byte offset of the first line, at or after `from`, that equals `line`.
fn find_line(text: &str, line: &str, from: usize) -> Option<usize> {
    let mut at = from;
    while at <= text.len() {
        let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
        if text[at..end].trim_end_matches('\r') == line { return Some(at); }
        if end >= text.len() { return None; }
        at = end + 1;
    }
    None
}

/// The end of the line starting at `at` (after its `\n`).
fn line_end(text: &str, at: usize) -> usize { text[at..].find('\n').map_or(text.len(), |i| at + i + 1) }

/// lz-string's `compressToBase64`, cut into 256-character lines with a blank
/// line between, as the plugin writes it.
pub fn compress(json: &str) -> String {
    let c = compress_to_base64(json);
    let chunks: Vec<&str> = c.as_bytes().chunks(256).map(|b| std::str::from_utf8(b).unwrap()).collect();
    chunks.join("\n\n")
}

/// lz-string's `compressToBase64` (the npm package, 1.5.0). The `lz-str`
/// crate encodes the same characters but pads them with one `=` more; this
/// pads as the JavaScript does (to a multiple of four).
pub fn compress_to_base64(s: &str) -> String {
    let mut c = lz_str::compress_to_base64(s);
    while c.ends_with('=') { c.pop(); }
    let pad = (4 - c.len() % 4) % 4;
    c.extend(std::iter::repeat_n('=', pad));
    c
}

/// `compress` reversed (line breaks anywhere are ignored).
pub fn decompress(data: &str) -> Option<String> {
    let clean: String = data.chars().filter(|c| *c != '\n' && *c != '\r').collect();
    String::from_utf16(&lz_str::decompress_from_base64(&clean)?).ok()
}

/// A vault path from an embedded-file line (`[[path|alias]] {colormap}`,
/// `![[path]]`); None for anything else (hyperlinks, `$$latex$$`).
fn embedded_path(value: &str) -> Option<&str> {
    let v = value.trim().strip_prefix('!').unwrap_or(value.trim());
    let inner = v.strip_prefix("[[")?.split("]]").next()?;
    let path = inner.split(['|', '#']).next()?.trim();
    (!path.is_empty()).then_some(path)
}

fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("bmp") => "image/bmp",
        Some("svg") => "image/svg+xml",
        Some("ico") => "image/x-icon",
        Some("avif") => "image/avif",
        _ => "application/octet-stream",
    }
}

/// `## Text Elements` entries: each a paragraph (possibly several lines)
/// ending in ` ^<id>`.
fn parse_texts(section: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let mut cur: Vec<&str> = vec![];
    for line in section.lines() {
        let l = line.trim_end_matches('\r');
        if let Some(i) = l.rfind(" ^") {
            let id = &l[i + 2..];
            if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '!') {
                cur.push(&l[..i]);
                let raw = cur.join("\n");
                let raw = raw.trim_matches('\n');
                if id != "_dummy!_" { out.push((id.to_string(), raw.to_string())); }
                cur.clear();
                continue;
            }
        }
        if !(cur.is_empty() && l.is_empty()) { cur.push(l); }
    }
    out
}

/// `<id>: <value>` lines.
fn parse_pairs(section: &str) -> Vec<(String, String)> {
    section.lines().filter_map(|l| {
        let (id, v) = l.split_once(':')?;
        let id = id.trim();
        (!id.is_empty() && !id.contains(' ')).then(|| (id.to_string(), v.trim().to_string()))
    }).collect()
}

impl ObsidianDrawing {
    /// Reads a drawing. A note marked as a drawing that has no data yet (just
    /// frontmatter) reads as an empty board.
    pub fn parse(text: &str) -> Result<ObsidianDrawing, ObsidianError> {
        // where the data starts
        let data = find_line(text, "# Excalidraw Data", 0).map(|i| (i, true))
            .or_else(|| find_line(text, "## Text Elements", 0).map(|i| (i, false)))
            .or_else(|| find_line(text, "# Text Elements", 0).map(|i| (i, false)));
        let drawing = find_line(text, "## Drawing", data.map_or(0, |d| d.0)).or_else(|| find_line(text, "# Drawing", data.map_or(0, |d| d.0)));
        let Some(drawing) = drawing else {
            if is_obsidian_drawing(text) && data.is_none() {
                return Ok(ObsidianDrawing::new_from_head(text));
            }
            return Err(ObsidianError::NoDrawing);
        };
        let (start, has_data_heading) = data.unwrap_or((drawing, false));
        // `%%` (and blank lines) right before the data hides it
        let before = &text[..start];
        let trimmed = before.trim_end_matches('\n');
        let (head_end, data_hidden) = if trimmed.ends_with("%%") && trimmed[..trimmed.len() - 2].ends_with('\n') {
            (trimmed.len() - 2, true)
        } else { (start, false) };
        let head = text[..head_end].to_string();

        // the sections between the data heading and the drawing
        let body = &text[start..drawing];
        let section = |name: &str| -> &str {
            let Some(at) = find_line(body, name, 0) else { return "" };
            let from = line_end(body, at);
            let next = ["## Text Elements", "# Text Elements", "## Element Links", "## Embedded Files", "%%"].iter()
                .filter_map(|n| find_line(body, n, from)).min().unwrap_or(body.len());
            &body[from..next]
        };
        let texts = parse_texts(if has_data_heading || find_line(body, "## Text Elements", 0).is_some() { section("## Text Elements") } else { section("# Text Elements") });
        let links = parse_pairs(section("## Element Links"));
        let embedded = parse_pairs(section("## Embedded Files"));

        // the scene
        let after = line_end(text, drawing);
        let fence = text[after..].find("```").map(|i| after + i).ok_or(ObsidianError::NoDrawing)?;
        let fence_line_end = line_end(text, fence);
        let compressed = text[fence..fence_line_end].trim() == "```compressed-json";
        let close = text[fence_line_end..].find("```").map(|i| fence_line_end + i).ok_or(ObsidianError::NoDrawing)?;
        let payload = &text[fence_line_end..close];
        let json = if compressed { decompress(payload).ok_or(ObsidianError::BadCompression)? } else { payload.to_string() };
        let mut tail_at = line_end(text, close);
        if text[tail_at..].starts_with("%%") { tail_at += 2; }
        let tail = text[tail_at..].to_string();

        let v: Value = serde_json::from_str(&json).map_err(|e| ObsidianError::BadScene(e.to_string()))?;
        let source = v.get("source").and_then(Value::as_str).unwrap_or(crate::file::FILE_SOURCE).to_string();
        let mut board = BoardFile::from_file(&json).map_err(|e| ObsidianError::BadScene(e.to_string()))?;
        for (id, value) in &embedded {
            if let Some(path) = embedded_path(value) {
                let f = board.files.entry(id.clone()).or_insert_with(|| FileData {
                    id: id.clone(), mime_type: mime_for(path).into(), data_url: None, path: None, created: 0, last_retrieved: None, version: None, extra: Default::default(),
                });
                f.path = Some(path.to_string());
            }
        }
        Ok(ObsidianDrawing { board, compressed, head, data_hidden, has_data_heading, texts, links, embedded, source, tail, original: text.to_string() })
    }

    fn new_from_head(text: &str) -> ObsidianDrawing {
        let mut head = text.to_string();
        if !head.ends_with('\n') { head.push('\n'); }
        ObsidianDrawing {
            board: BoardFile::default(), compressed: true, head, data_hidden: false, has_data_heading: true,
            texts: vec![], links: vec![], embedded: vec![], source: crate::file::FILE_SOURCE.into(), tail: String::new(), original: text.to_string(),
        }
    }

    /// A new drawing holding `board`, with the plugin's frontmatter.
    pub fn new(board: BoardFile) -> ObsidianDrawing {
        let mut d = ObsidianDrawing::new_from_head("---\n\nexcalidraw-plugin: parsed\ntags: [excalidraw]\n\n---\n");
        d.original.clear();
        d.board = board;
        d
    }

    /// Images that have only a data URL. A host that keeps pictures as vault
    /// files writes these out and sets their `path` before `to_markdown`,
    /// as the plugin would; otherwise they stay inside the scene.
    pub fn files_without_path<'a>(&self, board: &'a BoardFile) -> Vec<&'a FileData> {
        board.files.values().filter(|f| f.path.is_none() && f.data_url.is_some()).collect()
    }

    /// The note with `board` in it. Unchanged board: the bytes read.
    pub fn to_markdown(&self, board: &BoardFile) -> String {
        if !self.original.is_empty() && *board == self.board { return self.original.clone(); }
        let mut out = self.head.clone();
        if self.data_hidden { out.push_str("%%\n"); }
        if self.has_data_heading { out.push_str("# Excalidraw Data\n\n"); }
        out.push_str("## Text Elements\n");
        // text: the raw text kept where the element's text is unchanged
        let old_text = |id: &str| self.board.elements.iter().find(|e| e.id == id).and_then(|e| e.text()).map(|t| t.original_text.clone());
        let mut written: Vec<&str> = vec![];
        let mut text_lines = vec![];
        let ordered = self.texts.iter().filter_map(|(id, _)| board.elements.iter().find(|e| &e.id == id))
            .chain(board.elements.iter().filter(|e| !self.texts.iter().any(|(id, _)| id == &e.id)));
        for e in ordered {
            let Kind::Text(t) = &e.kind else { continue };
            if written.contains(&e.id.as_str()) { continue; }
            written.push(&e.id);
            let raw = match self.texts.iter().find(|(id, _)| id == &e.id) {
                Some((_, raw)) if old_text(&e.id).as_deref() == Some(t.original_text.as_str()) => raw.clone(),
                _ => t.original_text.clone(),
            };
            text_lines.push(format!("{raw} ^{}\n\n", e.id));
        }
        for l in &text_lines { out.push_str(l); }
        let links: Vec<(String, String)> = board.elements.iter().filter_map(|e| e.link.as_ref().filter(|l| !l.is_empty()).map(|l| (e.id.clone(), l.clone()))).collect();
        if !links.is_empty() {
            out.push_str("## Element Links\n");
            for (id, l) in &links { out.push_str(&format!("{id}: {l}\n\n")); }
        }
        // embedded: what was there for files still in the board (and lines
        // that aren't vault files, such as equations), then new vault files
        let mut embedded: Vec<String> = vec![];
        for (id, v) in &self.embedded {
            let keep = match embedded_path(v) {
                Some(_) => board.files.get(id).and_then(|f| f.path.as_deref()).map(|p| if embedded_path(v) == Some(p) { v.clone() } else { format!("[[{p}]]") }),
                None => Some(v.clone()),
            };
            if let Some(v) = keep { embedded.push(format!("{id}: {v}\n\n")); }
        }
        for (id, f) in &board.files {
            if let Some(p) = &f.path && !self.embedded.iter().any(|(i, _)| i == id) { embedded.push(format!("{id}: [[{p}]]\n\n")); }
        }
        if !embedded.is_empty() {
            out.push_str("## Embedded Files\n");
            for l in &embedded { out.push_str(l); }
        }
        if !self.data_hidden { out.push_str("%%\n"); }
        // the scene, without the files listed above
        let mut scene = board.clone();
        scene.files.retain(|_, f| f.path.is_none());
        let json = scene.file_json_from(&self.source);
        let json = json.trim_end();
        if self.compressed {
            out.push_str("## Drawing\n```compressed-json\n");
            out.push_str(&compress(json));
        } else {
            out.push_str("## Drawing\n```json\n");
            out.push_str(json);
        }
        out.push_str("\n```\n%%");
        out.push_str(&self.tail);
        out
    }
}
