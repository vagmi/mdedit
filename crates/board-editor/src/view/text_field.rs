//! The in-place text editor (upstream's wysiwyg `<textarea>`): drawn here
//! from `TextEditing::layout`, the lines wrapped as the board wraps them
//! (`text_edit::editor_lines`) and filled from `FontStack` outlines, so the
//! text doesn't move when editing starts or ends, rotated with its element.
//! The caret, the selection and IME's marked text are drawn over it; typed
//! text arrives through gpui's input handler (`EntityInputHandler`), the
//! editing keys (arrows, backspace, ⌘A / C / X / V, Enter) are handled
//! here, and the rest (Escape, ⌘Enter, Tab, the zoom and font-size keys)
//! go to `Editor`, which also gets every change as `Input::TextChanged`.
//! Differs: no undo inside the field, no double-click word selection.

use super::paint::{Frame, fill_segs, hsla};
use super::BoardView;
use crate::canvas::Mods;
use crate::editor::Editor;
use crate::fonts::{FontStack, OutlineSink};
use crate::picture::Seg;
use board_model::text_edit::{EditorLayout, editor_lines};
use board_model::text_measure::{Font, get_line_height_in_px, get_vertical_offset};
use board_model::text_wrapping::WrappedTextLine;
use board_model::types::{ElementType, TextAlign};
use gpui_kit::*;
use std::ops::Range;

#[derive(Default)]
pub struct Field {
    pub value: String,
    anchor: usize,
    head: usize,
    marked: Option<Range<usize>>,
    dragging: bool,
}

/// What a key did in the field.
pub enum Key { Edited, Moved, Typed, Editor }

struct Geom {
    layout: EditorLayout,
    lines: Vec<WrappedTextLine>,
    font: Font,
    lh: f64,
    vo: f64,
    /// Each line's left edge (box-local).
    x0: Vec<f64>,
}

fn fit(s: &str, i: usize) -> usize { let mut i = i.min(s.len()); while !s.is_char_boundary(i) { i -= 1; } i }

impl Geom {
    fn of(e: &Editor, fonts: &FontStack, value: &str) -> Option<Geom> {
        let l = e.text.as_ref()?.layout.clone()?;
        let font = l.font;
        let mut lines = editor_lines(fonts, &l.text, value, l.wraps);
        if lines.is_empty() { lines.push(WrappedTextLine { text: String::new(), start: 0, end: 0 }); }
        let lh = get_line_height_in_px(font.size, l.line_height);
        let vo = get_vertical_offset(font.family, font.size, lh);
        let w = l.placement.width;
        let x0 = lines.iter().map(|ln| {
            let lw = fonts.line_advance(&value[fit(value, ln.start)..fit(value, ln.end)], font);
            match l.text_align { TextAlign::Left => 0., TextAlign::Center => (w - lw) / 2., TextAlign::Right => w - lw }
        }).collect();
        Some(Geom { layout: l, lines, font, lh, vo, x0 })
    }
    fn to_canvas(&self, p: [f64; 2]) -> [f64; 2] { self.layout.placement.to_view(p) }
    fn to_local(&self, p: [f64; 2]) -> [f64; 2] {
        let pl = &self.layout.placement;
        let (dx, dy) = (p[0] - pl.anchor[0], p[1] - pl.anchor[1]);
        let (s, c) = (-pl.angle).sin_cos();
        let (x, y) = (dx * c - dy * s, dx * s + dy * c);
        [x / pl.zoom - pl.origin_x, y / pl.zoom]
    }
    /// The line a caret at `i` is on (a soft wrap's end goes to the next line).
    fn line_of(&self, i: usize) -> usize {
        let n = self.lines.len();
        (0..n).find(|&k| { let l = &self.lines[k]; i >= l.start && (i < l.end || k == n - 1 || self.lines[k + 1].start > i) }).unwrap_or(n - 1)
    }
    fn x_of(&self, fonts: &FontStack, value: &str, i: usize) -> (usize, f64) {
        let k = self.line_of(i);
        let l = &self.lines[k];
        let (a, b) = (fit(value, l.start), fit(value, i.clamp(l.start, l.end.max(l.start))));
        (k, self.x0[k] + fonts.line_advance(&value[a..b.max(a)], self.font))
    }
    /// The caret closest to a box-local point.
    fn index_at(&self, fonts: &FontStack, value: &str, p: [f64; 2]) -> usize {
        let k = ((p[1] / self.lh).floor().max(0.) as usize).min(self.lines.len() - 1);
        self.index_in_line(fonts, value, k, p[0])
    }
    fn index_in_line(&self, fonts: &FontStack, value: &str, k: usize, x: f64) -> usize {
        let l = &self.lines[k];
        let (a, b) = (fit(value, l.start), fit(value, l.end));
        let mut best = (f64::INFINITY, a);
        let mut i = a;
        loop {
            let d = (self.x0[k] + fonts.line_advance(&value[a..i], self.font) - x).abs();
            if d < best.0 { best = (d, i); }
            if i >= b { break; }
            i += value[i..].chars().next().map_or(1, char::len_utf8);
        }
        best.1
    }
    fn inside(&self, p: [f64; 2]) -> bool {
        let q = self.to_local(p);
        let pad = 4. / self.layout.placement.zoom;
        let w = self.layout.placement.width.max(self.lh * 0.5);
        q[0] >= -pad && q[0] <= w + pad && q[1] >= -pad && q[1] <= self.layout.height.max(self.lh * self.lines.len() as f64) + pad
    }
}

fn prev_char(s: &str, i: usize) -> usize { s[..i].chars().next_back().map_or(i, |c| i - c.len_utf8()) }
fn next_char(s: &str, i: usize) -> usize { s[i..].chars().next().map_or(i, |c| i + c.len_utf8()) }
fn prev_word(s: &str, mut i: usize) -> usize {
    while i > 0 && s[..i].chars().next_back().is_some_and(char::is_whitespace) { i = prev_char(s, i); }
    while i > 0 && s[..i].chars().next_back().is_some_and(|c| !c.is_whitespace()) { i = prev_char(s, i); }
    i
}
fn next_word(s: &str, mut i: usize) -> usize {
    while i < s.len() && s[i..].chars().next().is_some_and(char::is_whitespace) { i = next_char(s, i); }
    while i < s.len() && s[i..].chars().next().is_some_and(|c| !c.is_whitespace()) { i = next_char(s, i); }
    i
}

impl Field {
    pub fn selection(&self) -> Range<usize> { self.anchor.min(self.head)..self.anchor.max(self.head) }
    pub fn dragging(&self) -> bool { self.dragging }

    /// Takes the editor's text and selection (after it changed them).
    pub fn sync(&mut self, e: &Editor) {
        match &e.text {
            None => *self = Field::default(),
            Some(t) => {
                if self.value != t.value { self.marked = None; }
                self.value = t.value.clone();
                if self.selection() != t.selection { (self.anchor, self.head) = (t.selection.start, t.selection.end); }
                self.anchor = fit(&self.value, self.anchor);
                self.head = fit(&self.value, self.head);
            }
        }
    }

    fn select(&mut self, anchor: usize, head: usize) { (self.anchor, self.head) = (fit(&self.value, anchor), fit(&self.value, head)); }

    fn replace(&mut self, r: Range<usize>, text: &str) {
        let r = fit(&self.value, r.start)..fit(&self.value, r.end);
        self.value.replace_range(r.clone(), text);
        let at = r.start + text.len();
        self.select(at, at);
        self.marked = None;
    }

    /// A press on the field: the caret there (true), or not on it.
    pub fn press(&mut self, e: &mut Editor, fonts: &FontStack, at: [f64; 2], clicks: usize) -> bool {
        let Some(g) = Geom::of(e, fonts, &self.value) else { return false };
        if !g.inside(at) { return false; }
        if clicks >= 3 { self.select(0, self.value.len()); return true; }
        let i = g.index_at(fonts, &self.value, g.to_local(at));
        if clicks == 2 {
            self.select(prev_word(&self.value, i).min(i), next_word(&self.value, i));
            return true;
        }
        self.select(i, i);
        self.dragging = true;
        true
    }

    /// A drag that started on the field: the selection follows. True when it moved.
    pub fn drag(&mut self, e: &mut Editor, fonts: &FontStack, at: [f64; 2]) -> bool {
        let Some(g) = Geom::of(e, fonts, &self.value) else { return false };
        let i = g.index_at(fonts, &self.value, g.to_local(at));
        let moved = i != self.head;
        self.head = i;
        moved
    }

    pub fn release(&mut self) -> bool { std::mem::replace(&mut self.dragging, false) }

    pub fn key(&mut self, e: &mut Editor, fonts: &FontStack, key: &str, m: Mods, cx: &mut App) -> Key {
        let cmd = m.ctrl_or_cmd();
        let v = &self.value;
        let sel = self.selection();
        let h = self.head;
        let go = |f: &mut Field, to: usize| { let to = fit(&f.value, to); if m.shift { f.head = to } else { f.select(to, to) } Key::Moved };
        match key {
            "backspace" => {
                let r = if !sel.is_empty() { sel } else if cmd { line_start(e, fonts, v, h)..h } else if m.alt { prev_word(v, h)..h } else { prev_char(v, h)..h };
                if r.is_empty() { return Key::Moved; }
                self.replace(r, "");
                Key::Edited
            }
            "delete" => {
                let r = if !sel.is_empty() { sel } else if m.alt { h..next_word(v, h) } else { h..next_char(v, h) };
                if r.is_empty() { return Key::Moved; }
                self.replace(r, "");
                Key::Edited
            }
            "left" => {
                if !m.shift && !sel.is_empty() && !cmd && !m.alt { self.select(sel.start, sel.start); return Key::Moved; }
                let to = if cmd { line_start(e, fonts, v, h) } else if m.alt { prev_word(v, h) } else { prev_char(v, h) };
                go(self, to)
            }
            "right" => {
                if !m.shift && !sel.is_empty() && !cmd && !m.alt { self.select(sel.end, sel.end); return Key::Moved; }
                let to = if cmd { line_end(e, fonts, v, h) } else if m.alt { next_word(v, h) } else { next_char(v, h) };
                go(self, to)
            }
            "up" | "down" => {
                let down = key == "down";
                let to = if cmd { if down { v.len() } else { 0 } } else {
                    match Geom::of(e, fonts, v) {
                        Some(g) => {
                            let (k, x) = g.x_of(fonts, v, h);
                            if !down && k == 0 { 0 } else if down && k + 1 >= g.lines.len() { v.len() } else { g.index_in_line(fonts, v, if down { k + 1 } else { k - 1 }, x) }
                        }
                        None => h,
                    }
                };
                go(self, to)
            }
            "home" => { let to = line_start(e, fonts, v, h); go(self, to) }
            "end" => { let to = line_end(e, fonts, v, h); go(self, to) }
            "enter" if !cmd => { self.replace(sel, "\n"); Key::Edited }
            "a" if cmd && !m.shift && !m.alt => { self.select(0, v.len()); Key::Moved }
            "c" | "x" if cmd && !m.shift && !m.alt => {
                if sel.is_empty() { return Key::Moved; }
                cx.write_to_clipboard(ClipboardItem::new_string(v[sel.clone()].to_string()));
                if key == "x" { self.replace(sel, ""); return Key::Edited; }
                Key::Moved
            }
            "v" if cmd && !m.alt => {
                let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) else { return Key::Moved };
                self.replace(sel, &t.replace("\r\n", "\n"));
                Key::Edited
            }
            "escape" | "tab" => Key::Editor,
            _ if cmd || m.ctrl => Key::Editor,
            _ => Key::Typed,
        }
    }

    pub fn paint(&self, e: &Editor, fonts: &FontStack, f: &Frame, window: &mut Window) {
        let Some(g) = Geom::of(e, fonts, &self.value) else { return };
        let v = &self.value;
        let at = |p: [f64; 2]| { let q = g.to_canvas(p); point(f.at.x + px(q[0] as f32), f.at.y + px(q[1] as f32)) };
        let quad = |window: &mut Window, x1: f64, y1: f64, x2: f64, y2: f64, c: Hsla| {
            let mut pb = PathBuilder::fill();
            pb.move_to(at([x1, y1]));
            pb.line_to(at([x2, y1]));
            pb.line_to(at([x2, y2]));
            pb.line_to(at([x1, y2]));
            pb.close();
            if let Ok(p) = pb.build() { window.paint_path(p, c); }
        };
        let accent = if f.dark { board_model::color::Rgba::rgb(0xb4, 0xb0, 0xff) } else { board_model::color::Rgba::rgb(0x69, 0x65, 0xdb) };
        // the selection
        let sel = self.selection();
        if !sel.is_empty() {
            for (k, l) in g.lines.iter().enumerate() {
                let (s, t) = (sel.start.max(l.start), sel.end.min(l.end));
                if s > t || (s == t && !(sel.start <= l.end && sel.end > l.end)) { continue; }
                let xs = g.x0[k] + fonts.line_advance(&v[fit(v, l.start)..fit(v, s)], g.font);
                let mut xe = g.x0[k] + fonts.line_advance(&v[fit(v, l.start)..fit(v, t)], g.font);
                if sel.end > l.end && k + 1 < g.lines.len() { xe += g.font.size * 0.3; }
                let top = k as f64 * g.lh;
                quad(window, xs, top, xe, top + g.lh, hsla(accent, 0.3));
            }
        }
        // the text
        let color = board_model::display::theme_color(board_model::color::color_or_black(&g.layout.color), ElementType::Text, f.dark);
        let mut sink = Sink { g: &g, segs: vec![] };
        for (k, l) in g.lines.iter().enumerate() {
            let text = &v[fit(v, l.start)..fit(v, l.end)];
            if text.is_empty() { continue; }
            fonts.shape_line(text, g.font).draw(g.x0[k], k as f64 * g.lh + g.vo, &mut sink);
        }
        let (ox, oy) = (f32::from(f.at.x), f32::from(f.at.y));
        fill_segs(window, &sink.segs, false, |p| point(px(ox + p[0]), px(oy + p[1])), hsla(color, g.layout.opacity as f32));
        // marked (IME) text underlined
        if let Some(m) = &self.marked {
            let (k, x1) = g.x_of(fonts, v, m.start);
            let (_, x2) = g.x_of(fonts, v, m.end);
            let y = k as f64 * g.lh + g.vo + g.font.size * 0.12;
            quad(window, x1, y, x2, y + 1.5 / g.layout.placement.zoom, hsla(color, 0.8));
        }
        // the caret
        let (k, x) = g.x_of(fonts, v, self.head);
        let top = k as f64 * g.lh;
        let w = 1.5 / g.layout.placement.zoom;
        quad(window, x - w / 2., top, x + w / 2., top + g.lh, hsla(color, 1.));
    }
}

fn line_start(e: &Editor, fonts: &FontStack, v: &str, i: usize) -> usize {
    Geom::of(e, fonts, v).map_or(0, |g| g.lines[g.line_of(i)].start)
}
fn line_end(e: &Editor, fonts: &FontStack, v: &str, i: usize) -> usize {
    Geom::of(e, fonts, v).map_or(v.len(), |g| g.lines[g.line_of(i)].end)
}

struct Sink<'a> { g: &'a Geom, segs: Vec<Seg> }
impl Sink<'_> {
    fn p(&self, x: f64, y: f64) -> [f32; 2] { let q = self.g.to_canvas([x, y]); [q[0] as f32, q[1] as f32] }
}
impl OutlineSink for Sink<'_> {
    fn move_to(&mut self, x: f64, y: f64) { let p = self.p(x, y); self.segs.push(Seg::Move(p)) }
    fn line_to(&mut self, x: f64, y: f64) { let p = self.p(x, y); self.segs.push(Seg::Line(p)) }
    fn quad_to(&mut self, cx: f64, cy: f64, x: f64, y: f64) { let (c, p) = (self.p(cx, cy), self.p(x, y)); self.segs.push(Seg::Quad(c, p)) }
    fn curve_to(&mut self, a: f64, b: f64, c: f64, d: f64, x: f64, y: f64) { let (c1, c2, p) = (self.p(a, b), self.p(c, d), self.p(x, y)); self.segs.push(Seg::Cubic(c1, c2, p)) }
    fn close(&mut self) { self.segs.push(Seg::Close) }
}

// ---- the input handler (typing, IME)

fn to_utf16(s: &str, i: usize) -> usize { s[..fit(s, i)].encode_utf16().count() }
fn from_utf16(s: &str, u: usize) -> usize {
    let mut n = 0;
    for (i, c) in s.char_indices() { if n >= u { return i; } n += c.len_utf16(); }
    s.len()
}
fn range_from_utf16(s: &str, r: &Range<usize>) -> Range<usize> { from_utf16(s, r.start)..from_utf16(s, r.end) }
fn range_to_utf16(s: &str, r: &Range<usize>) -> Range<usize> { to_utf16(s, r.start)..to_utf16(s, r.end) }

impl EntityInputHandler for BoardView {
    fn text_for_range(&mut self, range: Range<usize>, adjusted: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let v = &self.field.value;
        let r = range_from_utf16(v, &range);
        adjusted.replace(range_to_utf16(v, &r));
        Some(v[r].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        self.editor.text.as_ref()?;
        let f = &self.field;
        Some(UTF16Selection { range: range_to_utf16(&f.value, &f.selection()), reversed: f.head < f.anchor })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.field.marked.as_ref().map(|m| range_to_utf16(&self.field.value, m))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) { self.field.marked = None; cx.notify(); }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.text.is_none() { return; }
        let f = &mut self.field;
        let r = range.map(|r| range_from_utf16(&f.value, &r)).or(f.marked.clone()).unwrap_or(f.selection());
        f.replace(r, text);
        self.send_text(window, cx);
    }

    fn replace_and_mark_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, selected: Option<Range<usize>>, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.text.is_none() { return; }
        let f = &mut self.field;
        let r = range.map(|r| range_from_utf16(&f.value, &r)).or(f.marked.clone()).unwrap_or(f.selection());
        f.replace(r.clone(), text);
        f.marked = (!text.is_empty()).then(|| r.start..r.start + text.len());
        if let Some(s) = selected {
            let base = to_utf16(&f.value, r.start);
            let (a, b) = (from_utf16(&f.value, base + s.start), from_utf16(&f.value, base + s.end));
            f.select(a, b);
        }
        self.send_text(window, cx);
    }

    fn bounds_for_range(&mut self, range: Range<usize>, _: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let v = self.field.value.clone();
        let g = Geom::of(&self.editor, &self.fonts, &v)?;
        let i = from_utf16(&v, range.start);
        let (k, x) = g.x_of(&self.fonts, &v, i);
        let (a, b) = (g.to_canvas([x, k as f64 * g.lh]), g.to_canvas([x, (k + 1) as f64 * g.lh]));
        let o = self.canvas.get().origin;
        Some(Bounds::from_corners(point(o.x + px(a[0] as f32), o.y + px(a[1].min(b[1]) as f32)), point(o.x + px(a[0] as f32 + 1.), o.y + px(a[1].max(b[1]) as f32))))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let v = self.field.value.clone();
        let g = Geom::of(&self.editor, &self.fonts, &v)?;
        let at = self.local(p);
        let i = g.index_at(&self.fonts, &v, g.to_local(at));
        Some(to_utf16(&v, i))
    }
}
