//! An Excalidraw board editor over `board-model`: `Editor`, the headless
//! controller (tools, gestures, keys, actions, undo), and `fonts`, the
//! board's text with the bundled fonts; a gpui view to come (B4). See
//! docs/excalidraw-support.md.

pub mod action;
pub mod canvas;
pub mod editor;
pub mod fonts;
pub mod keys;
pub mod prefs;
pub mod run;
pub mod text_editor;
pub mod tools;

pub use editor::{BoardHost, Button, ClipboardData, Cursor, Editor, Effects, Hooks, HostRequest, Input, NoHost};
pub(crate) use editor::{FIT_OFFSETS, lctx, tool_of};
