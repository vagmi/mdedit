//! Custom font families (`custom_fonts.rs`) and kerning-aware wrapping,
//! against upstream's tests @ 0d9da45 (extended fonts, ea74995af):
//! packages/common/tests/fontFamily.test.ts, the `fontFamily` cases of
//! excalidraw/tests/data/restore.test.ts, and "When letters kern" of
//! element/tests/textWrapping.test.ts. Left out: the pair of lone surrogates
//! (a Rust string can't hold one), and `currentItemFontFamily` (not part of
//! the file's app state here).

use board_model::consts::{DEFAULT_FONT_FAMILY, font_family as ff};
use board_model::custom_fonts::*;
use board_model::json::element_to_value;
use board_model::restore::{RestoreOpts, restore_elements};
use board_model::text_measure::{Font, Measure, get_font_family_string, reset_char_width_cache};
use board_model::text_wrapping::wrap_text;
use serde_json::{Value, json};

#[test]
fn parses_provider_qualified_families() {
    assert_eq!(parse_provider_font_family("google:Roboto"), Some(("google", "Roboto")));
    assert_eq!(parse_provider_font_family("google:Lilita One"), Some(("google", "Lilita One")));
    // split on the first separator only, so family names may hold one
    assert_eq!(parse_provider_font_family("a:b:c"), Some(("a", "b:c")));
    for no in ["Roboto", "", ":Roboto", ":", "google:"] { assert_eq!(parse_provider_font_family(no), None, "{no}"); }
    assert_eq!(create_provider_font_family("google", "Roboto"), "google:Roboto");
    assert_eq!(parse_provider_font_family(&create_provider_font_family("google", "Lilita One")), Some(("google", "Lilita One")));
    let f = create_provider_font_family("google", "Foo:Bar");
    assert_eq!(f, "google:Foo:Bar");
    assert_eq!(parse_provider_font_family(&f), Some(("google", "Foo:Bar")));
}

fn is_css_identifier(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("xf-") else { return false };
    !rest.is_empty() && rest.split('-').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
}

#[test]
fn custom_font_css_families() {
    let css = get_custom_font_css_family("google:Press Start 2P");
    assert!(css.starts_with("xf-press-start-2p-") && css.len() == "xf-press-start-2p-".len() + 8 && is_css_identifier(&css), "{css}");
    assert_eq!(get_custom_font_css_family("google:Roboto"), get_custom_font_css_family("google:Roboto"));
    // ids which CSS (case-insensitive) or a slug alone would merge
    for (a, b) in [("google:Abc", "google:aBC"), ("google:Ä", "google:ä"), ("google:あいう", "google:かきく"), ("google:Foo Bar", "google:Foo-Bar"), ("google:Roboto", "com.acme.fonts:Roboto")] {
        assert_ne!(get_custom_font_css_family(a), get_custom_font_css_family(b), "{a} / {b}");
    }
    let long = format!("google:{}", "x".repeat(10_000));
    for id in ["google:Press Start 2P", "google:\"quoted\" \\ name", "google:</style><x>", "google:a;b{c}d,e/*f*/", "google:line\nbreak\ttab\u{0}nul",
        "google:nbsp\u{a0}and\u{fffe}", "google:あいう", "google:😀", long.as_str(), "Comic Sans MS", ""] {
        let css = get_custom_font_css_family(id);
        assert!(is_css_identifier(&css) && css.len() <= 60, "{id:.30} → {css}");
    }
}

#[test]
fn font_family_strings() {
    let roboto = font_family_from_str("google:Roboto");
    assert_eq!(get_font_family_string(roboto), format!("{}, sans-serif, Segoe UI Emoji", get_custom_font_css_family("google:Roboto")));
    // never a bare name to CSS (it'd render in an installed font on some machines only)
    let bare = get_font_family_string(font_family_from_str("Comic Sans MS"));
    assert!(!bare.contains("Comic Sans MS") && bare.starts_with("xf-comic-sans-ms-"), "{bare}");
    // values which aren't a family at all
    for v in [json!(9999), json!({"family": "Roboto"}), json!(true)] {
        assert_eq!(get_font_family_string(font_family_from_value(&v)), "Segoe UI Emoji", "{v}");
    }
    assert!(get_font_family_string(ff::NUNITO).starts_with("Nunito, "));
}

/// A text element restored with this `fontFamily` (or without one), and what
/// it writes back.
fn restored(font_family: Option<Value>, extra: &[(&str, Value)]) -> Value {
    let mut o = json!({"type": "text", "id": "t", "x": 0, "y": 0, "width": 40, "height": 25, "text": "text", "fontSize": 20});
    if let Some(f) = font_family { o["fontFamily"] = f; }
    for (k, v) in extra { o[*k] = v.clone(); }
    let els = restore_elements(Some(&json!([o])), None, &RestoreOpts::load());
    element_to_value(&els[0])["fontFamily"].clone()
}

#[test]
fn restore_keeps_whatever_family_a_document_holds() {
    assert_eq!(restored(Some(json!(ff::VIRGIL)), &[]), json!(ff::VIRGIL));
    assert_eq!(restored(Some(json!(ff::EXCALIFONT)), &[]), json!(ff::EXCALIFONT));
    // a newer version's family
    assert_eq!(restored(Some(json!(9999)), &[]), json!(9999));
    for v in [json!("google:Roboto"), json!("google:Lilita One"), json!("Comic Sans MS"), json!(":Roboto"), json!("google:"), json!(""),
        json!({"family": "Roboto", "weight": 700})] {
        assert_eq!(restored(Some(v.clone()), &[]), v);
    }
    // only a missing one is defaulted
    assert_eq!(restored(None, &[]), json!(DEFAULT_FONT_FAMILY));
    assert_eq!(restored(Some(Value::Null), &[]), json!(DEFAULT_FONT_FAMILY));
    // the legacy `font` property names a built-in, or the default
    assert_eq!(restored(None, &[("font", json!("20px Virgil"))]), json!(ff::VIRGIL));
    assert_eq!(restored(None, &[("font", json!("20px Random"))]), json!(DEFAULT_FONT_FAMILY));
}

#[test]
fn custom_family_metrics_once_registered() {
    let f = font_family_from_str("test:Metrics Font");
    assert!(!is_font_metadata_available(f));
    assert_eq!(reconcile_line_height(f, 1.25), None);
    set_custom_font_metadata("test:Metrics Font", board_model::text_measure::FontMetrics { units_per_em: 1000., ascender: 900., descender: -200., line_height: 1.4 });
    assert!(is_font_metadata_available(f));
    assert_eq!(board_model::text_measure::get_line_height(f), 1.4);
    assert_eq!(reconcile_line_height(f, 1.25), Some(1.4));
    assert_eq!(reconcile_line_height(f, 1.4), None);
    // built-ins keep theirs
    assert!(is_font_metadata_available(ff::VIRGIL) && reconcile_line_height(ff::VIRGIL, 1.1).is_none());
}

/// A font which pulls a letter and a space 3px together, and "A" and "V"
/// 2px: a line is narrower than its characters measured one by one.
struct Kerning;
impl Measure for Kerning {
    fn line_width(&self, text: &str, _: Font) -> f64 {
        let kern = |a: char, b: char| if (a == ' ') != (b == ' ') { 3. } else if matches!((a, b), ('A', 'V') | ('V', 'A')) { 2. } else { 0. };
        let cs: Vec<char> = text.chars().collect();
        cs.iter().enumerate().map(|(i, &c)| 10. - if i > 0 { kern(cs[i - 1], c) } else { 0. }).sum()
    }
}

#[test]
fn wraps_where_the_line_as_a_whole_stops_fitting_when_letters_kern() {
    reset_char_width_cache();
    // a family no other test measures, for the character width cache
    let font = Font::new(10., 4242);
    // "A V A T A R A" is 13 characters and 94px wide: summing the letters
    // would break it after "A V A T A"
    assert_eq!(wrap_text(&Kerning, "A V A T A R A V A T A R", font, 100.), "A V A T A R A\nV A T A R");
    // "AVAVAVAVAVAV" is 12 characters and 98px wide
    assert_eq!(wrap_text(&Kerning, "AVAVAVAVAVAVAVAVAV", font, 100.), "AVAVAVAVAVAV\nAVAVAV");
    reset_char_width_cache();
}
