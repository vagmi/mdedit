//! An Excalidraw board editor over `board-model`: `Editor`, the headless
//! controller (tools, gestures, keys, actions, undo), and `fonts`, the
//! board's text with the bundled fonts; `picture` and `overlay`, the scene
//! and the interactive layer as plain shapes for a painter; and (feature
//! `gpui`) `view`, the gpui board view. See docs/excalidraw-support.md.

pub mod action;
pub mod canvas;
pub mod context_menu;
pub mod editor;
pub mod fonts;
pub mod geom;
pub mod keys;
pub mod overlay;
pub mod picture;
pub mod prefs;
pub mod raster;
pub mod run;
pub mod text_editor;
pub mod tools;
#[cfg(feature = "gpui")]
pub mod view;

pub use editor::{BoardHost, Button, ClipboardData, Cursor, Editor, Effects, Hooks, HostRequest, Input, NoHost};
pub(crate) use editor::{FIT_OFFSETS, lctx, tool_of};
