//! What `Editor::handle` tells the host to do, where the scenario oracle
//! can't see it (it compares scenes, not repaints).

use board_editor::canvas::Mods;
use board_editor::fonts::FontStack;
use board_editor::*;
use std::rc::Rc;

fn editor() -> Editor {
    let f = board_model::file::BoardFile::from_file(r#"{"type":"excalidraw","version":2,"elements":[],"appState":{},"files":{}}"#).unwrap();
    let mut e = Editor::new(f, Rc::new(FontStack::new()), Rc::new(NoHost));
    e.handle(Input::Resize { width: 1200., height: 800. }, 0.);
    e
}

/// A click with the arrow tool starts an arrow that follows the pointer:
/// every hover repaints (upstream re-renders on each move).
#[test]
fn arrow_drawn_click_by_click_repaints_on_hover() {
    let mut e = editor();
    let m = Mods::default();
    e.handle(Input::KeyDown { key: "a".into(), mods: m }, 10.);
    e.handle(Input::PointerDown { at: [100., 100.], button: Button::Left, mods: m, clicks: 1, pressure: 0.5 }, 20.);
    e.handle(Input::PointerUp { at: [100., 100.], button: Button::Left, mods: m }, 30.);
    for (i, at) in [[300., 200.], [320., 210.]].into_iter().enumerate() {
        let fx = e.handle(Input::PointerMove { at, mods: m, pressed: false, pressure: 0. }, 40. + i as f64 * 16.);
        assert!(fx.redraw, "hover {i} must repaint");
        let a = e.elements().iter().find(|x| x.is_arrow()).unwrap();
        assert_eq!((a.width, a.height), (at[0] - 100., at[1] - 100.));
    }
}
