//! The display list painted with tiny-skia, as upstream's `exportToCanvas`
//! paints a scene on a canvas (`renderStaticScene`): the pictures of boards
//! (embeds in notes, copies as PNG), and what `tests/oracle_render.rs`
//! compares pixel by pixel against upstream's canvas. The board view itself
//! draws through gpui (`view`).
//!
//! As the canvas: the export frame scaled by `scale`, the background filled
//! first, each element translated to its origin and rotated about its
//! center, its opacity applied to every paint (`globalAlpha`), a frame
//! child clipped to its frame, an arrow's label knocked out of its line.
//! Text is filled from `FontStack` outlines on each line's baseline, the
//! anchor by alignment and the line's measured width (`textAlign`). An
//! image that doesn't decode (or isn't PNG or SVG) is its placeholder box.
//!
//! Like node-canvas, and unlike a browser, an SVG image isn't inverted in
//! the dark theme: upstream sets `context.filter = DARK_THEME_FILTER` for
//! one, which node-canvas ignores. The board view applies it, SVG export does
//! (`export_svg`), and `oracle_render`'s SVG half checks that; `board_png`
//! (pictures of boards in notes) doesn't yet.

use crate::fonts::{FontStack, OutlineSink};
use board_model::color::Rgba;
use board_model::display::{self, DisplayItem, ElementDisplay, FillRule, LineCap, LineJoin, Paint};
use board_model::export_svg::PreparedExport;
use board_model::shape::PathCmd;
use board_model::text_measure::Font;
use board_model::types::{FileData, TextAlign};
use std::collections::BTreeMap;
use tiny_skia as sk;

pub struct RasterOpts<'a> {
    pub scale: f64,
    /// `viewBackgroundColor`, or None for a transparent export.
    pub background: Option<&'a str>,
    pub dark: bool,
}

/// Paints the prepared export: `round(size * scale)` pixels, as upstream.
pub fn render(prep: &PreparedExport, files: &BTreeMap<String, FileData>, stack: &FontStack, o: &RasterOpts) -> sk::Pixmap {
    let w = ((prep.width * o.scale).round() as u32).max(1);
    let h = ((prep.height * o.scale).round() as u32).max(1);
    let mut px = sk::Pixmap::new(w, h).unwrap();
    let canvas = display::canvas_color(o.background.unwrap_or("#ffffff"), o.dark);
    if o.background.is_some() {
        px.fill(color(canvas, 1.));
    }
    let base = sk::Transform::from_scale(o.scale as f32, o.scale as f32).pre_translate(prep.offset[0] as f32, prep.offset[1] as f32);
    for ed in &prep.list {
        let t = base
            .pre_translate(ed.origin[0] as f32, ed.origin[1] as f32)
            .pre_concat(sk::Transform::from_rotate_at(ed.angle.to_degrees() as f32, ed.center[0] as f32, ed.center[1] as f32));
        let mask = element_mask(ed, base, t, w, h);
        let cx = Cx { ed, canvas, dark: o.dark, t, mask: mask.as_ref(), scale: o.scale };
        for item in &ed.items {
            paint_item(&mut px, item, &cx, files, stack);
        }
    }
    px
}

struct Cx<'a> {
    ed: &'a ElementDisplay,
    canvas: Rgba,
    dark: bool,
    t: sk::Transform,
    mask: Option<&'a sk::Mask>,
    scale: f64,
}

impl Cx<'_> {
    fn paint(&self, p: Paint) -> sk::Color {
        let c = match p {
            Paint::Color(c) => display::theme_color(c, self.ed.ty, self.dark),
            Paint::CanvasBackground => self.canvas,
            Paint::Neutral(n) => n.light(),
        };
        color(c, self.ed.opacity)
    }
}

fn color(c: Rgba, opacity: f64) -> sk::Color { sk::Color::from_rgba8(c.r, c.g, c.b, (c.a as f64 * opacity).round() as u8) }

fn sk_paint(c: sk::Color) -> sk::Paint<'static> {
    let mut p = sk::Paint::default();
    p.set_color(c);
    p.anti_alias = true;
    p
}

/// The frame clip (scene coordinates) and the label knockout (local), as
/// one coverage mask.
fn element_mask(ed: &ElementDisplay, base: sk::Transform, t: sk::Transform, w: u32, h: u32) -> Option<sk::Mask> {
    if ed.clip.is_none() && ed.knockout.is_none() {
        return None;
    }
    let mut mask = sk::Mask::new(w, h)?;
    match &ed.clip {
        Some(c) => {
            let [x, y, cw, ch] = c.rect;
            let path = rounded_rect(x, y, cw, ch, c.radius)?;
            let rot = sk::Transform::from_rotate_at(c.angle.to_degrees() as f32, (x + cw / 2.) as f32, (y + ch / 2.) as f32);
            mask.fill_path(&path, sk::FillRule::Winding, true, base.pre_concat(rot));
        }
        None => mask.data_mut().fill(255),
    }
    if let Some([kx, ky, kw, kh]) = ed.knockout {
        let mut pb = sk::PathBuilder::new();
        pb.push_rect(sk::Rect::from_xywh(-1e5, -1e5, 2e5, 2e5)?);
        pb.push_rect(sk::Rect::from_xywh(kx as f32, ky as f32, kw as f32, kh as f32)?);
        mask.intersect_path(&pb.finish()?, sk::FillRule::EvenOdd, true, t);
    }
    Some(mask)
}

fn rounded_rect(x: f64, y: f64, w: f64, h: f64, r: f64) -> Option<sk::Path> {
    let r = r.min(w / 2.).min(h / 2.).max(0.) as f32;
    let (x, y, w, h) = (x as f32, y as f32, w as f32, h as f32);
    let mut pb = sk::PathBuilder::new();
    if r == 0. {
        pb.push_rect(sk::Rect::from_xywh(x, y, w, h)?);
        return pb.finish();
    }
    // quarter circles as cubics (k = 4/3 (sqrt 2 - 1))
    let k = 0.552_284_8 * r;
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn path(cmds: &[PathCmd]) -> Option<sk::Path> {
    let mut pb = sk::PathBuilder::new();
    for c in cmds {
        match *c {
            PathCmd::MoveTo(p) => pb.move_to(p[0] as f32, p[1] as f32),
            PathCmd::LineTo(p) => pb.line_to(p[0] as f32, p[1] as f32),
            PathCmd::QuadTo(a, p) => pb.quad_to(a[0] as f32, a[1] as f32, p[0] as f32, p[1] as f32),
            PathCmd::CubicTo(a, b, p) => pb.cubic_to(a[0] as f32, a[1] as f32, b[0] as f32, b[1] as f32, p[0] as f32, p[1] as f32),
            PathCmd::Close => pb.close(),
        }
    }
    pb.finish()
}

fn paint_item(px: &mut sk::Pixmap, item: &DisplayItem, cx: &Cx, files: &BTreeMap<String, FileData>, stack: &FontStack) {
    match item {
        DisplayItem::Path { cmds, fill, stroke } => {
            let Some(p) = path(cmds) else { return };
            if let Some(f) = fill {
                let rule = if f.rule == FillRule::EvenOdd { sk::FillRule::EvenOdd } else { sk::FillRule::Winding };
                px.fill_path(&p, &sk_paint(cx.paint(f.paint)), rule, cx.t, cx.mask);
            }
            if let Some(s) = stroke {
                let mut st = sk::Stroke { width: s.width as f32, ..Default::default() };
                st.line_cap = match s.cap { LineCap::Butt => sk::LineCap::Butt, LineCap::Round => sk::LineCap::Round, LineCap::Square => sk::LineCap::Square };
                st.line_join = match s.join { LineJoin::Miter => sk::LineJoin::Miter, LineJoin::Round => sk::LineJoin::Round, LineJoin::Bevel => sk::LineJoin::Bevel };
                if let Some(d) = s.dash.as_ref().filter(|d| !d.is_empty()) {
                    // setLineDash repeats an odd list to make it even
                    let mut v: Vec<f32> = d.iter().map(|&x| x as f32).collect();
                    if v.len() % 2 == 1 {
                        v.extend_from_within(..);
                    }
                    st.dash = sk::StrokeDash::new(v, 0.);
                }
                px.stroke_path(&p, &sk_paint(cx.paint(s.paint)), &st, cx.t, cx.mask);
            }
        }
        DisplayItem::Text(run) => {
            let font = Font::new(run.font_size, run.font_family);
            let mut sink = Builder(sk::PathBuilder::new());
            for line in &run.lines {
                let shaped = stack.shape_line(&line.text, font);
                let x = match run.align {
                    TextAlign::Left => line.x,
                    TextAlign::Center => line.x - shaped.width / 2.,
                    TextAlign::Right => line.x - shaped.width,
                };
                shaped.draw(x, line.baseline, &mut sink);
            }
            if let Some(p) = sink.0.finish() {
                px.fill_path(&p, &sk_paint(cx.paint(run.color)), sk::FillRule::Winding, cx.t, cx.mask);
            }
        }
        DisplayItem::Image(img) => {
            let [x, y, w, h] = img.dest;
            let decoded = img.file_id.as_deref().and_then(|id| files.get(id)).and_then(|f| decode_image(f.data_url.as_deref()?, w * cx.scale, h * cx.scale));
            let Some(rect) = sk::Rect::from_xywh(x as f32, y as f32, w as f32, h as f32) else { return };
            match decoded {
                Some(image) => {
                    let (iw, ih) = (image.width() as f32, image.height() as f32);
                    let it = cx.t.pre_concat(sk::Transform::from_row(rect.width() / iw, 0., 0., rect.height() / ih, rect.x(), rect.y()));
                    let pattern = sk::Pattern::new(image.as_ref(), sk::SpreadMode::Pad, sk::FilterQuality::Bilinear, cx.ed.opacity as f32, sk::Transform::identity());
                    let paint = sk::Paint { shader: pattern, anti_alias: true, ..Default::default() };
                    px.fill_rect(sk::Rect::from_xywh(0., 0., iw, ih).unwrap(), &paint, it, cx.mask);
                }
                None => {
                    let c = color(display::image_placeholder_color(cx.dark), cx.ed.opacity);
                    px.fill_rect(rect, &sk_paint(c), cx.t, cx.mask);
                }
            }
        }
    }
}

/// A PNG or SVG data URL as pixels; an SVG drawn at `w` x `h` device pixels.
fn decode_image(url: &str, w: f64, h: f64) -> Option<sk::Pixmap> {
    use base64::Engine;
    let (mime, b64) = url.strip_prefix("data:")?.split_once(";base64,")?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    match mime {
        "image/png" => sk::Pixmap::decode_png(&bytes).ok(),
        "image/svg+xml" => {
            let tree = resvg::usvg::Tree::from_data(&bytes, &resvg::usvg::Options::default(), &resvg::usvg::Resolvers::default()).ok()?;
            let (pw, ph) = ((w.ceil() as u32).max(1), (h.ceil() as u32).max(1));
            let mut px = sk::Pixmap::new(pw, ph)?;
            let size = tree.size();
            resvg::render(&tree, sk::Transform::from_scale(pw as f32 / size.width(), ph as f32 / size.height()), &mut px.as_mut());
            Some(px)
        }
        _ => None,
    }
}

struct Builder(sk::PathBuilder);

impl OutlineSink for Builder {
    fn move_to(&mut self, x: f64, y: f64) { self.0.move_to(x as f32, y as f32) }
    fn line_to(&mut self, x: f64, y: f64) { self.0.line_to(x as f32, y as f32) }
    fn quad_to(&mut self, cx: f64, cy: f64, x: f64, y: f64) { self.0.quad_to(cx as f32, cy as f32, x as f32, y as f32) }
    fn curve_to(&mut self, a: f64, b: f64, c: f64, d: f64, x: f64, y: f64) { self.0.cubic_to(a as f32, b as f32, c as f32, d as f32, x as f32, y as f32) }
    fn close(&mut self) { self.0.close() }
}

/// A picture of a whole board as PNG bytes, as upstream exports one
/// (`exportToCanvas`: the content's bounds plus the default padding, the
/// canvas color behind): `scale` device pixels per scene unit, the long edge
/// at most `max_px`. None for an empty board.
pub fn board_png(file: &board_model::file::BoardFile, stack: &FontStack, scale: f64, dark: bool, max_px: u32) -> Option<Vec<u8>> {
    use board_model::export_svg::{SvgExportOpts, prepare_export};
    let opts = SvgExportOpts { background: file.app.view_background_color.clone(), paint_background: true, dark, ..SvgExportOpts::default() };
    let prep = prepare_export(&file.elements, stack, &opts);
    if prep.list.is_empty() || !(prep.width > 0. && prep.height > 0.) { return None; }
    let scale = scale.min(max_px as f64 / prep.width.max(prep.height));
    let px = render(&prep, &file.files, stack, &RasterOpts { scale, background: Some(&file.app.view_background_color), dark });
    px.encode_png().ok()
}

/// A small clear PNG (`size` px square): the picture of an empty board.
pub fn empty_png(size: u32) -> Vec<u8> {
    sk::Pixmap::new(size.max(1), size.max(1)).and_then(|p| p.encode_png().ok()).unwrap_or_default()
}
