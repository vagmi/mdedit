//! Markdown support for the preview: rewriting `[[wikilinks]]` into links
//! the renderer understands, and resolving link and image destinations to
//! vault paths. Code highlighting comes from gpui-kit's syntect integration.

pub mod frontmatter;
pub mod index;
pub mod links;
pub mod wikilinks;

pub use frontmatter::{Property, PropertyValue, frontmatter_range, parse_properties};
pub use index::{Backlink, Heading, NoteInfo, VaultIndex};
pub use links::{ImageRef, LinkTarget, classify_image, classify_link};
pub use wikilinks::{WikiLink, find_wikilinks, rewrite_wikilinks};
