//! The board's icons (upstream's, MIT, mostly tabler-icons; from quiet-md's
//! `assets/icons/excalidraw/`), served under `board/`: the host chains
//! `Icons` into its `AssetSource` so the chrome's icons draw.

use gpui_kit::{AssetSource, SharedString};
use std::borrow::Cow;

/// Where the icons are served.
pub const PREFIX: &str = "board/";

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[$(($name, include_bytes!(concat!("../../assets/icons/", $name, ".svg")))),*];
    };
}

icons!(
    "align-bottom",
    "align-left",
    "align-right",
    "align-top",
    "arrow-elbow",
    "arrow-filled",
    "arrow-round",
    "arrow-sharp",
    "arrow",
    "arrowhead-arrow",
    "arrowhead-bar",
    "arrowhead-cardinality_exactly_one",
    "arrowhead-cardinality_many",
    "arrowhead-cardinality_one_or_many",
    "arrowhead-cardinality_one",
    "arrowhead-cardinality_zero_or_many",
    "arrowhead-cardinality_zero_or_one",
    "arrowhead-circle_outline",
    "arrowhead-circle",
    "arrowhead-diamond_outline",
    "arrowhead-diamond",
    "arrowhead-none",
    "arrowhead-triangle_outline",
    "arrowhead-triangle",
    "bring-forward",
    "bring-to-front",
    "bucket-fill",
    "center-horizontally",
    "center-vertically",
    "close",
    "collapse-down",
    "collapse-up",
    "crop",
    "diamond-filled",
    "diamond",
    "distribute-horizontally",
    "distribute-vertically",
    "dots",
    "draw-shape",
    "duplicate",
    "edge-round",
    "edge-sharp",
    "element-link",
    "ellipse-filled",
    "ellipse",
    "embed",
    "eraser",
    "eyedropper",
    "fill-cross-hatch",
    "fill-hachure",
    "fill-solid",
    "fill-zigzag",
    "font-family-code",
    "font-family-heading",
    "font-family-normal",
    "font-size-extra-large",
    "font-size-large",
    "font-size-medium",
    "font-size-small",
    "frame",
    "freedraw",
    "group",
    "hamburger",
    "hand",
    "help",
    "image",
    "laser",
    "lasso",
    "library",
    "line-editor",
    "line-filled",
    "line",
    "link-element",
    "link-external",
    "locked",
    "mermaid",
    "moon",
    "polygon",
    "rectangle-filled",
    "rectangle",
    "redo",
    "search",
    "selection-filled",
    "selection",
    "send-backward",
    "send-to-back",
    "sidebar-right",
    "slash",
    "sloppiness-architect",
    "sloppiness-artist",
    "sloppiness-cartoonist",
    "sticky-note",
    "stroke-style-dashed",
    "stroke-style-dotted",
    "stroke-variability-constant",
    "stroke-variability-variable",
    "stroke-width-base",
    "stroke-width-bold",
    "stroke-width-extra-bold",
    "sun",
    "text-align-bottom",
    "text-align-center",
    "text-align-left",
    "text-align-middle",
    "text-align-right",
    "text-align-top",
    "text",
    "trash",
    "undo",
    "ungroup",
    "unlocked",
    "zoom-in",
    "zoom-out",
);

/// The path of an icon by name (`rectangle`, `arrow`, …).
pub fn icon(name: &str) -> SharedString { format!("{PREFIX}{name}.svg").into() }

/// The icons as an asset source.
pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let Some(name) = path.strip_prefix(PREFIX).and_then(|p| p.strip_suffix(".svg")) else { return Ok(None) };
        Ok(ICONS.iter().find(|(n, _)| *n == name).map(|(_, b)| Cow::Borrowed(*b)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        if !PREFIX.starts_with(path) && !path.starts_with(PREFIX) { return Ok(vec![]); }
        Ok(ICONS.iter().map(|(n, _)| icon(n)).collect())
    }
}
