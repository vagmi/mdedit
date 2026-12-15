//! `FontStack` against node-canvas's `measureText` with the bundled fonts
//! (tools/excalidraw-oracle gen/text-metrics.mjs), and the model's wrapping
//! and measuring with it against upstream's run on those widths.

use board_editor::fonts::FontStack;
use board_model::text_measure::{self, Font};
use board_model::text_wrapping;
use serde_json::Value;

fn golden() -> Value {
    serde_json::from_str(include_str!("fixtures/oracle/text-metrics.json")).unwrap()
}

/// Whether the family's own face has every character (the oracle registers
/// only the bundled faces; others come from a system font there).
fn covered(stack: &FontStack, family: u32, text: &str) -> bool {
    let face = stack.face(family).unwrap();
    text.chars().all(|c| face.has_char(c))
}

/// node-canvas rounds each glyph's advance to a Pango unit (1/1024 px).
fn tolerance(text: &str) -> f64 { (text.chars().count() + 1) as f64 / 1024. }

#[test]
fn line_widths_match_canvas() {
    let stack = FontStack::new();
    let (mut compared, mut skipped, mut bad) = (0, 0, Vec::new());
    for c in golden()["widths"].as_array().unwrap() {
        let family = c["family"].as_u64().unwrap() as u32;
        let size = c["size"].as_f64().unwrap();
        let text = c["text"].as_str().unwrap();
        if !covered(&stack, family, text) {
            skipped += 1;
            continue;
        }
        let ours = stack.line_advance(text, Font::new(size, family));
        let theirs = c["width"].as_f64().unwrap();
        if (ours - theirs).abs() > tolerance(text) {
            bad.push(format!("{family} {size} {text:?}: ours {ours}, canvas {theirs}"));
        }
        compared += 1;
    }
    assert!(bad.is_empty(), "{} of {compared} differ:\n{}", bad.len(), bad.join("\n"));
    // Uncovered: Hebrew outside Assistant, Greek and Cyrillic in some
    // families, Comic Shanns' Latin-1, combining marks Virgil lacks.
    assert_eq!((compared, skipped), (615, 85));
}

#[test]
fn wrapping_and_measuring_match_upstream() {
    let stack = FontStack::new();
    text_measure::reset_char_width_cache();
    let (mut compared, mut skipped, mut bad) = (0, 0, Vec::new());
    for c in golden()["wraps"].as_array().unwrap() {
        let family = c["family"].as_u64().unwrap() as u32;
        let size = c["size"].as_f64().unwrap();
        let text = c["text"].as_str().unwrap();
        if !covered(&stack, family, &text.replace('\n', "")) {
            skipped += 1;
            continue;
        }
        let font = Font::new(size, family);
        let max_width = c["maxWidth"].as_f64().unwrap();
        let wrapped = text_wrapping::wrap_text(&stack, text, font, max_width);
        let m = text_measure::measure_text(&stack, &wrapped, font, 1.25);
        let (w, h) = (c["width"].as_f64().unwrap(), c["height"].as_f64().unwrap());
        let widest = wrapped.split('\n').map(tolerance).fold(0., f64::max);
        if wrapped != c["wrapped"].as_str().unwrap() || (m.width - w).abs() > widest || m.height != h {
            bad.push(format!("{family} {size} max {max_width} {text:?}:\n ours {wrapped:?} {} x {}\n them {:?} {w} x {h}", m.width, m.height, c["wrapped"].as_str().unwrap()));
        }
        compared += 1;
    }
    assert!(bad.is_empty(), "{} of {compared} differ:\n{}", bad.len(), bad.join("\n"));
    assert_eq!((compared, skipped), (420, 0));
}
