//! The board's text with real fonts: which face draws each character,
//! shaping (harfrust: kerning, ligatures, marks), line widths for the model
//! (`board_model::text_measure::Measure`) and glyph outlines to draw.
//!
//! Excalidraw measures a line with the canvas's `measureText` under a font
//! string such as `20px Excalifont, Xiaolai, sans-serif, Segoe UI Emoji`
//! (`getFontString`): the browser shapes it with HarfBuzz, taking each
//! character from the first family in the list that has it. `FontStack` does
//! the same with the family and its `get_font_family_fallbacks`:
//!
//! - the crate's bundled faces (`board_model::bundled_fonts`) answer for
//!   Excalifont, Virgil, Nunito, Lilita One, Comic Shanns, Cascadia and
//!   Assistant;
//! - everything else (Helvetica 2, Liberation Sans 9, Xiaolai and the generic
//!   `sans-serif`, `monospace` and emoji fallbacks by their
//!   `FONT_FAMILY_FALLBACKS` numbers, custom families by their interned ids)
//!   comes from the host's `FontProvider`, if any;
//! - a browser always has a `sans-serif` and a `monospace`: when the host
//!   gives none, Assistant and Cascadia stand in, so headless measuring
//!   always has a face. A character no face has is measured and drawn with
//!   the first face's `.notdef`, as a browser draws a missing glyph.
//!
//! Widths are exact: advances in font units scaled by size / units-per-em,
//! with no hinting, as Chrome's `measureText`. Runs are measured
//! independently (no kerning across a font change), also as a browser.
//!
//! Not yet: bidi reordering across runs (a line mixing LTR and RTL is laid out
//! in logical run order; each run is shaped in its own direction).

use std::cell::RefCell;
use std::sync::{Arc, Mutex, RwLock};

use board_model::consts::font_family as ff;
use board_model::text_measure::{self, Font, Measure};
use harfrust::{Buffer, ShapeOptions, ShaperFont};
use read_fonts::model::glyph::outline::{DrawMemory, DrawOptions, PathSink};
use read_fonts::types::GlyphId;
use rustc_hash::FxHashMap;

/// A font file's bytes.
#[derive(Clone)]
pub enum FontData {
    /// Bytes in the binary (`include_bytes!`, a leaked buffer).
    Static(&'static [u8]),
    /// Bytes loaded at run time: a system font, a download.
    Shared(Arc<dyn AsRef<[u8]> + Send + Sync>),
}

impl FontData {
    pub fn bytes(&self) -> &[u8] {
        match self {
            FontData::Static(b) => b,
            FontData::Shared(b) => (**b).as_ref(),
        }
    }
}

impl From<&'static [u8]> for FontData {
    fn from(b: &'static [u8]) -> Self { FontData::Static(b) }
}

impl From<Vec<u8>> for FontData {
    fn from(b: Vec<u8>) -> Self { FontData::Shared(Arc::new(b)) }
}

/// One face of a font file (`index` picks it from a collection, `.ttc`).
#[derive(Clone)]
pub struct FontFile {
    pub data: FontData,
    pub index: u32,
}

impl FontFile {
    pub fn new(data: impl Into<FontData>) -> Self { FontFile { data: data.into(), index: 0 } }
}

/// Where the fonts the crate doesn't bundle come from. `family` is a
/// `FONT_FAMILY` number (Helvetica, Liberation Sans), a
/// `FONT_FAMILY_FALLBACKS` one (`text_measure::XIAOLAI_FALLBACK`,
/// `SANS_SERIF_FALLBACK`, `MONOSPACE_FALLBACK`, `SEGOE_UI_EMOJI_FALLBACK`) or a
/// custom family's interned id (`board_model::custom_fonts`). `None` while a
/// font isn't available (yet: after a download finishes, call
/// `FontStack::forget`).
pub trait FontProvider: Send + Sync {
    fn font(&self, family: u32) -> Option<FontFile>;
}

/// A parsed face, shared by measuring, drawing and SVG export.
pub struct Face {
    data: FontData,
    index: u32,
    font: read_fonts::model::Font,
    units_per_em: f64,
}

impl Face {
    /// Parses a face; `None` if the bytes aren't a font read-fonts reads.
    pub fn new(file: FontFile) -> Option<Face> {
        let blob: read_fonts::model::Blob = match &file.data {
            FontData::Static(b) => (*b).into(),
            FontData::Shared(b) => read_fonts::model::Blob::from(b.clone()),
        };
        let font = read_fonts::model::Font::new(blob, file.index)?;
        if font.num_glyphs() == 0 {
            return None;
        }
        let units_per_em = font.units_per_em() as f64;
        Some(Face { data: file.data, index: file.index, font, units_per_em })
    }

    /// The file's bytes (SVG export subsets them).
    pub fn data(&self) -> &[u8] { self.data.bytes() }
    pub fn index(&self) -> u32 { self.index }
    pub fn units_per_em(&self) -> f64 { self.units_per_em }
    /// The read-fonts model, for whatever else a caller needs.
    pub fn font(&self) -> &read_fonts::model::Font { &self.font }

    /// Whether the face maps the character to a glyph.
    pub fn has_char(&self, c: char) -> bool { self.glyph(c).is_some() }

    pub fn glyph(&self, c: char) -> Option<u32> {
        self.font.charmap().map_unicode(c).filter(|g| g.to_u32() != 0).map(|g| g.to_u32())
    }

    /// The glyph's advance in font units, unshaped.
    pub fn advance(&self, glyph: u32) -> f64 { self.font.glyph_metrics().h_advance(GlyphId::new(glyph)) as f64 }

    /// Draws a glyph `size` px tall with its origin (baseline, pen position)
    /// at `(x, y)`, y down. Returns false for a glyph the face has no outline
    /// for (a space draws nothing but is still true).
    pub fn draw_glyph(&self, glyph: u32, size: f64, x: f64, y: f64, sink: &mut dyn OutlineSink) -> bool {
        let Some(outline) = self.font.outline_glyphs().get(GlyphId::new(glyph)) else { return false };
        let mut adapter = Adapter { sink, scale: size / self.units_per_em, x, y, open: false };
        let ok = outline.draw(&DrawOptions::new(), DrawMemory::Scratch, &mut adapter).is_ok();
        if adapter.open {
            adapter.sink.close();
        }
        ok
    }
}

impl std::fmt::Debug for Face {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Face").field("index", &self.index).field("units_per_em", &self.units_per_em).field("len", &self.data().len()).finish()
    }
}

/// Receives glyph outlines in px, y down.
pub trait OutlineSink {
    fn move_to(&mut self, x: f64, y: f64);
    fn line_to(&mut self, x: f64, y: f64);
    fn quad_to(&mut self, cx: f64, cy: f64, x: f64, y: f64);
    fn curve_to(&mut self, c1x: f64, c1y: f64, c2x: f64, c2y: f64, x: f64, y: f64);
    fn close(&mut self);
}

/// An outline as a list of commands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathCmd {
    MoveTo(f64, f64),
    LineTo(f64, f64),
    QuadTo(f64, f64, f64, f64),
    CurveTo(f64, f64, f64, f64, f64, f64),
    Close,
}

impl OutlineSink for Vec<PathCmd> {
    fn move_to(&mut self, x: f64, y: f64) { self.push(PathCmd::MoveTo(x, y)) }
    fn line_to(&mut self, x: f64, y: f64) { self.push(PathCmd::LineTo(x, y)) }
    fn quad_to(&mut self, cx: f64, cy: f64, x: f64, y: f64) { self.push(PathCmd::QuadTo(cx, cy, x, y)) }
    fn curve_to(&mut self, a: f64, b: f64, c: f64, d: f64, x: f64, y: f64) { self.push(PathCmd::CurveTo(a, b, c, d, x, y)) }
    fn close(&mut self) { self.push(PathCmd::Close) }
}

/// read-fonts' font-unit, y-up path to px, y down. Closes a contour the
/// source left open, so every subpath a sink sees is closed.
struct Adapter<'a> {
    sink: &'a mut dyn OutlineSink,
    scale: f64,
    x: f64,
    y: f64,
    open: bool,
}

impl Adapter<'_> {
    fn p(&self, x: f32, y: f32) -> (f64, f64) { (self.x + x as f64 * self.scale, self.y - y as f64 * self.scale) }
}

impl PathSink for Adapter<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        if self.open {
            self.sink.close();
        }
        let (x, y) = self.p(x, y);
        self.sink.move_to(x, y);
        self.open = true;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.p(x, y);
        self.sink.line_to(x, y);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (cx, cy) = self.p(cx, cy);
        let (x, y) = self.p(x, y);
        self.sink.quad_to(cx, cy, x, y);
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let (ax, ay) = self.p(ax, ay);
        let (bx, by) = self.p(bx, by);
        let (x, y) = self.p(x, y);
        self.sink.curve_to(ax, ay, bx, by, x, y);
    }
    fn close(&mut self) {
        if self.open {
            self.sink.close();
            self.open = false;
        }
    }
}

/// A glyph placed on a line: its pen position plus the shaper's offset, in
/// px from the line's start on the baseline, y down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedGlyph {
    pub glyph: u32,
    pub x: f64,
    pub y: f64,
    /// Byte offset in the line of the text the glyph came from.
    pub cluster: usize,
}

/// Consecutive glyphs from one face.
#[derive(Clone, Debug)]
pub struct GlyphRun {
    pub face: Arc<Face>,
    /// The face's family (a `FONT_FAMILY`, fallback or custom number).
    pub family: u32,
    /// Byte range of the line the run covers.
    pub text: std::ops::Range<usize>,
    pub glyphs: Vec<PlacedGlyph>,
    /// Advance of the run, px.
    pub width: f64,
}

/// A shaped line of text.
#[derive(Clone, Debug, Default)]
pub struct ShapedLine {
    pub runs: Vec<GlyphRun>,
    /// Advance of the line, px: what `measureText(line).width` gives.
    pub width: f64,
    pub size: f64,
}

impl ShapedLine {
    /// Draws the line's glyphs with its start on the baseline at `(x, y)`.
    pub fn draw(&self, x: f64, y: f64, sink: &mut dyn OutlineSink) {
        for run in &self.runs {
            for g in &run.glyphs {
                run.face.draw_glyph(g.glyph, self.size, x + g.x, y + g.y, sink);
            }
        }
    }

    /// The characters each face draws, for SVG export's font subsets.
    pub fn chars_by_face(&self, line: &str) -> Vec<(Arc<Face>, u32, String)> {
        let mut out: Vec<(Arc<Face>, u32, String)> = Vec::new();
        for run in &self.runs {
            let s = &line[run.text.clone()];
            match out.iter_mut().find(|o| Arc::ptr_eq(&o.0, &run.face)) {
                Some(o) => o.2.push_str(s),
                None => out.push((run.face.clone(), run.family, s.to_owned())),
            }
        }
        out
    }
}

/// The faces of a board's text, loaded on first use.
pub struct FontStack {
    provider: Option<Box<dyn FontProvider>>,
    faces: RwLock<FxHashMap<u32, Option<Arc<Face>>>>,
    /// Line advances in font units per em (scale by size), by family and
    /// text: wrapping measures the same words many times.
    widths: Mutex<FxHashMap<(u32, Box<str>), f64>>,
}

const WIDTH_CACHE_MAX: usize = 1 << 14;

impl Default for FontStack {
    fn default() -> Self { FontStack::new() }
}

impl FontStack {
    /// The bundled faces only.
    pub fn new() -> FontStack { FontStack { provider: None, faces: RwLock::default(), widths: Mutex::default() } }

    /// The bundled faces, then `provider`'s.
    pub fn with_provider(provider: impl FontProvider + 'static) -> FontStack {
        FontStack { provider: Some(Box::new(provider)), ..FontStack::new() }
    }

    /// The face of a family, fallback or custom number: bundled, else the
    /// provider's. Cached, including a miss, until `forget`.
    pub fn face(&self, family: u32) -> Option<Arc<Face>> {
        if let Some(f) = self.faces.read().unwrap().get(&family) {
            return f.clone();
        }
        let file = board_model::bundled_fonts::bytes(family).map(FontFile::new).or_else(|| self.provider.as_ref()?.font(family));
        let face = file.and_then(Face::new).map(Arc::new);
        self.faces.write().unwrap().entry(family).or_insert(face).clone()
    }

    /// Drops what's known of a family (a font that has since been
    /// downloaded or registered), and every cached width. The model's own
    /// cache of character widths is the host's to reset
    /// (`text_measure::clear_char_width_cache`).
    pub fn forget(&self, family: u32) {
        self.faces.write().unwrap().remove(&family);
        self.widths.lock().unwrap().clear();
    }

    /// The faces a family's text is drawn with, in order: the family and its
    /// fallbacks, absent ones skipped. A browser always has a `sans-serif` and
    /// a `monospace`; without the host's, a bundled face stands in (Assistant,
    /// Cascadia) under its own number.
    pub fn chain(&self, family: u32) -> Vec<(u32, Arc<Face>)> {
        let mut out: Vec<(u32, Arc<Face>)> = Vec::new();
        for f in std::iter::once(family).chain(text_measure::get_font_family_fallbacks(family)) {
            let stand_in = match f {
                text_measure::SANS_SERIF_FALLBACK => Some(ff::ASSISTANT),
                text_measure::MONOSPACE_FALLBACK => Some(ff::CASCADIA),
                _ => None,
            };
            let found = self.face(f).map(|face| (f, face)).or_else(|| stand_in.and_then(|s| Some((s, self.face(s)?))));
            if let Some((f, face)) = found
                && !out.iter().any(|(_, o)| Arc::ptr_eq(o, &face))
            {
                out.push((f, face));
            }
        }
        out
    }

    /// Splits a line into runs by the first face in the chain that has each
    /// character; marks, variation selectors, joiners and what a joiner joins
    /// stay with the character before them.
    fn itemize(chain: &[(u32, Arc<Face>)], line: &str) -> Vec<(usize, std::ops::Range<usize>)> {
        let mut runs: Vec<(usize, std::ops::Range<usize>)> = Vec::new();
        let mut joined = false;
        for (i, c) in line.char_indices() {
            let end = i + c.len_utf8();
            let attach = joined || is_continuation(c);
            joined = c == '\u{200D}';
            if attach && let Some(last) = runs.last_mut() {
                last.1.end = end;
                continue;
            }
            let face = chain.iter().position(|(_, f)| f.has_char(c)).unwrap_or(0);
            match runs.last_mut() {
                Some(last) if last.0 == face => last.1.end = end,
                _ => runs.push((face, i..end)),
            }
        }
        runs
    }

    /// Shapes one line (no newlines: the model splits text into lines).
    pub fn shape_line(&self, line: &str, font: Font) -> ShapedLine {
        let chain = self.chain(font.family);
        let mut out = ShapedLine { runs: Vec::new(), width: 0., size: font.size };
        if chain.is_empty() {
            return out;
        }
        for (face_ix, range) in Self::itemize(&chain, line) {
            let (family, face) = &chain[face_ix];
            let scale = font.size / face.units_per_em;
            let mut glyphs = Vec::new();
            let mut pen = 0.;
            shape(face, &line[range.clone()], |info, pos| {
                glyphs.push(PlacedGlyph {
                    glyph: info.glyph_id,
                    x: out.width + (pen + pos.x_offset as f64) * scale,
                    y: -(pos.y_offset as f64) * scale,
                    cluster: range.start + info.cluster as usize,
                });
                pen += pos.x_advance as f64;
            });
            let width = pen * scale;
            out.width += width;
            out.runs.push(GlyphRun { face: face.clone(), family: *family, text: range, glyphs, width });
        }
        out
    }

    /// A line's advance in px.
    pub fn line_advance(&self, line: &str, font: Font) -> f64 {
        if line.is_empty() {
            return 0.;
        }
        let key = (font.family, Box::<str>::from(line));
        if let Some(w) = self.widths.lock().unwrap().get(&key) {
            return w * font.size;
        }
        let per_em = self.shape_line(line, Font::new(1., font.family)).width;
        let mut widths = self.widths.lock().unwrap();
        if widths.len() >= WIDTH_CACHE_MAX {
            widths.clear();
        }
        widths.insert(key, per_em);
        per_em * font.size
    }
}

impl Measure for FontStack {
    fn line_width(&self, text: &str, font: Font) -> f64 { self.line_advance(text, font) }
}

thread_local! {
    static BUFFER: RefCell<Option<Buffer>> = const { RefCell::new(None) };
}

/// Shapes `text` with `face` in font units, calling `f` for each glyph in
/// visual order.
fn shape(face: &Face, text: &str, mut f: impl FnMut(&harfrust::GlyphInfo, &harfrust::GlyphPosition)) {
    BUFFER.with(|b| {
        let mut b = b.borrow_mut();
        let buf = b.get_or_insert_with(Buffer::new);
        buf.reset();
        buf.push_str(text);
        buf.guess_segment_properties();
        let shaper = ShaperFont::new(&face.font);
        if harfrust::shape(&shaper, buf, ShapeOptions::new()).is_ok() {
            for (info, pos) in buf.glyph_infos().iter().zip(buf.glyph_positions()) {
                f(info, pos);
            }
        }
    });
}

/// Characters that belong to the cluster before them: combining marks,
/// variation selectors, joiners, emoji modifiers and tags.
fn is_continuation(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670
        | 0x06D6..=0x06DC | 0x06DF..=0x06E4 | 0x0900..=0x0903 | 0x093A..=0x094F | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E
        | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x200C | 0x200D | 0x20D0..=0x20FF | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F
        | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F | 0xE0100..=0xE01EF)
}
