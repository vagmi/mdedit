//! `FontStack`: fallback order, the provider hook, runs, outlines.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use board_editor::fonts::{FontFile, FontProvider, FontStack, PathCmd};
use board_model::bundled_fonts;
use board_model::consts::font_family as ff;
use board_model::text_measure::{self, Font, SANS_SERIF_FALLBACK, XIAOLAI_FALLBACK};
use read_fonts::types::GlyphId;

/// Stands in for system fonts: Assistant (which has Hebrew) as `sans-serif`,
/// Nunito as Xiaolai, and Helvetica once `ready`.
struct Host {
    ready: Arc<AtomicBool>,
}

impl FontProvider for Host {
    fn font(&self, family: u32) -> Option<FontFile> {
        let bytes = match family {
            SANS_SERIF_FALLBACK => bundled_fonts::bytes(ff::ASSISTANT),
            XIAOLAI_FALLBACK => bundled_fonts::bytes(ff::NUNITO),
            ff::HELVETICA if self.ready.load(Ordering::SeqCst) => bundled_fonts::bytes(ff::LILITA_ONE),
            _ => None,
        }?;
        Some(FontFile::new(bytes))
    }
}

fn host() -> (FontStack, Arc<AtomicBool>) {
    let ready = Arc::new(AtomicBool::new(false));
    (FontStack::with_provider(Host { ready: ready.clone() }), ready)
}

fn families(stack: &FontStack, family: u32) -> Vec<u32> { stack.chain(family).into_iter().map(|c| c.0).collect() }

#[test]
fn chain_without_a_provider_ends_in_a_bundled_face() {
    let stack = FontStack::new();
    assert_eq!(families(&stack, ff::EXCALIFONT), [ff::EXCALIFONT, ff::ASSISTANT]);
    assert_eq!(families(&stack, ff::CASCADIA), [ff::CASCADIA]);
    assert_eq!(families(&stack, ff::COMIC_SHANNS), [ff::COMIC_SHANNS, ff::CASCADIA]);
    // Helvetica isn't bundled: Assistant draws it.
    assert_eq!(families(&stack, ff::HELVETICA), [ff::ASSISTANT]);
    assert!(stack.line_advance("Hello", Font::new(20., ff::HELVETICA)) > 0.);
}

#[test]
fn chain_follows_upstream_fallbacks() {
    let (stack, _) = host();
    // Excalifont, Xiaolai, sans-serif; the host has no emoji font.
    assert_eq!(families(&stack, ff::EXCALIFONT), [ff::EXCALIFONT, XIAOLAI_FALLBACK, SANS_SERIF_FALLBACK]);
    // Only Excalifont falls back to Xiaolai.
    assert_eq!(families(&stack, ff::VIRGIL), [ff::VIRGIL, SANS_SERIF_FALLBACK]);
}

#[test]
fn characters_take_the_first_face_that_has_them() {
    let (stack, _) = host();
    let font = Font::new(20., ff::EXCALIFONT);
    let line = stack.shape_line("Hi שלום!", font);
    let runs: Vec<(u32, &str)> = line.runs.iter().map(|r| (r.family, &"Hi שלום!"[r.text.clone()])).collect();
    // Excalifont lacks Hebrew; Nunito (as Xiaolai) too; Assistant has it.
    assert_eq!(runs, [(ff::EXCALIFONT, "Hi "), (SANS_SERIF_FALLBACK, "שלום"), (ff::EXCALIFONT, "!")]);
    let parts = stack.line_advance("Hi ", font) + stack.line_advance("שלום", Font::new(20., ff::ASSISTANT)) + stack.line_advance("!", font);
    assert!((line.width - parts).abs() < 1e-9, "{} vs {parts}", line.width);
    assert_eq!(stack.line_advance("Hi שלום!", font), line.width);
}

#[test]
fn marks_and_joiners_stay_with_their_base() {
    let stack = FontStack::new();
    // Virgil has no U+0301; the accent stays in Virgil's run (drawn as its
    // .notdef there, as a browser keeps a cluster in one font).
    let virgil = stack.face(ff::VIRGIL).unwrap();
    assert!(!virgil.has_char('\u{301}'));
    let line = stack.shape_line("e\u{301}x", Font::new(20., ff::VIRGIL));
    assert_eq!(line.runs.len(), 1);
    let line = stack.shape_line("a\u{200D}שb", Font::new(20., ff::VIRGIL));
    assert_eq!(line.runs.len(), 1, "a joiner joins the next character");
}

#[test]
fn a_character_no_face_has_still_takes_room() {
    let stack = FontStack::new();
    let w = stack.line_advance("\u{1F600}", Font::new(20., ff::EXCALIFONT));
    let notdef = stack.face(ff::EXCALIFONT).unwrap().advance(0) * 20. / 1000.;
    assert!(w > 0. && (w - notdef).abs() < 1e-9, "{w} vs {notdef}");
}

#[test]
fn forget_picks_up_a_font_that_arrived() {
    let (stack, ready) = host();
    let font = Font::new(20., ff::HELVETICA);
    assert_eq!(families(&stack, ff::HELVETICA), [SANS_SERIF_FALLBACK]);
    let before = stack.line_advance("Hello", font);
    ready.store(true, Ordering::SeqCst);
    assert_eq!(stack.line_advance("Hello", font), before, "cached until forgotten");
    stack.forget(ff::HELVETICA);
    assert_eq!(families(&stack, ff::HELVETICA), [ff::HELVETICA, SANS_SERIF_FALLBACK]);
    let lilita = FontStack::new().line_advance("Hello", Font::new(20., ff::LILITA_ONE));
    assert_eq!(stack.line_advance("Hello", font), lilita);
}

#[test]
fn widths_scale_with_size_and_feed_the_model() {
    let stack = FontStack::new();
    let w20 = stack.line_advance("Hello world", Font::new(20., ff::EXCALIFONT));
    let w40 = stack.line_advance("Hello world", Font::new(40., ff::EXCALIFONT));
    assert!((w40 - 2. * w20).abs() < 1e-9);
    text_measure::reset_char_width_cache();
    let m = text_measure::measure_text(&stack, "Hello world\nhi", Font::new(20., ff::EXCALIFONT), 1.25);
    assert_eq!((m.width, m.height), (w20, 50.));
}

#[test]
fn kerning_is_applied() {
    let stack = FontStack::new();
    let font = Font::new(100., ff::NUNITO);
    let face = stack.face(ff::NUNITO).unwrap();
    let unkerned: f64 = "AV".chars().map(|c| face.advance(face.glyph(c).unwrap())).sum::<f64>() * 100. / face.units_per_em();
    assert!(stack.line_advance("AV", font) < unkerned - 1., "AV is kerned in Nunito");
}

#[test]
fn glyphs_are_placed_along_the_line() {
    let stack = FontStack::new();
    let line = stack.shape_line("Hello", Font::new(20., ff::EXCALIFONT));
    let g = &line.runs[0].glyphs;
    assert_eq!(g.len(), 5);
    assert_eq!(g.iter().map(|g| g.cluster).collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
    assert_eq!(g[0].x, 0.);
    assert!(g.windows(2).all(|w| w[1].x > w[0].x));
    let face = &line.runs[0].face;
    let last = g[4].x + face.advance(g[4].glyph) * 20. / face.units_per_em();
    assert!((last - line.width).abs() < 1e-9);
}

#[test]
fn outlines_are_in_px_y_down_from_the_origin() {
    let stack = FontStack::new();
    let face = stack.face(ff::ASSISTANT).unwrap();
    let h = face.glyph('H').unwrap();
    let mut path: Vec<PathCmd> = Vec::new();
    assert!(face.draw_glyph(h, 100., 10., 200., &mut path));
    let pts: Vec<(f64, f64)> = path.iter().flat_map(|c| match *c {
        PathCmd::MoveTo(x, y) | PathCmd::LineTo(x, y) => vec![(x, y)],
        PathCmd::QuadTo(a, b, x, y) => vec![(a, b), (x, y)],
        PathCmd::CurveTo(a, b, c, d, x, y) => vec![(a, b), (c, d), (x, y)],
        PathCmd::Close => vec![],
    }).collect();
    let (min_x, max_x) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
    let (min_y, max_y) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
    let e = face.font().glyph_metrics().extents(GlyphId::new(h)).unwrap();
    let s = 100. / face.units_per_em();
    // 'H' is straight lines: its points are its ink box.
    assert!((min_x - (10. + e.x_bearing as f64 * s)).abs() < 1e-6);
    assert!((max_x - (10. + (e.x_bearing + e.width) as f64 * s)).abs() < 1e-6);
    assert!((min_y - (200. - e.y_bearing as f64 * s)).abs() < 1e-6, "top above the baseline");
    assert!((max_y - (200. - (e.y_bearing - e.height) as f64 * s)).abs() < 1e-6);
    assert!(max_y <= 200. + 1e-9 && min_y < 200.);
    // Every contour closed, one move per contour.
    let moves = path.iter().filter(|c| matches!(c, PathCmd::MoveTo(..))).count();
    let closes = path.iter().filter(|c| matches!(c, PathCmd::Close)).count();
    assert_eq!(moves, closes);
    assert!(moves >= 1);
}

#[test]
fn a_space_draws_nothing() {
    let stack = FontStack::new();
    let face = stack.face(ff::EXCALIFONT).unwrap();
    let mut path: Vec<PathCmd> = Vec::new();
    assert!(face.draw_glyph(face.glyph(' ').unwrap(), 20., 0., 0., &mut path));
    assert!(path.is_empty());
}
