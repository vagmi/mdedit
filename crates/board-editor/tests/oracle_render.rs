//! The display list painted by the test raster backend against upstream's
//! `exportToCanvas` in node-canvas (tools/excalidraw-oracle gen/render.mjs),
//! per corpus scene, theme and scale.

mod common;

use board_editor::fonts::{FontFile, FontProvider, FontStack};
use board_model::bounds::get_element_bounds;
use board_model::consts::font_family as ff;
use board_model::export_svg::{PreparedExport, SvgExportOpts, export_to_svg, prepare_export};
use board_model::file::BoardFile;
use board_model::display::{self, DisplayItem, Paint};
use board_model::text_measure::Font;
use board_model::types::{ElementType, TextAlign};
use common::raster::{RasterOpts, render};
use std::path::{Path, PathBuf};
use tiny_skia as sk;

fn fixtures() -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures") }
fn corpus() -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("../board-model/tests/fixtures/corpus") }
fn out_dir() -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/oracle-render") }

/// The goldens were made on macOS, where node-canvas draws upstream's
/// Helvetica text (frame names, sticky dates, embed placeholders) with the
/// system's Helvetica: the same file stands in here. Elsewhere that text is
/// left out of the comparison.
const HELVETICA: &str = "/System/Library/Fonts/Helvetica.ttc";

struct System;
impl FontProvider for System {
    fn font(&self, family: u32) -> Option<FontFile> {
        (family == ff::HELVETICA).then(|| Some(FontFile { data: std::fs::read(HELVETICA).ok()?.into(), index: 0 })).flatten()
    }
}

/// Elements drawn differently on purpose, left out by their bounds: embeds
/// upstream would load are cards (display.rs module notes).
const KNOWN: &[(&str, &str)] = &[("excalidraw-com", "yt"), ("excalidraw-com", "frame-1")];

/// Whether an element draws Helvetica text.
fn uses_helvetica(e: &board_model::types::Element) -> bool {
    e.is_frame_like() || e.is_iframe_like() || e.ty() == board_model::types::ElementType::StickyNote
}

/// The elements left out.
fn excluded(scene: &str, prep: &PreparedExport) -> Vec<String> {
    let have_helvetica = std::path::Path::new(HELVETICA).exists();
    prep.live.iter().filter(|e| KNOWN.contains(&(scene, e.id.as_str())) || !have_helvetica && uses_helvetica(e)).map(|e| e.id.clone()).collect()
}

/// Unpremultiplied RGBA of a pixel.
fn rgba(p: sk::PremultipliedColorU8) -> [u8; 4] { let c = p.demultiply(); [c.red(), c.green(), c.blue(), c.alpha()] }

/// Shapes: of the pixels either image inks in an element's box (differ
/// from the background by more than `TOL`), the share where the two differ by
/// more than `TOL`: antialiasing differs between cairo and tiny-skia at
/// edges, so up to `MAX_SHAPE`. Pixels in a text run's box count for the
/// run instead.
///
/// Text: node-canvas places Pango's glyphs a fraction of a pixel from where
/// the canvas spec (and a browser) puts them: `textAlign = "right"` puts the
/// ink 0.95px left of `x - measureText(text).width` (a sticky note's date),
/// `"center"` half that, and the baseline moves by up to half a pixel. Thin
/// strokes then differ along an edge everywhere and a pixel share can't tell
/// that from a misplaced run. A run is compared by its ink
/// instead: the centroids (pixels weighted by how close they are to the
/// text's color, from the background under the run) at most
/// `MAX_TEXT_SHIFT` px apart at scale 1, the amounts within `MAX_TEXT_INK`.
/// Checked by breaking it: another face for Helvetica shows as 30-37% less
/// ink, every run moved a pixel as 0.85-1.9px; a wrong baseline, alignment or
/// size moves a run by several.
const TOL: u8 = 48;
const MAX_SHAPE: f64 = 0.02;
const MAX_TEXT_SHIFT: f64 = 1.25;
const MAX_TEXT_INK: f64 = 0.12;

struct Region { label: String, text: bool, rect: [f64; 4], ink: usize, bad: usize, mass: [Ink; 2], color: [u8; 4] }

/// Weighted ink: total weight and weighted coordinate sums.
#[derive(Clone, Copy, Default)]
struct Ink { w: f64, x: f64, y: f64 }

impl Region {
    fn new(label: String, text: bool, rect: [f64; 4], color: [u8; 4]) -> Region { Region { label, text, rect, ink: 0, bad: 0, mass: [Ink::default(); 2], color } }
    fn centroid(&self, i: usize) -> [f64; 2] { let m = self.mass[i]; [m.x / m.w, m.y / m.w] }
    /// What's wrong with the region, if anything.
    fn verdict(&self, scale: f64) -> Option<String> {
        if self.text {
            if self.mass[1].w == 0. { return (self.mass[0].w > 0.).then(|| "ink upstream has none of".into()); }
            let ([ax, ay], [bx, by]) = (self.centroid(0), self.centroid(1));
            let shift = ((ax - bx).powi(2) + (ay - by).powi(2)).sqrt() / scale;
            let ink = self.mass[0].w / self.mass[1].w - 1.;
            (shift > MAX_TEXT_SHIFT || ink.abs() > MAX_TEXT_INK).then(|| format!("ink {:+.1}% moved {shift:.2}px", ink * 100.))
        } else {
            let share = if self.ink == 0 { 0. } else { self.bad as f64 / self.ink as f64 };
            (share > MAX_SHAPE).then(|| format!("{:.2}% of {} ink px differ", share * 100., self.ink))
        }
    }
    fn summary(&self, scale: f64) -> String {
        if self.text && self.mass[1].w > 0. {
            let ([ax, ay], [bx, by]) = (self.centroid(0), self.centroid(1));
            format!("ink {:+.1}% moved {:.2}px", (self.mass[0].w / self.mass[1].w - 1.) * 100., ((ax - bx).powi(2) + (ay - by).powi(2)).sqrt() / scale)
        } else {
            format!("{:.2}% of {} ink px differ", if self.ink == 0 { 0. } else { self.bad as f64 / self.ink as f64 * 100. }, self.ink)
        }
    }
}

fn regions(prep: &PreparedExport, stack: &FontStack, scale: f64, background: &str, dark: bool, skip: &[String]) -> Vec<Region> {
    let map: rustc_hash::FxHashMap<&str, &board_model::types::Element> = prep.live.iter().map(|e| (e.id.as_str(), e)).collect();
    let dev = |p: [f64; 2]| [(p[0] + prep.offset[0]) * scale, (p[1] + prep.offset[1]) * scale];
    let mut out = Vec::new();
    for ed in prep.list.iter().filter(|ed| !skip.contains(&ed.id)) {
        for (k, item) in ed.items.iter().enumerate() {
            let DisplayItem::Text(run) = item else { continue };
            let font = Font::new(run.font_size, run.font_family);
            let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
            for l in &run.lines {
                let w = stack.line_advance(&l.text, font);
                let x = match run.align { TextAlign::Left => l.x, TextAlign::Center => l.x - w / 2., TextAlign::Right => l.x - w };
                for c in [[x, l.top], [x + w, l.top], [x, l.top + run.line_height], [x + w, l.top + run.line_height]] {
                    let p = dev(ed.to_scene(c));
                    b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
                }
            }
            if b[0] <= b[2] {
                let c = match run.color {
                    Paint::Color(c) => display::theme_color(c, ed.ty, dark),
                    Paint::Neutral(n) => n.light(),
                    Paint::CanvasBackground => display::canvas_color(background, dark),
                };
                out.push(Region::new(format!("{} text {k}", ed.id), true, [b[0] - 2., b[1] - 2., b[2] + 2., b[3] + 2.], [c.r, c.g, c.b, 255]));
            }
        }
    }
    for e in prep.live.iter().filter(|e| !skip.contains(&e.id) && e.ty() != ElementType::Text) {
        let [x1, y1, x2, y2] = get_element_bounds(e, &map, false);
        let (a, b) = (dev([x1, y1]), dev([x2, y2]));
        out.push(Region::new(e.id.clone(), false, [a[0] - 3., a[1] - 3., b[0] + 3., b[1] + 3.], [0; 4]));
    }
    out
}

fn delta(a: [u8; 4], b: [u8; 4]) -> u8 { (0..4).map(|i| a[i].abs_diff(b[i])).max().unwrap() }

/// Counts per region, writing ours, theirs and a diff image (red where they
/// differ, the golden faded elsewhere) to target/oracle-render.
fn compare(ours: &sk::Pixmap, golden: &sk::Pixmap, regions: &mut [Region], name: &str) {
    assert_eq!((ours.width(), ours.height()), (golden.width(), golden.height()), "{name}: size");
    let (w, h) = (ours.width(), ours.height());
    let bg = rgba(golden.pixel(0, 0).unwrap());
    let mut diff = sk::Pixmap::new(w, h).unwrap();
    let inside = |r: &[f64; 4], x: f64, y: f64| x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3];
    for y in 0..h {
        for x in 0..w {
            let (a, b) = (rgba(ours.pixel(x, y).unwrap()), rgba(golden.pixel(x, y).unwrap()));
            let (ink, differs) = (delta(a, bg) > TOL || delta(b, bg) > TOL, delta(a, b) > TOL);
            let (fx, fy) = (x as f64, y as f64);
            let in_text = regions.iter().any(|r| r.text && inside(&r.rect, fx, fy));
            let mut shown = false;
            for r in regions.iter_mut().filter(|r| r.text == in_text && inside(&r.rect, fx, fy)) {
                r.ink += ink as usize;
                r.bad += differs as usize;
                // how much of the text's color the pixel has, from 0 at the
                // background under the run (the box's corner, clear of the
                // glyphs) to 1 at the color: a container's fill doesn't count
                let local = rgba(golden.pixel((r.rect[0].max(0.) as u32).min(w - 1), (r.rect[1].max(0.) as u32).min(h - 1)).unwrap());
                let span = delta(local, r.color).max(1) as f64;
                for (m, c) in r.mass.iter_mut().zip([a, b]) {
                    let wt = (1. - delta([c[0], c[1], c[2], 255], r.color) as f64 / span).max(0.).powi(2);
                    *m = Ink { w: m.w + wt, x: m.x + wt * fx, y: m.y + wt * fy };
                }
                shown |= differs;
            }
            let px = if shown { sk::ColorU8::from_rgba(255, 0, 0, 255) } else { sk::ColorU8::from_rgba(b[0] / 4 + 191, b[1] / 4 + 191, b[2] / 4 + 191, 255) };
            diff.pixels_mut()[(y * w + x) as usize] = px.premultiply();
        }
    }
    let dir = out_dir();
    std::fs::create_dir_all(&dir).unwrap();
    ours.save_png(dir.join(format!("{name}.ours.png"))).unwrap();
    golden.save_png(dir.join(format!("{name}.theirs.png"))).unwrap();
    diff.save_png(dir.join(format!("{name}.diff.png"))).unwrap();
}

#[test]
fn canvas_matches_upstream() {
    let stack = FontStack::with_provider(System);
    let (mut report, mut bad) = (Vec::new(), Vec::new());
    for scene in ["all-elements", "ellipse-arcs", "excalidraw-com"] {
        let file = BoardFile::from_file(&std::fs::read_to_string(corpus().join(format!("{scene}.excalidraw"))).unwrap()).unwrap();
        for (theme, scale) in [("light", 1.), ("light", 2.), ("dark", 1.)] {
            let dark = theme == "dark";
            let opts = SvgExportOpts { background: file.app.view_background_color.clone(), dark, ..Default::default() };
            let prep = prepare_export(&file.elements, &stack, &opts);
            let ours = render(&prep, &file.files, &stack, &RasterOpts { scale, background: Some(&file.app.view_background_color), dark });
            let name = format!("{scene}.{theme}@{scale}x");
            let golden = sk::Pixmap::load_png(fixtures().join(format!("oracle/render/{name}.png"))).unwrap();
            let mut regs = regions(&prep, &stack, scale, &file.app.view_background_color, dark, &excluded(scene, &prep));
            compare(&ours, &golden, &mut regs, &name);
            for r in regs.iter().filter(|r| r.ink > 0) {
                let line = format!("{name} {}: {}", r.label, r.summary(scale));
                if let Some(why) = r.verdict(scale) { bad.push(format!("{name} {}: {why}", r.label)); }
                report.push(line);
            }
        }
    }
    if std::env::var_os("ORACLE_RENDER_REPORT").is_some() { eprintln!("{}", report.join("\n")); }
    assert!(bad.is_empty(), "over the threshold (target/oracle-render has the images):\n{}", bad.join("\n"));
}

/// resvg with the fonts both SVGs name: the bundled faces and the system's
/// Helvetica (the same files node-canvas drew with).
fn svg_fonts() -> resvg::usvg::FontdbResolver {
    resvg::usvg::FontdbResolver::new(|| {
        let mut db = resvg::usvg::fontdb::Database::new();
        for (_, _, bytes) in board_model::bundled_fonts::BUNDLED { db.load_font_data(bytes.to_vec()); }
        if let Ok(h) = std::fs::read(HELVETICA) { db.load_font_data(h); }
        db
    })
}

fn rasterize(svg: &str, fonts: &resvg::usvg::FontdbResolver, scale: f64) -> sk::Pixmap {
    let resolvers = resvg::usvg::Resolvers { font: fonts, ..Default::default() };
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default(), &resolvers).unwrap();
    let size = tree.size();
    let (w, h) = (((size.width() as f64) * scale).round() as u32, ((size.height() as f64) * scale).round() as u32);
    let mut px = sk::Pixmap::new(w.max(1), h.max(1)).unwrap();
    resvg::render(&tree, sk::Transform::from_scale(scale as f32, scale as f32), &mut px.as_mut());
    px
}

/// `export_to_svg` against upstream's `exportToSvg` (fonts not inlined):
/// both rasterized by resvg with the same fonts, at 1x and 2x, compared as
/// the canvas is.
#[test]
fn svg_matches_upstream() {
    let stack = FontStack::with_provider(System);
    let fonts = svg_fonts();
    let (mut report, mut bad) = (Vec::new(), Vec::new());
    for scene in ["all-elements", "ellipse-arcs", "excalidraw-com"] {
        let file = BoardFile::from_file(&std::fs::read_to_string(corpus().join(format!("{scene}.excalidraw"))).unwrap()).unwrap();
        for theme in ["light", "dark"] {
            let dark = theme == "dark";
            let opts = SvgExportOpts { background: file.app.view_background_color.clone(), dark, ..Default::default() };
            let ours = export_to_svg(&file.elements, &file.files, &stack, &opts);
            let theirs = std::fs::read_to_string(fixtures().join(format!("oracle/render/{scene}.{theme}.svg"))).unwrap();
            let prep = prepare_export(&file.elements, &stack, &opts);
            for scale in [1., 2.] {
                let name = format!("{scene}.{theme}@{scale}x.svg");
                let (a, b) = (rasterize(&ours, &fonts, scale), rasterize(&theirs, &fonts, scale));
                let mut regs = regions(&prep, &stack, scale, &file.app.view_background_color, dark, &excluded(scene, &prep));
                compare(&a, &b, &mut regs, &name);
                for r in regs.iter().filter(|r| r.ink > 0) {
                    if let Some(why) = r.verdict(scale) { bad.push(format!("{name} {}: {why}", r.label)); }
                    report.push(format!("{name} {}: {}", r.label, r.summary(scale)));
                }
            }
        }
    }
    if std::env::var_os("ORACLE_RENDER_REPORT").is_some() { eprintln!("{}", report.join("\n")); }
    assert!(bad.is_empty(), "over the threshold (target/oracle-render has the images):\n{}", bad.join("\n"));
}
