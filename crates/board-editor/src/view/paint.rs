//! Painting the board with gpui: the canvas color, the grid
//! (`renderGrid`), the scene's contours (`picture`) replayed under the view
//! as filled paths, images, and the overlay (`overlay`).
//!
//! Images: an upright, unmirrored image at full opacity and inside its clip
//! is drawn by gpui (`paint_image`, the crop as the image's bounds under a
//! content mask); otherwise it's resampled on the CPU (`geom::transform_image`)
//! at the screen's resolution, its opacity baked in, and cached per element.
//! An SVG picture is rasterized by resvg and, in the dark theme, put through
//! `DARK_THEME_FILTER` (`invert(93%) hue-rotate(180deg)`) as upstream's
//! canvas filter does; a picture that doesn't decode is its placeholder box.

use crate::fonts::FontStack;
use crate::geom::{self, Src};
use crate::overlay::{Color, Overlay, Prim};
use crate::picture::{self, ElementPicture, FillShape, Piece, Seg, View};
use board_model::color::{Rgba as BRgba, apply_dark_mode_filter};
use board_model::display::{self, DisplayItem, ImageItem};
use board_model::grid::{BOLD, REGULAR, grid_lines};
use board_model::shape::PathCmd;
use board_model::types::FileData;
use gpui_kit::*;
use rustc_hash::FxHashMap;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

pub fn hsla(c: BRgba, alpha: f32) -> Hsla {
    let mut h: Hsla = gpui_kit::Rgba { r: c.r as f32 / 255., g: c.g as f32 / 255., b: c.b as f32 / 255., a: c.a as f32 / 255. }.into();
    h.a *= alpha;
    h
}

fn color(c: Color) -> Hsla { hsla(c.rgb, c.alpha) }

/// Replays contours under `map` (scene → window px) as one filled path.
pub fn fill_segs(window: &mut Window, segs: &[Seg], even_odd: bool, map: impl Fn([f32; 2]) -> Point<Pixels>, c: Hsla) {
    if segs.is_empty() || c.a <= 0. { return; }
    let rule = if even_odd { FillRule::EvenOdd } else { FillRule::NonZero };
    let mut pb = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions { fill_rule: rule }));
    for s in segs {
        match *s {
            Seg::Move(p) => pb.move_to(map(p)),
            Seg::Line(p) => pb.line_to(map(p)),
            Seg::Quad(a, p) => pb.curve_to(map(p), map(a)),
            Seg::Cubic(a, b, p) => pb.cubic_bezier_to(map(p), map(a), map(b)),
            Seg::Close => pb.close(),
        }
    }
    if let Ok(path) = pb.build() { window.paint_path(path, c); }
}

/// Where the board is on the window.
#[derive(Clone, Copy)]
pub struct Frame {
    /// The canvas's top-left on the window.
    pub at: Point<Pixels>,
    pub view: View,
    pub dark: bool,
    pub canvas: BRgba,
}

impl Frame {
    pub fn screen(&self, p: [f64; 2]) -> Point<Pixels> { let s = self.view.to_screen(p); point(self.at.x + px(s[0] as f32), self.at.y + px(s[1] as f32)) }
    fn canvas_px(&self, p: [f64; 2]) -> Point<Pixels> { point(self.at.x + px(p[0] as f32), self.at.y + px(p[1] as f32)) }
    fn rect(&self, r: [f64; 4]) -> Bounds<Pixels> { Bounds::from_corners(self.screen([r[0], r[1]]), self.screen([r[2], r[3]])) }
}

/// The grid's lines (`strokeGrid`): bold ones solid, the others dashed.
pub fn paint_grid(window: &mut Window, f: &Frame, size: [f64; 2], grid: (f64, f64), scale: f64) {
    let v = f.view;
    let lines = grid_lines(grid.0, grid.1, v.origin[0] / v.zoom, v.origin[1] / v.zoom, v.zoom, size[0], size[1], scale);
    for bold in [true, false] {
        let c = if bold { BOLD } else { REGULAR };
        let c = hsla(if f.dark { apply_dark_mode_filter(c) } else { c }, 1.);
        for l in lines.iter().filter(|l| l.bold == bold) {
            let (a, b) = if l.vertical { ([l.pos, l.start], [l.pos, l.end]) } else { ([l.start, l.pos], [l.end, l.pos]) };
            let mut pb = PathBuilder::stroke(px(l.width as f32));
            if let Some([d, g]) = l.dash { pb = pb.dash_array(&[px(d as f32), px(g as f32)]); }
            pb.move_to(f.canvas_px(a));
            pb.line_to(f.canvas_px(b));
            if let Ok(p) = pb.build() { window.paint_path(p, c); }
        }
    }
}

/// Decoded pictures, by file id, and the resampled images, by element.
#[derive(Default)]
pub struct Images {
    sources: FxHashMap<(String, bool), Option<Rc<(Src, Arc<RenderImage>)>>>,
    /// Element id → (its display, resolution, fade) and what was made.
    made: FxHashMap<String, (usize, u64, Option<(Arc<RenderImage>, [f64; 4])>)>,
    trash: Vec<Arc<RenderImage>>,
}

impl Images {
    pub fn clear(&mut self) {
        for (_, s) in self.sources.drain() { if let Some(s) = s { self.trash.push(s.1.clone()); } }
        for (_, (_, _, m)) in self.made.drain() { if let Some((i, _)) = m { self.trash.push(i); } }
    }

    fn source(&mut self, fd: &FileData, dark: bool) -> Option<Rc<(Src, Arc<RenderImage>)>> {
        self.sources.entry((fd.id.clone(), dark)).or_insert_with(|| decode(fd, dark).map(|s| {
            let mut bgra = s.px.clone();
            for p in bgra.as_chunks_mut::<4>().0 { p.swap(0, 2); }
            let img = image::RgbaImage::from_raw(s.w, s.h, bgra).expect("size");
            let ri = Arc::new(RenderImage::new(vec![image::Frame::new(img)]));
            Rc::new((s, ri))
        })).clone()
    }

    /// Frees what was replaced (from the atlas).
    pub fn sweep(&mut self, window: &mut Window) { for im in self.trash.drain(..) { let _ = window.drop_image(im); } }
}

/// The system fonts, loaded the first time an SVG has text.
static SVG_FONTS: std::sync::LazyLock<resvg::usvg::FontdbResolver> = std::sync::LazyLock::new(resvg::usvg::FontdbResolver::system);

/// An SVG parsed, its text drawn with the system's fonts (as a browser would).
pub fn svg_tree(bytes: &[u8]) -> Option<resvg::usvg::Tree> {
    let resolvers = resvg::usvg::Resolvers { font: &*SVG_FONTS, ..Default::default() };
    resvg::usvg::Tree::from_data(bytes, &resvg::usvg::Options::default(), &resolvers).ok()
}

/// A data URL's picture as straight RGBA; SVG rasterized (at most 2048 on
/// the long edge) and, dark, through the theme filter.
fn decode(fd: &FileData, dark: bool) -> Option<Src> {
    let (bytes, ext) = board_model::file::data_url_bytes(fd.data_url.as_deref()?)?;
    let svg = ext == "svg";
    if svg {
        let tree = svg_tree(&bytes)?;
        let s = tree.size();
        let k = (2048. / s.width().max(s.height())).min(4.);
        let (w, h) = (((s.width() * k).ceil() as u32).max(1), ((s.height() * k).ceil() as u32).max(1));
        let mut pm = resvg::tiny_skia::Pixmap::new(w, h)?;
        resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(w as f32 / s.width(), h as f32 / s.height()), &mut pm.as_mut());
        // premultiplied → straight
        let mut px = pm.take();
        for p in px.as_chunks_mut::<4>().0 {
            let a = p[3] as f32 / 255.;
            if a > 0. { for c in &mut p[..3] { *c = (*c as f32 / a).round().min(255.) as u8; } }
            if dark {
                let c = apply_dark_mode_filter(BRgba { r: p[0], g: p[1], b: p[2], a: 255 });
                (p[0], p[1], p[2]) = (c.r, c.g, c.b);
            }
        }
        return Some(Src { w, h, px });
    }
    let im = image::load_from_memory(&bytes).ok()?;
    let im = if im.width().max(im.height()) > 4096 { im.thumbnail(4096, 4096) } else { im };
    let rgba = im.into_rgba8();
    Some(Src { w: rgba.width(), h: rgba.height(), px: rgba.into_raw() })
}

fn upright(angle: f64) -> bool { let a = angle.rem_euclid(std::f64::consts::TAU); a.min(std::f64::consts::TAU - a) < 1e-6 }

/// Whether gpui can draw it: upright, unmirrored, opaque, inside its clip.
fn plain_image(img: &ImageItem, pic: &ElementPicture, alpha: f32) -> bool {
    let d = &pic.display;
    let inside = d.clip.as_ref().is_none_or(|k| {
        let r = geom::aabb(&geom::local_quad(d, img.dest));
        let i = k.radius;
        k.angle.abs() < 1e-9 && r[0] >= k.rect[0] + i && r[1] >= k.rect[1] + i && r[2] <= k.rect[0] + k.rect[2] - i && r[3] <= k.rect[1] + k.rect[3] - i
    });
    upright(d.angle) && img.flip == [1., 1.] && inside && alpha >= 0.999
}

#[allow(clippy::too_many_arguments)]
fn paint_image(window: &mut Window, f: &Frame, pic: &ElementPicture, i: usize, alpha: f32, files: &BTreeMap<String, FileData>, images: &mut Images, scale: f64) {
    let d = &pic.display;
    let Some(DisplayItem::Image(img)) = d.items.get(i) else { return };
    let src = img.file_id.as_deref().and_then(|id| files.get(id)).and_then(|fd| images.source(fd, f.dark && fd.mime_type.contains("svg")));
    let placeholder = |window: &mut Window| {
        let q = geom::local_quad(d, img.dest);
        let mut pb = PathBuilder::fill();
        for (k, p) in q.iter().enumerate() { let s = f.screen(*p); if k == 0 { pb.move_to(s) } else { pb.line_to(s) } }
        pb.close();
        if let Ok(p) = pb.build() { window.paint_path(p, hsla(display::image_placeholder_color(f.dark), alpha)); }
    };
    let Some(src) = src else { placeholder(window); return };
    let [x, y, w, h] = img.dest;
    let o = d.origin;
    if plain_image(img, pic, alpha) {
        let dest = f.rect([o[0] + x, o[1] + y, o[0] + x + w, o[1] + y + h]);
        // the whole image, placed so the crop lands on `dest`
        let full = match (img.crop, img.natural_size) {
            (Some(c), Some([nw, nh])) if c[2] > 0. && c[3] > 0. => {
                let (sx, sy) = (w / c[2], h / c[3]);
                let (fx, fy) = (o[0] + x - c[0] * sx, o[1] + y - c[1] * sy);
                f.rect([fx, fy, fx + nw * sx, fy + nh * sy])
            }
            _ => dest,
        };
        let r = px((img.corner_radius * f.view.zoom) as f32);
        window.with_content_mask(Some(ContentMask { bounds: dest }), |window| {
            let _ = window.paint_image(dest, full, Corners::all(r), src.1.clone(), 0, false);
        });
        return;
    }
    // resampled: the screen's resolution at the zoom octave above
    let full_w = match (img.crop, img.natural_size) { (Some(cr), Some([nw, _])) if cr[2] > 0. => nw * w / cr[2], _ => w };
    let natural = src.0.w as f64 / full_w.max(1e-6);
    let screen = 2f64.powf((f.view.zoom * scale).max(1e-3).log2().ceil());
    let mut res = natural.min(screen);
    let long = w.max(h) * 1.5 * res;
    if long > 4096. { res *= 4096. / long; }
    let key = (res.to_bits() ^ (alpha.to_bits() as u64).rotate_left(32)) ^ (f.dark as u64);
    let ptr = Rc::as_ptr(&pic.display) as usize;
    let entry = images.made.get(&d.id);
    if entry.is_none_or(|(p, k, _)| *p != ptr || *k != key) {
        let made = geom::transform_image(&src.0, img, d, pic.clip.as_deref(), res).map(|(w, h, mut px, r)| {
            if alpha < 0.999 { for p in px.as_chunks_mut::<4>().0 { p[3] = (p[3] as f32 * alpha).round() as u8; } }
            let buf = image::RgbaImage::from_raw(w, h, px).expect("size");
            (Arc::new(RenderImage::new(vec![image::Frame::new(buf)])), r)
        });
        if let Some((_, _, Some((old, _)))) = images.made.insert(d.id.clone(), (ptr, key, made)) { images.trash.push(old); }
    }
    if let Some((_, _, Some((im, r)))) = images.made.get(&d.id) {
        let at = f.rect(*r);
        let _ = window.paint_image(at, at, Corners::default(), im.clone(), 0, false);
    }
}

/// The scene's visible elements, in order.
#[allow(clippy::too_many_arguments)]
pub fn paint_scene(window: &mut Window, f: &Frame, shown: &[(Rc<ElementPicture>, f32)], files: &BTreeMap<String, FileData>, images: &mut Images, scale: f64) {
    let (z, ox, oy) = (f.view.zoom as f32, f32::from(f.at.x) + f.view.origin[0] as f32, f32::from(f.at.y) + f.view.origin[1] as f32);
    let map = |p: [f32; 2]| point(px(ox + p[0] * z), px(oy + p[1] * z));
    for (pic, fade) in shown {
        let d = &pic.display;
        let alpha = d.opacity as f32 * fade;
        for piece in &pic.pieces {
            match piece {
                Piece::Fill(FillShape { segs, even_odd, paint }) => {
                    let c = picture::resolve(*paint, d.ty, f.dark, f.canvas);
                    fill_segs(window, segs, *even_odd, map, hsla(c, alpha));
                }
                Piece::Image(i) => paint_image(window, f, pic, *i, alpha, files, images, scale),
            }
        }
    }
}

fn poly_path(pts: &[[f64; 2]], closed: bool, mut pb: PathBuilder, f: &Frame) -> Option<Path> {
    let (first, rest) = pts.split_first()?;
    pb.move_to(f.canvas_px(*first));
    for p in rest { pb.line_to(f.canvas_px(*p)); }
    if closed { pb.close(); }
    pb.build().ok()
}

/// One line of screen-size text from its top-left (a frame's name).
pub fn label_segs(fonts: &FontStack, text: &str, family: u32, size: f64, at: [f64; 2]) -> Vec<Seg> {
    let run = display::text_run(text, 0., family, size, board_model::consts::FrameStyle::NAME_LINE_HEIGHT, board_model::types::TextAlign::Left, display::Paint::CanvasBackground);
    let d = board_model::display::ElementDisplay { id: String::new(), ty: board_model::types::ElementType::Text, origin: at, angle: 0., center: [0., 0.], opacity: 1., clip: None, knockout: None, link: None, items: vec![] };
    picture::text_segs(&d, &run, fonts)
}

pub fn paint_overlay(window: &mut Window, f: &Frame, o: &Overlay, fonts: &FontStack) {
    let circle = |c: [f64; 2], r: f64| -> Vec<[f64; 2]> { (0..32).map(|i| { let a = i as f64 / 32. * std::f64::consts::TAU; [c[0] + r * a.cos(), c[1] + r * a.sin()] }).collect() };
    let stroke = |window: &mut Window, pts: &[[f64; 2]], closed: bool, s: &crate::overlay::StrokeStyle| {
        let mut pb = PathBuilder::stroke(px(s.width));
        if let Some([d, g]) = s.dash { pb = pb.dash_array(&[px(d), px(g)]); }
        if let Some(p) = poly_path(pts, closed, pb, f) { window.paint_path(p, color(s.color)); }
    };
    for p in &o.prims {
        match p {
            Prim::Poly { pts, closed, stroke: st, fill } => {
                if pts.len() < 2 { continue; }
                if let Some(c) = fill && let Some(path) = poly_path(pts, true, PathBuilder::fill(), f) { window.paint_path(path, color(*c)); }
                if let Some(s) = st { stroke(window, pts, *closed, s); }
            }
            Prim::Circle { c, r, fill, stroke: st } => {
                let pts = circle(*c, *r);
                if let Some(col) = fill && let Some(path) = poly_path(&pts, true, PathBuilder::fill(), f) { window.paint_path(path, color(*col)); }
                if let Some(s) = st { stroke(window, &pts, true, s); }
            }
            Prim::Fill { cmds, color: c } => {
                let q = |p: [f64; 2]| f.canvas_px(p);
                let mut pb = PathBuilder::fill();
                for cmd in cmds {
                    match *cmd {
                        PathCmd::MoveTo(a) => pb.move_to(q(a)),
                        PathCmd::LineTo(a) => pb.line_to(q(a)),
                        PathCmd::QuadTo(c1, a) => pb.curve_to(q(a), q(c1)),
                        PathCmd::CubicTo(c1, c2, a) => pb.cubic_bezier_to(q(a), q(c1), q(c2)),
                        PathCmd::Close => pb.close(),
                    }
                }
                if let Ok(path) = pb.build() { window.paint_path(path, color(*c)); }
            }
            Prim::Label { text, at, size, family, color: c } => {
                let segs = label_segs(fonts, text, *family, *size, *at);
                let (ox, oy) = (f32::from(f.at.x), f32::from(f.at.y));
                fill_segs(window, &segs, false, |p| point(px(ox + p[0]), px(oy + p[1])), color(*c));
            }
        }
    }
}
