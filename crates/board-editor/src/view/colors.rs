//! The color picker's palette, after Excalidraw `packages/common/src/colors.ts`
//! (from quiet-md's `chrome/colors.rs`). Element colors are scene data, so
//! these are upstream's hex strings verbatim (open-color shades
//! 50/200/400/600/800, radix bronze).

pub const TRANSPARENT: &str = "transparent";
pub const BLACK: &str = "#1e1e1e";
pub const WHITE: &str = "#ffffff";

/// `COLOR_PALETTE`'s shaded hues, in the picker's order: the two neutrals of
/// the first row, then `COMMON_ELEMENT_SHADES`.
pub const HUES: [(&str, [&str; 5]); 12] = [
    ("Gray", ["#f8f9fa", "#e9ecef", "#ced4da", "#868e96", "#343a40"]),
    ("Bronze", ["#f8f1ee", "#eaddd7", "#d2bab0", "#a18072", "#846358"]),
    ("Cyan", ["#e3fafc", "#99e9f2", "#3bc9db", "#15aabf", "#0c8599"]),
    ("Blue", ["#e7f5ff", "#a5d8ff", "#4dabf7", "#228be6", "#1971c2"]),
    ("Violet", ["#f3f0ff", "#d0bfff", "#9775fa", "#7950f2", "#6741d9"]),
    ("Grape", ["#f8f0fc", "#eebefa", "#da77f2", "#be4bdb", "#9c36b5"]),
    ("Pink", ["#fff0f6", "#fcc2d7", "#f783ac", "#e64980", "#c2255c"]),
    ("Green", ["#ebfbee", "#b2f2bb", "#69db7c", "#40c057", "#2f9e44"]),
    ("Teal", ["#e6fcf5", "#96f2d7", "#38d9a9", "#12b886", "#099268"]),
    ("Yellow", ["#fff9db", "#ffec99", "#ffd43b", "#fab005", "#f08c00"]),
    ("Orange", ["#fff4e6", "#ffd8a8", "#ffa94d", "#fd7e14", "#e8590c"]),
    ("Red", ["#fff5f5", "#ffc9c9", "#ff8787", "#fa5252", "#e03131"]),
];

/// `DEFAULT_ELEMENT_STROKE_COLOR_INDEX` / `DEFAULT_ELEMENT_BACKGROUND_COLOR_INDEX`.
pub const STROKE_SHADE: usize = 4;
pub const BACKGROUND_SHADE: usize = 1;

/// `DEFAULT_ELEMENT_STROKE_PICKS` (black, red, green, blue, yellow at shade 4).
pub const STROKE_PICKS: [&str; 5] = [BLACK, "#e03131", "#2f9e44", "#1971c2", "#f08c00"];
/// `DEFAULT_ELEMENT_BACKGROUND_PICKS`.
pub const BACKGROUND_PICKS: [&str; 5] = [TRANSPARENT, "#ffc9c9", "#b2f2bb", "#a5d8ff", "#ffec99"];
#[allow(dead_code)] // the main menu's canvas background (B6)
/// `DEFAULT_CANVAS_BACKGROUND_PICKS` (white, radix slate2 / blue2 / yellow2 / bronze2).
pub const CANVAS_BACKGROUND_PICKS: [&str; 5] = [WHITE, "#f8f9fa", "#f5faff", "#fffce8", "#fdf8f6"];
/// `STICKY_NOTE_BACKGROUND_PICKS`: never transparent.
pub const STICKY_BACKGROUND_PICKS: [&str; 5] = ["#ffdf6b", "#fcc2d7", "#b2f2bb", "#a5d8ff", "#ffd8a8"];

fn hue_index(name: &str) -> usize { HUES.iter().position(|(n, _)| *n == name).unwrap_or(0) }

/// Which hue and shade `color` is, if it's a palette color.
pub fn find(color: &str) -> Option<(usize, usize)> {
    let c = color.to_ascii_lowercase();
    HUES.iter().enumerate().find_map(|(h, (_, shades))| shades.iter().position(|s| *s == c).map(|i| (h, i)))
}

/// The palette grid (5 per row, `COLORS_PER_ROW`): transparent, white, gray,
/// black, bronze; then the ten hues. Shaded hues show `shade`.
pub fn grid(shade: usize) -> Vec<&'static str> {
    let at = |name: &str| HUES[hue_index(name)].1[shade];
    let mut v = vec![TRANSPARENT, WHITE, at("Gray"), BLACK, at("Bronze")];
    v.extend(HUES[2..].iter().map(|(_, s)| s[shade]));
    v
}

/// Upstream's color names (`colors.*`), for tooltips.
pub fn name(color: &str) -> &'static str {
    let c = color.to_ascii_lowercase();
    if board_model::utils::is_transparent(&c) { return "Transparent"; }
    if c == BLACK { return "Black"; }
    if c == WHITE { return "White"; }
    find(&c).map_or("Color", |(h, _)| HUES[h].0)
}

/// `normalizeInputColor`-ish: a hex the user typed (with or without `#`,
/// 3, 4, 6 or 8 digits), lower-cased with its `#`; or a CSS name that
/// parses; `None` if neither.
pub fn normalize_input(s: &str) -> Option<String> {
    let t = s.trim().to_ascii_lowercase();
    if t.is_empty() { return None; }
    let hex = t.trim_start_matches('#');
    if matches!(hex.len(), 3 | 4 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit()) { return Some(format!("#{hex}")); }
    board_model::color::parse_color(&t).map(|_| t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_is_fifteen_at_each_shade() {
        for s in 0..5 { assert_eq!(grid(s).len(), 15); }
        assert_eq!(grid(STROKE_SHADE)[5], "#0c8599");
        assert_eq!(find("#E03131"), Some((11, 4)));
    }

    #[test]
    fn typed_colors() {
        assert_eq!(normalize_input("FFF").as_deref(), Some("#fff"));
        assert_eq!(normalize_input(" #1E1E1E ").as_deref(), Some("#1e1e1e"));
        assert_eq!(normalize_input("red").as_deref(), Some("red"));
        assert_eq!(normalize_input("#12"), None);
        assert_eq!(normalize_input("nope"), None);
    }
}
