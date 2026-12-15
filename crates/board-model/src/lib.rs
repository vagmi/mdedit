//! An Excalidraw board's model: element types, the scene, geometry, the
//! editing algorithms, undo history, the rough.js port, reading and writing
//! `.excalidraw` files and SVG export. No UI and no gpui.
//!
//! Ported from Excalidraw (MIT, github.com/excalidraw/excalidraw @
//! 3a317b55f508815d10a4c12acca99df30f026521) by quiet-md (MIT,
//! github.com/s1dashu/quiet-md @ ca9a639301b6018afc7a863801966581e3bf6831),
//! copied from its `crates/core/src/board/`. Each file names the upstream file
//! it ports. See docs/excalidraw-support.md.

pub mod actions;
pub mod align;
pub mod app_state;
pub mod arrow_text;
pub mod binding;
pub mod bounds;
pub mod bucket_fill;
pub mod bundled_fonts;
pub mod charts;
pub mod clock;
pub mod clipboard;
pub mod collision;
pub mod color;
pub mod convert_to_shape;
pub mod consts;
pub mod crop;
pub mod custom_fonts;
pub mod deconstruct;
pub mod display;
pub mod drag;
pub mod duplicate;
pub mod elbow;
pub mod embeddable;
pub mod element_link;
pub mod ellipse_arc;
pub mod encode;
pub mod eraser;
pub mod export_svg;
pub mod file;
pub mod flowchart;
pub mod font_subset;
pub mod fractional_index;
pub mod frame;
pub mod grid;
pub mod freehand;
pub mod fuzzy;
pub mod groups;
pub mod handles;
pub mod heading;
pub mod history;
pub mod hyperlink;
pub mod image;
pub mod json;
pub mod linear;
pub mod lasso;
pub mod laser;
pub mod library;
pub mod list_marker;
pub mod math;
pub mod mutate;
pub mod new_element;
pub mod obsidian;
pub mod random;
pub mod reconcile;
pub mod rough;
pub mod resize;
pub mod restore;
pub mod scene;
pub mod scrollbars;
pub mod search;
pub mod selection;
pub mod shape;
pub mod size_helpers;
pub mod snapping;
pub mod stats;
pub mod sticky;
pub mod text;
pub mod text_edit;
pub mod text_measure;
pub mod text_tool;
pub mod text_wrapping;
pub mod transform;
pub mod types;
pub mod utils;
pub mod viewport;
pub mod zindex;
