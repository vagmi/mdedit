//! Markdown support for the preview: rewriting `[[wikilinks]]` into links
//! the renderer understands, and resolving link and image destinations to
//! vault paths. Code highlighting comes from gpui-kit's syntect integration.

pub mod links;
pub mod wikilinks;

pub use links::{ImageRef, LinkTarget, classify_image, classify_link};
pub use wikilinks::rewrite_wikilinks;
