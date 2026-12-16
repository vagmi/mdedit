//! The right-click menu's items, after Excalidraw `App.getContextMenuItems`
//! and the actions' `contextItemLabel` / `predicate` (from quiet-md's
//! `chrome/context_menu.rs`): the canvas menu, the element menu and view
//! mode's short ones, in upstream order. Headless: the view draws
//! `Editor::context_menu` and sends the picked item's action.
//!
//! Left out until the host has their dialogs or panels: Add link / Edit link
//! (`actionLink`), Copy link to object, Add to library, and the stats panel
//! (Canvas & Shape properties).

use crate::Editor;
use crate::action::{BoardAction, Layer};
use board_model::actions::{
    can_group, can_toggle_element_lock, can_ungroup, can_unlock_all_elements, can_wrap_selection_in_frame, is_single_frame_selected, should_lock,
    wrap_selection_removes_frame,
};
use board_model::selection::{SelectedOpts, get_selected_elements};
use board_model::text::{can_bind_text, can_unbind_text, can_wrap_text_in_container};

#[derive(Clone, Debug, PartialEq)]
pub enum MenuEntry {
    Separator,
    Item {
        label: &'static str,
        /// The key, as the platform writes it (⌘C, Ctrl+C).
        shortcut: Option<String>,
        action: BoardAction,
        /// A switch that is on.
        checked: bool,
        /// Shown as destructive (Delete).
        danger: bool,
    },
}

impl MenuEntry {
    pub fn action(&self) -> Option<&BoardAction> { if let MenuEntry::Item { action, .. } = self { Some(action) } else { None } }
}

/// A shortcut in upstream's notation (`CtrlOrCmd+Shift+G`) as the platform writes it.
pub fn shortcut(k: &str) -> String {
    let mac = cfg!(target_os = "macos");
    let parts: Vec<&str> = k.split('+').collect();
    let (mods, key) = parts.split_at(parts.len() - 1);
    let key = match key[0] { "Delete" if mac => "⌫", "Left" => "←", "Right" => "→", "Up" => "↑", "Down" => "↓", k => k };
    if mac {
        // ⌃ ⌥ ⇧ ⌘, Apple's order
        let order = ["Ctrl", "Alt", "Shift", "CtrlOrCmd"];
        let glyph = |m: &str| match m { "Ctrl" => "⌃", "Alt" => "⌥", "Shift" => "⇧", _ => "⌘" };
        let mut s: String = order.iter().filter(|o| mods.contains(o)).map(|m| glyph(m)).collect();
        s.push_str(key);
        s
    } else {
        let mut v: Vec<&str> = mods.iter().map(|m| if *m == "CtrlOrCmd" { "Ctrl" } else { m }).collect();
        v.push(key);
        v.join("+")
    }
}

fn item(label: &'static str, k: Option<&str>, action: BoardAction) -> MenuEntry {
    MenuEntry::Item { label, shortcut: k.map(shortcut), action, checked: false, danger: false }
}

fn switch(label: &'static str, k: Option<&str>, action: BoardAction, on: bool) -> MenuEntry {
    MenuEntry::Item { label, shortcut: k.map(shortcut), action, checked: on, danger: false }
}

/// Separators only between items: none leading, trailing or doubled (as
/// upstream drops those whose neighbours are all hidden).
fn collapse(items: Vec<MenuEntry>) -> Vec<MenuEntry> {
    let mut out: Vec<MenuEntry> = vec![];
    let mut pending = false;
    for it in items {
        match it {
            MenuEntry::Separator => pending = !out.is_empty(),
            it => {
                if pending { out.push(MenuEntry::Separator); pending = false; }
                out.push(it);
            }
        }
    }
    out
}

/// `actionCopyAsPng`, `actionCopyAsSvg`, then `copyText` when the selection
/// (labels included) has text.
fn pictures(text: bool) -> Vec<MenuEntry> {
    let mut v = vec![item("Copy to clipboard as PNG", Some("Shift+Alt+C"), BoardAction::CopyAsPng), item("Copy to clipboard as SVG", None, BoardAction::CopyAsSvg)];
    if text { v.push(item("Copy to clipboard as text", None, BoardAction::CopyText)); }
    v
}

impl Editor {
    /// The open context menu: where (canvas px) and its items.
    pub fn context_menu(&self) -> Option<([f64; 2], Vec<MenuEntry>)> {
        let (at, on_element) = self.menu?;
        Some((at, collapse(menu_items(self, on_element))))
    }
}

fn menu_items(me: &Editor, on_element: bool) -> Vec<MenuEntry> {
    let (a, elements) = (&me.app, me.elements());
    let selected = get_selected_elements(elements, &a.selected_element_ids, SelectedOpts::default());
    let mac = cfg!(target_os = "macos");
    let has_text = get_selected_elements(elements, &a.selected_element_ids, SelectedOpts { include_bound_text_element: true, ..Default::default() }).iter().any(|e| e.is_text());
    let any_elements = elements.iter().any(|e| !e.is_deleted);
    let modes = || [
        switch("Zen mode", Some("Alt+Z"), BoardAction::ToggleZenMode, a.zen_mode_enabled),
        switch("View mode", Some("Alt+R"), BoardAction::ToggleViewMode, a.view_mode_enabled),
    ];
    let grid = || switch("Toggle grid", Some("CtrlOrCmd+'"), BoardAction::ToggleGrid, a.grid_mode_enabled);
    if a.view_mode_enabled {
        // view mode: the copies, and on the canvas the view's switches
        let mut v = vec![];
        if on_element { v.push(item("Copy", Some("CtrlOrCmd+C"), BoardAction::Copy)); }
        if on_element || any_elements { v.extend(pictures(on_element && has_text)); }
        if !on_element { v.push(MenuEntry::Separator); v.push(grid()); v.extend(modes()); }
        return v;
    }
    if !on_element {
        let mut v = vec![item("Paste", Some("CtrlOrCmd+V"), BoardAction::Paste), MenuEntry::Separator];
        if any_elements { v.extend(pictures(has_text)); }
        v.extend([MenuEntry::Separator, item("Select all", Some("CtrlOrCmd+A"), BoardAction::SelectAll)]);
        if can_unlock_all_elements(elements, a) { v.push(item("Unlock all", None, BoardAction::UnlockAll)); }
        v.extend([
            MenuEntry::Separator,
            grid(),
            switch("Snap to objects", Some("Alt+S"), BoardAction::ToggleSnap, a.objects_snap_mode_enabled),
            switch("Arrow binding", None, BoardAction::ToggleArrowBinding, a.binding_preference),
            switch("Snap to midpoints", None, BoardAction::ToggleMidpointSnapping, a.is_midpoint_snapping_enabled),
        ]);
        v.extend(modes());
        return v;
    }
    let single_linear = selected.len() == 1 && selected[0].is_linear() && !selected[0].is_elbow_arrow();
    let editing_line = me.linear.as_ref().is_some_and(|l| l.is_editing);
    let mut v = vec![
        item("Cut", Some("CtrlOrCmd+X"), BoardAction::Cut),
        item("Copy", Some("CtrlOrCmd+C"), BoardAction::Copy),
        item("Paste", Some("CtrlOrCmd+V"), BoardAction::Paste),
        MenuEntry::Separator,
    ];
    if is_single_frame_selected(elements, a) {
        v.push(item("Select all elements in frame", None, BoardAction::SelectAllInFrame));
        v.push(item("Remove all elements from frame", None, BoardAction::RemoveFromFrame));
    }
    if can_wrap_selection_in_frame(elements, a) {
        // all of a frame's children: the action unwraps (`labels.removeFrame`)
        let label = if wrap_selection_removes_frame(elements, a) { "Remove frame" } else { "Wrap selection in frame" };
        v.push(item(label, None, BoardAction::FrameFromSelection));
    }
    v.push(MenuEntry::Separator);
    if a.cropping_element_id.is_none() && selected.len() == 1 && selected[0].is_image() { v.push(item("Crop image", None, BoardAction::ToggleCrop)); }
    v.push(MenuEntry::Separator);
    v.extend(pictures(has_text));
    v.extend([
        MenuEntry::Separator,
        item("Copy styles", Some("CtrlOrCmd+Alt+C"), BoardAction::CopyStyles),
        item("Paste styles", Some("CtrlOrCmd+Alt+V"), BoardAction::PasteStyles),
        MenuEntry::Separator,
    ]);
    if can_group(elements, a) { v.push(item("Group selection", Some("CtrlOrCmd+G"), BoardAction::Group)); }
    // `actionTextAutoResize`, `actionUnbindText`, `actionBindText`, `actionWrapTextInContainer`
    if let [t] = selected.as_slice() && t.text().is_some_and(|d| !d.auto_resize) { v.push(item("Enable text auto-resizing", None, BoardAction::TextAutoResize)); }
    if can_unbind_text(&selected) { v.push(item("Unbind text", None, BoardAction::UnbindText)); }
    if can_bind_text(&selected, &me.scene) { v.push(item("Bind text to the container", None, BoardAction::BindText)); }
    if can_wrap_text_in_container(&selected) { v.push(item("Wrap text in a container", None, BoardAction::WrapTextInContainer)); }
    if can_ungroup(a) { v.push(item("Ungroup selection", Some("CtrlOrCmd+Shift+G"), BoardAction::Ungroup)); }
    v.extend([
        MenuEntry::Separator,
        item("Send backward", Some("CtrlOrCmd+["), BoardAction::Layer(Layer::Backward)),
        item("Bring forward", Some("CtrlOrCmd+]"), BoardAction::Layer(Layer::Forward)),
        item("Send to back", Some(if mac { "CtrlOrCmd+Alt+[" } else { "CtrlOrCmd+Shift+[" }), BoardAction::Layer(Layer::Back)),
        item("Bring to front", Some(if mac { "CtrlOrCmd+Alt+]" } else { "CtrlOrCmd+Shift+]" }), BoardAction::Layer(Layer::Front)),
        MenuEntry::Separator,
        item("Flip horizontal", Some("Shift+H"), BoardAction::FlipHorizontal),
        item("Flip vertical", Some("Shift+V"), BoardAction::FlipVertical),
        MenuEntry::Separator,
    ]);
    // `actionToggleLinearEditor`'s predicate: not while editing
    if single_linear && !editing_line {
        let label = if selected[0].is_arrow() { "Edit arrow" } else { "Edit line" };
        v.push(item(label, None, BoardAction::ToggleLinearEditor));
    }
    v.extend([MenuEntry::Separator, item("Duplicate", Some("CtrlOrCmd+D"), BoardAction::Duplicate)]);
    if can_toggle_element_lock(elements, a) {
        v.push(item(if should_lock(&selected) { "Lock" } else { "Unlock" }, Some("CtrlOrCmd+Shift+L"), BoardAction::ToggleLock));
    }
    v.extend([MenuEntry::Separator, MenuEntry::Item { label: "Delete", shortcut: Some(shortcut("Delete")), action: BoardAction::Delete, checked: false, danger: true }]);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separators_only_between_items() {
        let a = || item("A", None, BoardAction::Copy);
        let got = collapse(vec![MenuEntry::Separator, a(), MenuEntry::Separator, MenuEntry::Separator, a(), MenuEntry::Separator]);
        assert_eq!(got, vec![a(), MenuEntry::Separator, a()]);
    }

    #[test]
    fn shortcuts_as_the_platform_writes_them() {
        if cfg!(target_os = "macos") {
            assert_eq!(shortcut("CtrlOrCmd+Shift+G"), "⇧⌘G");
            assert_eq!(shortcut("Shift+Alt+C"), "⌥⇧C");
            assert_eq!(shortcut("Delete"), "⌫");
        } else {
            assert_eq!(shortcut("CtrlOrCmd+Shift+G"), "Ctrl+Shift+G");
        }
    }
}
