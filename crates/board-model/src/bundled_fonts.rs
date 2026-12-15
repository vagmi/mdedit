//! The fonts that come with the crate (`assets/fonts/`, licences in
//! THIRD_PARTY.md): one file per `FONT_FAMILY` number Excalidraw ships, as
//! quiet-md merged its WOFF2 subsets. Not here: Xiaolai (fetched on demand by
//! the host), Helvetica (2, the system's) and Liberation Sans (9, drawn with
//! the system's Arial, metric-compatible), as in quiet-md.

use crate::consts::font_family as ff;

/// The bundled faces: family number, the family name Excalidraw's CSS uses
/// (and the font's name table has), the file.
pub const BUNDLED: [(u32, &str, &[u8]); 7] = [
    (ff::EXCALIFONT, "Excalifont", include_bytes!("../assets/fonts/Excalifont-Regular.ttf")),
    (ff::VIRGIL, "Virgil", include_bytes!("../assets/fonts/Virgil-Regular.ttf")),
    (ff::NUNITO, "Nunito", include_bytes!("../assets/fonts/Nunito-Medium.ttf")),
    (ff::LILITA_ONE, "Lilita One", include_bytes!("../assets/fonts/LilitaOne-Regular.ttf")),
    (ff::COMIC_SHANNS, "Comic Shanns", include_bytes!("../assets/fonts/ComicShanns-Regular.ttf")),
    (ff::CASCADIA, "Cascadia", include_bytes!("../assets/fonts/CascadiaCode-Regular.ttf")),
    (ff::ASSISTANT, "Assistant", include_bytes!("../assets/fonts/Assistant-Regular.ttf")),
];

/// Assistant's other weights (upstream's UI font), for an editor's chrome.
pub const ASSISTANT_WEIGHTS: [(u16, &[u8]); 3] = [
    (500, include_bytes!("../assets/fonts/Assistant-Medium.ttf")),
    (600, include_bytes!("../assets/fonts/Assistant-SemiBold.ttf")),
    (700, include_bytes!("../assets/fonts/Assistant-Bold.ttf")),
];

/// The font file of a bundled family.
pub fn bytes(family: u32) -> Option<&'static [u8]> { BUNDLED.iter().find(|b| b.0 == family).map(|b| b.2) }

/// Makes the bundled fonts SVG export's font source (`text_measure::set_font_source`).
/// The first source set stays; a host wanting Xiaolai too sets its own,
/// falling back to `bytes`.
pub fn install_as_font_source() { crate::text_measure::set_font_source(bytes); }
