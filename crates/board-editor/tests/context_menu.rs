//! The right-click menu (`Editor::context_menu`): which items it offers on
//! the canvas and on an element, and that picking one runs its action.

use board_editor::action::BoardAction;
use board_editor::canvas::Mods;
use board_editor::context_menu::MenuEntry;
use board_editor::fonts::FontStack;
use board_editor::*;
use std::rc::Rc;

fn editor() -> Editor {
    let f = board_model::file::BoardFile::from_file(r#"{"type":"excalidraw","version":2,"elements":[],"appState":{},"files":{}}"#).unwrap();
    let mut e = Editor::new(f, Rc::new(FontStack::new()), Rc::new(NoHost));
    e.handle(Input::Resize { width: 1200., height: 800. }, 0.);
    e
}

fn right_click(e: &mut Editor, at: [f64; 2], t: f64) {
    let m = Mods::default();
    e.handle(Input::PointerDown { at, button: Button::Right, mods: m, clicks: 1, pressure: 0.5 }, t);
    e.handle(Input::PointerUp { at, button: Button::Right, mods: m }, t + 10.);
}

fn rect(e: &mut Editor) {
    let m = Mods::default();
    e.handle(Input::KeyDown { key: "r".into(), mods: m }, 1.);
    e.handle(Input::PointerDown { at: [100., 100.], button: Button::Left, mods: m, clicks: 1, pressure: 0.5 }, 2.);
    e.handle(Input::PointerMove { at: [200., 180.], mods: m, pressed: true, pressure: 0.5 }, 3.);
    e.handle(Input::PointerUp { at: [200., 180.], button: Button::Left, mods: m }, 4.);
    e.handle(Input::KeyDown { key: "escape".into(), mods: m }, 5.);
}

fn labels(items: &[MenuEntry]) -> Vec<&str> {
    items.iter().map(|i| match i { MenuEntry::Separator => "-", MenuEntry::Item { label, .. } => label }).collect()
}

#[test]
fn the_canvas_menu() {
    let mut e = editor();
    right_click(&mut e, [500., 500.], 10.);
    let (at, items) = e.context_menu().expect("open");
    assert_eq!(at, [500., 500.]);
    // an empty board offers no pictures to copy
    assert_eq!(labels(&items), ["Paste", "-", "Select all", "-", "Toggle grid", "Snap to objects", "Arrow binding", "Snap to midpoints", "Zen mode", "View mode"]);
    let grid = items.iter().find_map(|i| match i { MenuEntry::Item { action: BoardAction::ToggleGrid, checked, .. } => Some(*checked), _ => None });
    assert_eq!(grid, Some(false));
}

#[test]
fn the_element_menu_selects_what_was_clicked_and_runs_an_item() {
    let mut e = editor();
    rect(&mut e);
    e.handle(Input::Action(BoardAction::Deselect), 6.);
    right_click(&mut e, [150., 101.], 10.);
    let (_, items) = e.context_menu().expect("open");
    let l = labels(&items);
    assert_eq!(l[..4], ["Cut", "Copy", "Paste", "-"]);
    for want in ["Wrap selection in frame", "Copy to clipboard as PNG", "Copy styles", "Bring to front", "Flip horizontal", "Duplicate", "Lock", "Delete"] {
        assert!(l.contains(&want), "{want} missing from {l:?}");
    }
    assert!(!l.contains(&"Edit line") && !l.contains(&"Group selection"));
    assert_eq!(e.selected_elements().len(), 1);
    // no separator leads, trails or doubles
    assert!(l.first() != Some(&"-") && l.last() != Some(&"-") && !l.windows(2).any(|w| w == ["-", "-"]));
    let dup = items.iter().find_map(|i| i.action().filter(|a| **a == BoardAction::Duplicate)).unwrap().clone();
    e.handle(Input::Action(dup), 30.);
    assert!(e.context_menu().is_none(), "picking an item shuts the menu");
    let n: Vec<_> = e.elements().iter().map(|x| (x.ty(), x.is_deleted)).collect();
    assert_eq!(e.elements().iter().filter(|x| !x.is_deleted).count(), 2, "{n:?}");
}
