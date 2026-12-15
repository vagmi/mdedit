//! The board's scene as fill contours, for a painter that only fills paths
//! (gpui's `paint_path`), after quiet-md's `render.rs`: each element's
//! display list (`board_model::display`) made into closed contours in scene
//! units, once per element state and resolution, and kept.
//!
//! - Strokes are outlined here (tiny-skia's stroker: caps, joins, dashes),
//!   so a painter fills everything and panning only moves the contours.
//! - Text is filled from `FontStack` glyph outlines on each line's
//!   baseline (`fillText` with `textAlign`), rotated with its element.
//! - A frame child is cut to its frame (a rotated, rounded rectangle) and an
//!   arrow around its label (`knockout`): the contours are flattened and cut
//!   against convex polygons (`geom::clip_polygons`), as gpui clips only to
//!   axis-aligned rectangles.
//! - Images stay items; the painter places them (`geom::transform_image`
//!   when rotated, mirrored or clipped).
//!
//! An entry is rebuilt when its element's `version` / `versionNonce`
//! changes, or its container's (bound text), its frame's (the clip) or its
//! label's (an arrow's hole), and when the resolution moves to another
//! quarter octave (`bucket`). Elements outside the view are culled by their
//! padded bounds.

use crate::fonts::{FontStack, OutlineSink};
use crate::geom::{self, Pt};
use board_model::bounds::get_element_bounds;
use board_model::color::Rgba;
use board_model::display::{self, DisplayItem, ElementDisplay, FillRule, LineCap, LineJoin, Paint, RenderOpts};
use board_model::scene::Scene;
use board_model::shape::PathCmd;
use board_model::text_measure::{Font, Measure};
use board_model::types::{Element, ElementType, TextAlign};
use rustc_hash::FxHashMap;
use std::rc::Rc;
use tiny_skia_path as sk;

/// A contour segment, scene units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Move([f32; 2]),
    Line([f32; 2]),
    Quad([f32; 2], [f32; 2]),
    Cubic([f32; 2], [f32; 2], [f32; 2]),
    Close,
}

/// Closed contours filled with one paint.
#[derive(Clone, Debug)]
pub struct FillShape {
    pub segs: Vec<Seg>,
    pub even_odd: bool,
    pub paint: Paint,
}

/// What an element paints, in order.
#[derive(Clone, Debug)]
pub enum Piece {
    Fill(FillShape),
    /// The display's item at this index is an image.
    Image(usize),
}

/// One element, ready to paint.
#[derive(Debug)]
pub struct ElementPicture {
    pub display: Rc<ElementDisplay>,
    pub pieces: Vec<Piece>,
    /// Scene AABB, padded for strokes.
    pub bounds: [f64; 4],
    /// The frame clip as a convex scene polygon.
    pub clip: Option<Vec<Pt>>,
}

struct Entry {
    key: (i64, i64, i64),
    /// None: the element paints nothing.
    display: Option<Rc<ElementDisplay>>,
    bounds: [f64; 4],
    clip: Option<Vec<Pt>>,
    /// The contours, and the bucket they were made at.
    built: Option<(f32, Rc<ElementPicture>)>,
}

/// Scene → screen: `screen = origin + scene * zoom` (canvas px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub zoom: f64,
    pub origin: [f64; 2],
}

impl View {
    pub fn to_screen(&self, p: [f64; 2]) -> [f64; 2] { [self.origin[0] + p[0] * self.zoom, self.origin[1] + p[1] * self.zoom] }
    pub fn to_scene(&self, p: [f64; 2]) -> [f64; 2] { [(p[0] - self.origin[0]) / self.zoom, (p[1] - self.origin[1]) / self.zoom] }
    /// From the app state's viewport: upstream's `(scene + scroll) * zoom`.
    pub fn of(v: board_model::viewport::Viewport) -> View { View { zoom: v.zoom, origin: [v.scroll_x * v.zoom, v.scroll_y * v.zoom] } }
}

/// The quarter octave at or below `res`.
pub fn bucket(res: f64) -> f32 { 2f32.powf(((res.max(1e-3) as f32).log2() * 4.).floor() / 4.) }

/// Keeps every element's contours.
#[derive(Default)]
pub struct Picture {
    cache: FxHashMap<String, Entry>,
    /// Leave frame names out (the view draws them screen-size).
    pub screen_frame_names: bool,
}

impl Picture {
    pub fn new() -> Picture { Picture { cache: FxHashMap::default(), screen_frame_names: true } }

    /// Forgets everything (a font arrived: text changes).
    pub fn clear(&mut self) { self.cache.clear(); }

    /// The elements that show inside `visible` (scene `[x1, y1, x2, y2]`), in
    /// paint order, with their fades (`faded`; 0 leaves one out). `res` is
    /// device px per scene unit (zoom times the window's scale).
    pub fn visible(&mut self, scene: &Scene, m: &dyn Measure, fonts: &FontStack, faded: &FxHashMap<String, f32>, visible: [f64; 4], res: f64) -> Vec<(Rc<ElementPicture>, f32)> {
        let b = bucket(res);
        let opts = RenderOpts { frame_name: !self.screen_frame_names, ..RenderOpts::default() };
        let els = scene.elements_including_deleted();
        if self.cache.len() > els.len() * 2 + 64 {
            self.cache.retain(|id, _| scene.get_element(id).is_some_and(|e| !e.is_deleted));
        }
        let inside = |r: &[f64; 4]| !(r[2] < visible[0] || r[0] > visible[2] || r[3] < visible[1] || r[1] > visible[3]);
        let mut out = vec![];
        for e in display::renderable_elements(els, scene) {
            let fade = faded.get(&e.id).copied().unwrap_or(1.);
            if fade <= 0. { continue; }
            let key = cache_key(e, scene);
            let entry = match self.cache.get_mut(&e.id) {
                Some(en) if en.key == key => en,
                _ => {
                    // a bad file's element at NaN / inf paints nothing
                    let d = e.drawable().then(|| display::element_display(e, scene, m, &opts)).flatten();
                    let bounds = d.as_ref().map_or([0.; 4], |d| padded_bounds(e, scene, d));
                    let clip = d.as_ref().and_then(|d| d.clip.as_ref()).map(geom::clip_polygon);
                    self.cache.insert(e.id.clone(), Entry { key, display: d.map(Rc::new), bounds, clip, built: None });
                    self.cache.get_mut(&e.id).expect("inserted")
                }
            };
            let Some(d) = entry.display.clone() else { continue };
            if !inside(&entry.bounds) { continue; }
            if entry.built.as_ref().is_none_or(|(at, _)| *at != b) {
                let pieces = build_pieces(&d, entry.clip.as_deref(), fonts, b as f64);
                entry.built = Some((b, Rc::new(ElementPicture { display: d, pieces, bounds: entry.bounds, clip: entry.clip.clone() })));
            }
            out.push((entry.built.as_ref().expect("built").1.clone(), fade));
        }
        out
    }
}

/// What an entry follows: the element, its container (bound text), its frame
/// (the clip) and an arrow's label (the hole).
fn cache_key(e: &Element, scene: &Scene) -> (i64, i64, i64) {
    let ver = |id: Option<&str>| id.and_then(|c| scene.get_element(c)).map_or(0, |c| c.version ^ (c.version_nonce << 20));
    (e.version, e.version_nonce, ver(e.container_id()) ^ ver(e.frame_id.as_deref()).rotate_left(29) ^ ver(e.bound_text_id().filter(|_| e.is_arrow())).rotate_left(13))
}

fn padded_bounds(e: &Element, scene: &Scene, d: &ElementDisplay) -> [f64; 4] {
    let mut b = get_element_bounds(e, scene, false);
    let pad = e.stroke_width * 2. + 4.;
    b = [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad];
    if e.is_frame_like() { b[1] -= 40.; b[2] = b[2].max(b[0] + 400.); }
    // arrow labels sit where the arrow puts them; text glyphs may overhang
    if e.is_text() {
        let o = d.origin;
        let p = e.width.max(e.height) * 0.25 + pad;
        b = [b[0].min(o[0] - p), b[1].min(o[1] - p), b[2].max(o[0] + e.width + p), b[3].max(o[1] + e.height + p)];
    }
    b
}

/// A paint's color: the dark theme's filter on element colors, the canvas
/// color for `CanvasBackground`, the theme's neutrals; times the opacity.
pub fn resolve(p: Paint, ty: ElementType, dark: bool, canvas: Rgba) -> Rgba {
    match p {
        Paint::Color(c) => display::theme_color(c, ty, dark),
        Paint::CanvasBackground => canvas,
        Paint::Neutral(n) if !dark => n.light(),
        Paint::Neutral(n) => match n {
            display::Neutral::Surface => Rgba::rgb(0x26, 0x26, 0x26),
            display::Neutral::Border => Rgba::rgb(0x40, 0x40, 0x40),
            display::Neutral::Text => Rgba::rgb(0xfa, 0xfa, 0xfa),
            display::Neutral::Muted => Rgba::rgb(0xa3, 0xa3, 0xa3),
        },
    }
}

fn sk_path(d: &ElementDisplay, cmds: &[PathCmd]) -> Option<sk::Path> {
    let q = |p: [f64; 2]| { let s = d.to_scene(p); (s[0] as f32, s[1] as f32) };
    let mut pb = sk::PathBuilder::new();
    for c in cmds {
        match *c {
            PathCmd::MoveTo(p) => { let p = q(p); pb.move_to(p.0, p.1) }
            PathCmd::LineTo(p) => { let p = q(p); pb.line_to(p.0, p.1) }
            PathCmd::QuadTo(a, p) => { let (a, p) = (q(a), q(p)); pb.quad_to(a.0, a.1, p.0, p.1) }
            PathCmd::CubicTo(a, b, p) => { let (a, b, p) = (q(a), q(b), q(p)); pb.cubic_to(a.0, a.1, b.0, b.1, p.0, p.1) }
            PathCmd::Close => pb.close(),
        }
    }
    pb.finish()
}

fn segs_of(p: &sk::Path) -> Vec<Seg> {
    let f = |p: sk::Point| [p.x, p.y];
    p.segments().map(|s| match s {
        sk::PathSegment::MoveTo(a) => Seg::Move(f(a)),
        sk::PathSegment::LineTo(a) => Seg::Line(f(a)),
        sk::PathSegment::QuadTo(c, a) => Seg::Quad(f(c), f(a)),
        sk::PathSegment::CubicTo(c1, c2, a) => Seg::Cubic(f(c1), f(c2), f(a)),
        sk::PathSegment::Close => Seg::Close,
    }).collect()
}

/// Contours flattened to polygons, to within `tol` scene units.
pub fn flatten(segs: &[Seg], tol: f32) -> Vec<Vec<[f32; 2]>> {
    let mut out: Vec<Vec<[f32; 2]>> = vec![];
    let mut cur: Vec<[f32; 2]> = vec![];
    let mut at = [0f32; 2];
    let steps = |len: f32| ((len / tol).sqrt().ceil() as usize).clamp(1, 256);
    let d = |a: [f32; 2], b: [f32; 2]| ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    for s in segs {
        match *s {
            Seg::Move(p) => { if cur.len() > 2 { out.push(std::mem::take(&mut cur)); } cur.clear(); cur.push(p); at = p; }
            Seg::Line(p) => { cur.push(p); at = p; }
            Seg::Quad(c, p) => {
                let n = steps(d(at, c) + d(c, p));
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let u = 1. - t;
                    cur.push([u * u * at[0] + 2. * u * t * c[0] + t * t * p[0], u * u * at[1] + 2. * u * t * c[1] + t * t * p[1]]);
                }
                at = p;
            }
            Seg::Cubic(c1, c2, p) => {
                let n = steps(d(at, c1) + d(c1, c2) + d(c2, p));
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let u = 1. - t;
                    let (a, b, c, e) = (u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t);
                    cur.push([a * at[0] + b * c1[0] + c * c2[0] + e * p[0], a * at[1] + b * c1[1] + c * c2[1] + e * p[1]]);
                }
                at = p;
            }
            Seg::Close => { if cur.len() > 2 { out.push(std::mem::take(&mut cur)); } cur.clear(); }
        }
    }
    if cur.len() > 2 { out.push(cur); }
    out
}

fn polys_to_segs(polys: Vec<Vec<[f32; 2]>>) -> Vec<Seg> {
    let mut out = Vec::with_capacity(polys.iter().map(|p| p.len() + 1).sum());
    for p in polys {
        let mut it = p.into_iter();
        let Some(first) = it.next() else { continue };
        out.push(Seg::Move(first));
        out.extend(it.map(Seg::Line));
        out.push(Seg::Close);
    }
    out
}

struct Sink<'a> { d: &'a ElementDisplay, segs: Vec<Seg> }
impl Sink<'_> {
    fn p(&self, x: f64, y: f64) -> [f32; 2] { let s = self.d.to_scene([x, y]); [s[0] as f32, s[1] as f32] }
}
impl OutlineSink for Sink<'_> {
    fn move_to(&mut self, x: f64, y: f64) { let p = self.p(x, y); self.segs.push(Seg::Move(p)) }
    fn line_to(&mut self, x: f64, y: f64) { let p = self.p(x, y); self.segs.push(Seg::Line(p)) }
    fn quad_to(&mut self, cx: f64, cy: f64, x: f64, y: f64) { let (c, p) = (self.p(cx, cy), self.p(x, y)); self.segs.push(Seg::Quad(c, p)) }
    fn curve_to(&mut self, a: f64, b: f64, c: f64, d: f64, x: f64, y: f64) { let (c1, c2, p) = (self.p(a, b), self.p(c, d), self.p(x, y)); self.segs.push(Seg::Cubic(c1, c2, p)) }
    fn close(&mut self) { self.segs.push(Seg::Close) }
}

/// The text run's glyphs as contours (scene units).
pub fn text_segs(d: &ElementDisplay, run: &display::TextRun, fonts: &FontStack) -> Vec<Seg> {
    let font = Font::new(run.font_size, run.font_family);
    let mut sink = Sink { d, segs: vec![] };
    for line in &run.lines {
        if line.text.is_empty() { continue; }
        let shaped = fonts.shape_line(&line.text, font);
        let x = match run.align {
            TextAlign::Left if run.rtl => line.x - shaped.width,
            TextAlign::Left => line.x,
            TextAlign::Center => line.x - shaped.width / 2.,
            TextAlign::Right => line.x - shaped.width,
        };
        shaped.draw(x, line.baseline, &mut sink);
    }
    sink.segs
}

/// `d`'s items as fills at `res` device px per scene unit, cut to the
/// frame clip and around the label hole.
fn build_pieces(d: &ElementDisplay, clip: Option<&[Pt]>, fonts: &FontStack, res: f64) -> Vec<Piece> {
    let res32 = res as f32;
    let keep = clip.map(|k| geom::to_f32(k, 1.));
    let hole = d.knockout.map(|k| geom::to_f32(&geom::local_quad(d, k), 1.));
    let finish = |segs: Vec<Seg>| -> Vec<Seg> {
        if keep.is_none() && hole.is_none() { return segs; }
        let polys = flatten(&segs, 0.2 / res32);
        polys_to_segs(geom::clip_polygons(polys, keep.as_deref(), hole.as_deref()))
    };
    let mut out = vec![];
    for (i, it) in d.items.iter().enumerate() {
        match it {
            DisplayItem::Path { cmds, fill, stroke } => {
                let Some(path) = sk_path(d, cmds) else { continue };
                if let Some(f) = fill {
                    let segs = finish(segs_of(&path));
                    if !segs.is_empty() { out.push(Piece::Fill(FillShape { segs, even_odd: f.rule == FillRule::EvenOdd, paint: f.paint })); }
                }
                if let Some(s) = stroke {
                    let dashed = s.dash.as_ref().filter(|v| !v.is_empty()).and_then(|v| {
                        // setLineDash repeats an odd list to make it even
                        let mut v: Vec<f32> = v.iter().map(|&x| x as f32).collect();
                        if v.len() % 2 == 1 { v.extend_from_within(..); }
                        sk::StrokeDash::new(v, 0.).and_then(|dash| path.dash(&dash, res32))
                    });
                    let st = sk::Stroke {
                        width: s.width.max(0.01) as f32,
                        miter_limit: 10.,
                        line_cap: match s.cap { LineCap::Butt => sk::LineCap::Butt, LineCap::Round => sk::LineCap::Round, LineCap::Square => sk::LineCap::Square },
                        line_join: match s.join { LineJoin::Miter => sk::LineJoin::Miter, LineJoin::Round => sk::LineJoin::Round, LineJoin::Bevel => sk::LineJoin::Bevel },
                        dash: None,
                    };
                    let Some(outline) = dashed.as_ref().unwrap_or(&path).stroke(&st, res32) else { continue };
                    let segs = finish(segs_of(&outline));
                    if !segs.is_empty() { out.push(Piece::Fill(FillShape { segs, even_odd: false, paint: s.paint })); }
                }
            }
            DisplayItem::Text(run) => {
                let segs = finish(text_segs(d, run, fonts));
                if !segs.is_empty() { out.push(Piece::Fill(FillShape { segs, even_odd: false, paint: run.color })); }
            }
            DisplayItem::Image(_) => out.push(Piece::Image(i)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use board_model::file::BoardFile;

    #[test]
    fn rectangles_become_fills_and_cull() {
        let json = r##"{"type":"excalidraw","version":2,"elements":[
            {"id":"r","type":"rectangle","x":10,"y":10,"width":100,"height":50,"angle":0,"strokeColor":"#1e1e1e","backgroundColor":"#ffc9c9","fillStyle":"solid","strokeWidth":2,"strokeStyle":"dashed","roughness":1,"opacity":100,"seed":1,"version":1,"versionNonce":1,"isDeleted":false,"groupIds":[],"frameId":null,"roundness":null,"boundElements":null,"updated":1,"link":null,"locked":false,"index":"a0"},
            {"id":"t","type":"text","x":300,"y":10,"width":40,"height":25,"angle":0.5,"strokeColor":"#1e1e1e","backgroundColor":"transparent","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":1,"opacity":100,"seed":2,"version":1,"versionNonce":1,"isDeleted":false,"groupIds":[],"frameId":null,"roundness":null,"boundElements":null,"updated":1,"link":null,"locked":false,"text":"Hi","fontSize":20,"fontFamily":5,"textAlign":"left","verticalAlign":"top","containerId":null,"originalText":"Hi","autoResize":true,"lineHeight":1.25,"index":"a1"}
        ],"appState":{},"files":{}}"##;
        let file = BoardFile::from_file(json).unwrap();
        let scene = Scene::new(file.elements);
        let fonts = FontStack::new();
        let mut p = Picture::new();
        let all = p.visible(&scene, &fonts, &fonts, &FxHashMap::default(), [-1e4, -1e4, 1e4, 1e4], 2.);
        assert_eq!(all.len(), 2);
        // fill, then the dashed outline's pieces
        assert!(all[0].0.pieces.len() >= 2);
        assert!(matches!(&all[1].0.pieces[0], Piece::Fill(f) if !f.segs.is_empty()));
        let left = p.visible(&scene, &fonts, &fonts, &FxHashMap::default(), [-50., -50., 200., 200.], 2.);
        assert_eq!(left.len(), 1);
    }

    #[test]
    fn flatten_closes_contours() {
        let segs = vec![Seg::Move([0., 0.]), Seg::Quad([10., 0.], [10., 10.]), Seg::Line([0., 10.]), Seg::Close];
        let p = flatten(&segs, 0.1);
        assert_eq!(p.len(), 1);
        assert!(p[0].len() > 4);
    }
}
