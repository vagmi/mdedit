//! A board as a file: a standalone `.excalidraw` file (the official JSON), or
//! the compact scene JSON (`{"elements":[…],"files":{…}}`) a host can keep
//! inside another document. Reading goes through `restore`, writing through
//! `json`; deleted elements are left out, as upstream's export does. From
//! quiet-md's `whiteboard.rs`, without its document blocks and `.assets`
//! store.

use crate::export_svg::{SvgExportOpts, export_to_svg};
use crate::json::{serialize_as_json, serialize_scene};
use crate::restore::{ExportedAppState, RestoreOpts, load_file, load_scene};
use crate::text_measure::{Font, Measure};
use crate::types::{Element, FileData};
use std::collections::BTreeMap;

/// A new block's height in the page, px.
pub const DEFAULT_HEIGHT: f32 = 360.;
/// What `.excalidraw` files `file_json` writes say made them (`source`;
/// upstream writes the page's origin). `file_json_from` takes another.
pub const FILE_SOURCE: &str = "https://github.com/vagmi/mdedit";

/// One scene: `elements`, `files` and `app` (canvas color, grid, locked
/// groups), in a document or a `.excalidraw` file. `height` is the block's
/// height in the page (files ignore it).
#[derive(Clone, Debug, PartialEq)]
pub struct Board {
    /// Non-deleted, in z-order (fractional-index order).
    pub elements: Vec<Element>,
    pub files: BTreeMap<String, FileData>,
    pub app: ExportedAppState,
    pub height: f32,
}

impl Default for Board {
    fn default() -> Self { Board { elements: vec![], files: BTreeMap::new(), app: ExportedAppState::default(), height: DEFAULT_HEIGHT } }
}

impl Board {
    fn new(elements: Vec<Element>, files: BTreeMap<String, FileData>, app: ExportedAppState, height: f32) -> Board {
        Board { elements: elements.into_iter().filter(|e| !e.is_deleted).collect(), files, app, height }
    }

    /// The document form (`{"elements":[…],"files":{…}}`); None when it isn't
    /// scene JSON (the element then stays as it came).
    pub fn from_scene(json: &str, height: f32) -> Option<Board> {
        let d = load_scene(json, &RestoreOpts::load()).ok()?;
        Some(Board::new(d.elements, d.files, d.app_state, height))
    }

    pub fn scene_json(&self) -> String { serialize_scene(&self.elements, &self.files, &self.app) }

    /// A `.excalidraw` file.
    pub fn from_file(json: &str) -> anyhow::Result<Board> {
        let d = load_file(json, &RestoreOpts::load()).map_err(anyhow::Error::msg)?;
        Ok(Board::new(d.elements, d.files, d.app_state, DEFAULT_HEIGHT))
    }

    pub fn file_json(&self) -> String { self.file_json_from(FILE_SOURCE) }

    /// `file_json` naming another `source`.
    pub fn file_json_from(&self, source: &str) -> String { serialize_as_json(&self.elements, &self.app, &self.files, source) + "\n" }

    /// `getSceneVersion` plus the count: changes whenever an element does.
    /// Caches (thumbnails, `hash_block`) key on it.
    pub fn version(&self) -> u64 {
        self.elements.iter().fold(self.elements.len() as u64, |n, e| n.wrapping_mul(31).wrapping_add(e.version as u64 ^ e.version_nonce as u64))
    }

    /// What search sees: text elements' original text and frame names.
    pub fn plain_text(&self) -> String {
        let mut out: Vec<&str> = vec![];
        for e in &self.elements {
            if let Some(t) = e.text() && !t.original_text.trim().is_empty() { out.push(&t.original_text); }
            if let Some(n) = e.frame_name().filter(|n| !n.trim().is_empty()) { out.push(n); }
        }
        out.join("\n")
    }

    /// A standalone SVG (Markdown / HTML export): `href` turns an image file
    /// into what its `<image href>` says (None: left out).
    pub fn svg(&self, m: &dyn Measure, href: &dyn Fn(&FileData) -> Option<String>) -> String {
        let opts = SvgExportOpts { background: self.app.view_background_color.clone(), image_href: Some(href), ..Default::default() };
        export_to_svg(&self.elements, &self.files, m, &opts)
    }

    /// The image export dialog's SVG (`exportToSvg` with its options): the
    /// pictures as their data URLs (pass a board `with_inline_files`), the
    /// scene in `<metadata>` when `o.embed_scene` (`exportEmbedScene`).
    pub fn export_svg(&self, m: &dyn Measure, o: &ImageExport) -> String {
        let opts = SvgExportOpts { background: self.app.view_background_color.clone(), paint_background: o.background, dark: o.dark, exporting_frame: o.frame.clone(), scale: o.scale, ..Default::default() };
        let svg = export_to_svg(&self.elements, &self.files, m, &opts);
        if !o.embed_scene { return svg; }
        svg.replacen("<metadata></metadata>", &format!("<metadata>{}</metadata>", crate::encode::encode_svg_base64_payload(&self.file_json())), 1)
    }

    /// The board with each image file carrying its picture as a data URL, as
    /// upstream's `files` do: `read` gives the bytes of a file's `path` (a
    /// host that keeps pictures as files, such as Obsidian's `.excalidraw.md`).
    /// `keep_path`: the path stays beside the data URL; otherwise it goes. A
    /// file that can't be read is left as it was.
    pub fn with_inline_files(&self, read: &dyn Fn(&str) -> Option<Vec<u8>>, keep_path: bool) -> Board {
        use base64::Engine;
        let mut out = self.clone();
        for f in out.files.values_mut() {
            if f.data_url.is_none() && let Some(bytes) = f.path.as_deref().and_then(read) {
                f.data_url = Some(format!("data:{};base64,{}", f.mime_type, base64::engine::general_purpose::STANDARD.encode(bytes)));
                if !keep_path { f.path = None; }
            }
        }
        out
    }

    /// Board JSON copied from a board (ours or excalidraw.com's
    /// `excalidraw/clipboard`), or a whole `.excalidraw` file, pasted
    /// somewhere that takes a board: a board holding those elements (and the
    /// file's canvas). None for any other text, or JSON without elements.
    pub fn from_clipboard(text: &str) -> Option<Board> {
        use crate::consts::{EXPORT_DATA_TYPE_CLIPBOARD, EXPORT_DATA_TYPE_EXCALIDRAW};
        let t = text.trim();
        if !t.starts_with('{') { return None; }
        let v: serde_json::Value = serde_json::from_str(t).ok()?;
        let ty = v.get("type").and_then(serde_json::Value::as_str)?;
        if v.get("elements").is_none_or(|e| !e.is_array()) { return None; }
        let opts = RestoreOpts::load();
        let (elements, app) = match ty {
            EXPORT_DATA_TYPE_EXCALIDRAW => (crate::restore::restore_elements(v.get("elements"), None, &opts), crate::restore::restore_app_state(v.get("appState"), None)),
            EXPORT_DATA_TYPE_CLIPBOARD => (crate::restore::restore_elements(v.get("elements"), None, &opts), ExportedAppState::default()),
            // (skeletons, `excalidraw-api/clipboard`, need a text measurer: only a board takes them)
            _ => return None,
        };
        let b = Board::new(elements, crate::restore::restore_files(v.get("files")), app, DEFAULT_HEIGHT);
        (!b.elements.is_empty()).then_some(b)
    }

    /// The image files that hold their picture inline (`dataURL`): what a
    /// host that keeps pictures as files would write out.
    pub fn inline_file_ids(&self) -> Vec<String> { self.files.iter().filter(|(_, f)| f.data_url.is_some()).map(|(k, _)| k.clone()).collect() }
}

/// The image export dialog's choices (`appState.export*`, `exportingFrame`).
#[derive(Clone, Debug, PartialEq)]
pub struct ImageExport {
    /// `exportBackground`: the canvas color behind (else transparent).
    pub background: bool,
    /// `exportWithDarkMode`.
    pub dark: bool,
    /// `exportEmbedScene`: the scene inside the picture, so it opens again as elements.
    pub embed_scene: bool,
    /// `exportScale`: 1, 2 or 3.
    pub scale: f64,
    /// The single frame selected, exported on its own (`exportingFrame`).
    pub frame: Option<String>,
}

impl Default for ImageExport {
    fn default() -> Self { ImageExport { background: true, dark: false, embed_scene: false, scale: 1., frame: None } }
}

/// A data URL's bytes and the file extension its type takes
/// (`png`, `jpg`, `gif`, `webp`, `bmp`, `svg`); None for anything else.
pub fn data_url_bytes(url: &str) -> Option<(Vec<u8>, &'static str)> {
    use base64::Engine;
    let (head, b64) = url.strip_prefix("data:")?.split_once(";base64,")?;
    let ext = match head.split(';').next()?.trim().to_ascii_lowercase().as_str() {
        "image/png" => "png", "image/jpeg" | "image/jpg" => "jpg", "image/gif" => "gif", "image/webp" => "webp", "image/bmp" | "image/x-ms-bmp" => "bmp",
        "image/svg+xml" => "svg", _ => return None,
    };
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim()).ok()?;
    Some((bytes, ext))
}

/// Text widths without a font system (export): wide characters one em,
/// others 0.55 em. Editors measure with real fonts instead.
pub struct ApproxMeasure;
impl Measure for ApproxMeasure {
    fn line_width(&self, text: &str, font: Font) -> f64 {
        text.chars().map(|c| if unicode_width::UnicodeWidthChar::width(c).unwrap_or(1) >= 2 { 1. } else { 0.55 }).sum::<f64>() * font.size
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FIXTURE: &str = include_str!("../tests/fixtures/board/all-elements.excalidraw");

    #[test]
    fn file_and_scene_forms_round_trip() {
        let b = Board::from_file(FIXTURE).unwrap();
        assert!(!b.elements.is_empty());
        assert_eq!(Board::from_file(&b.file_json()).unwrap(), b);
        let s = Board::from_scene(&b.scene_json(), 300.).unwrap();
        assert_eq!((&s.elements, &s.files, s.height), (&b.elements, &b.files, 300.));
        assert_eq!(s.scene_json(), b.scene_json());
        let text = b.plain_text();
        assert!(text.contains("Hello world") && text.contains("Group A"), "{text}");
        assert!(Board::from_scene("[1]", 1.).is_none() && Board::from_scene("nope", 1.).is_none());
        assert!(b.svg(&ApproxMeasure, &|f| f.data_url.clone()).starts_with("<svg"));
    }
}
