//! Font families beyond the built-in numbers, after Excalidraw
//! `packages/common/src/constants.ts` (`parseProviderFontFamily`,
//! `getCustomFontCSSFamily`, …) and `font-metadata.ts`
//! (`setCustomFontMetadata`, `getFontMetadata`, `reconcileLineHeight`) @
//! 0d9da45 (extended fonts, ea74995af).
//!
//! Upstream's `fontFamily` is a built-in number (`FONT_FAMILY`) or a custom
//! family qualified by the provider that resolves it, such as
//! `"google:Roboto"`; restore keeps whatever a document holds (only a missing
//! value gets the default), so that a family shape a later version brings in
//! isn't turned into the default font and saved back.
//!
//! Here a family stays a `u32`, cheap to copy: built-in numbers as they are,
//! and any other value a document holds (a custom string, or a number that
//! isn't a built-in's) interned, at `INTERNED_BASE` and up. Interned values
//! are written back exactly as read (`font_family_value`). The interned ids
//! are per process and never written anywhere.

use crate::text_measure::FontMetrics;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// Ids at or above this are interned values.
pub const INTERNED_BASE: u32 = 0x8000_0000;

/// `FONT_PROVIDER_SEPARATOR`: between the provider and the family name.
pub const FONT_PROVIDER_SEPARATOR: char = ':';

struct Interned { values: Vec<Value>, ids: HashMap<String, u32> }
static INTERNED: LazyLock<Mutex<Interned>> = LazyLock::new(|| Mutex::new(Interned { values: vec![], ids: HashMap::new() }));
static CUSTOM_METADATA: LazyLock<Mutex<HashMap<String, FontMetrics>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static CSS_FAMILIES: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// The family a document's `fontFamily` value stands for: a built-in number
/// as it is, anything else interned.
pub fn font_family_from_value(v: &Value) -> u32 {
    if let Some(n) = v.as_f64() && n >= 0. && n.fract() == 0. && n < INTERNED_BASE as f64 { return n as u32; }
    intern(v)
}

/// A custom family by its qualified name (`create_provider_font_family`).
pub fn font_family_from_str(name: &str) -> u32 { intern(&Value::String(name.to_string())) }

fn intern(v: &Value) -> u32 {
    let key = v.to_string();
    let mut t = INTERNED.lock().unwrap();
    if let Some(&id) = t.ids.get(&key) { return id; }
    let id = INTERNED_BASE + t.values.len() as u32;
    t.values.push(v.clone());
    t.ids.insert(key, id);
    id
}

/// What to write for the family: the number, or the value as read.
pub fn font_family_value(family: u32) -> Value {
    if family < INTERNED_BASE { return Value::from(family); }
    INTERNED.lock().unwrap().values.get((family - INTERNED_BASE) as usize).cloned().unwrap_or(Value::Null)
}

/// `isCustomFontFamily`: a string family (upstream: `typeof === "string"`),
/// well-formed or not. Its string, if so.
pub fn custom_font_family(family: u32) -> Option<String> {
    if family < INTERNED_BASE { return None; }
    font_family_value(family).as_str().map(String::from)
}

pub fn is_custom_font_family(family: u32) -> bool { custom_font_family(family).is_some() }

/// `parseProviderFontFamily`: (provider, family name), split on the first
/// separator; None when it's missing, leading or trailing.
pub fn parse_provider_font_family(s: &str) -> Option<(&str, &str)> {
    let i = s.find(FONT_PROVIDER_SEPARATOR)?;
    if i == 0 || i == s.len() - FONT_PROVIDER_SEPARATOR.len_utf8() { return None; }
    Some((&s[..i], &s[i + FONT_PROVIDER_SEPARATOR.len_utf8()..]))
}

/// `isProviderQualifiedFontFamily`.
pub fn is_provider_qualified_font_family(s: &str) -> bool { parse_provider_font_family(s).is_some() }

/// `createProviderFontFamily`.
pub fn create_provider_font_family(provider: &str, family: &str) -> String { format!("{provider}{FONT_PROVIDER_SEPARATOR}{family}") }

/// 32-bit FNV-1a over UTF-16 code units (`hashFontFamily`).
fn hash_font_family(s: &str) -> String {
    let mut h: u32 = 0x811c9dc5;
    for u in s.encode_utf16() { h ^= u as u32; h = h.wrapping_mul(0x01000193); }
    format!("{h:08x}")
}

/// `getCustomFontCSSFamily`: the CSS family name a custom font is registered
/// and referred to by, e.g. `"google:Press Start 2P"` → `"xf-press-start-2p-…"`.
/// A plain identifier, never parsed back or stored.
pub fn get_custom_font_css_family(family: &str) -> String {
    let mut cache = CSS_FAMILIES.lock().unwrap();
    if let Some(c) = cache.get(family) { return c.clone(); }
    let name = parse_provider_font_family(family).map_or(family, |(_, n)| n);
    let lower = name.to_lowercase();
    let mut slug = String::new();
    let mut in_gap = false;
    for c in lower.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() { slug.push(c); in_gap = false; } else if !in_gap { slug.push('-'); in_gap = true; }
    }
    // (upstream slices to 40 UTF-16 units; the slug is ASCII)
    slug.truncate(40);
    let slug = slug.trim_matches('-');
    let css = format!("xf-{}{}", if slug.is_empty() { String::new() } else { format!("{slug}-") }, hash_font_family(family));
    cache.insert(family.to_string(), css.clone());
    css
}

/// `setCustomFontMetadata`: a custom family's metrics, once its provider has
/// them (page-global, as a qualified family is one definition).
pub fn set_custom_font_metadata(family: &str, metrics: FontMetrics) { CUSTOM_METADATA.lock().unwrap().insert(family.to_string(), metrics); }

/// The registered metrics of a custom family.
pub fn custom_font_metrics(family: u32) -> Option<FontMetrics> {
    let name = custom_font_family(family)?;
    CUSTOM_METADATA.lock().unwrap().get(&name).copied()
}

/// `isFontMetadataAvailable`: built-ins always (an unknown number falls back
/// to Excalifont's); a custom family once its metrics are registered.
pub fn is_font_metadata_available(family: u32) -> bool { !is_custom_font_family(family) || custom_font_metrics(family).is_some() }

/// `reconcileLineHeight`: the line height a custom-family text should have
/// once its metrics are in, or None to leave the stored one (built-ins keep
/// theirs: a legacy detected value may differ legitimately).
pub fn reconcile_line_height(family: u32, line_height: f64) -> Option<f64> {
    let m = custom_font_metrics(family)?;
    (m.line_height != line_height).then_some(m.line_height)
}
