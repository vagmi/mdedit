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

fn cmd() -> Mods { if cfg!(target_os = "macos") { Mods { cmd: true, ..Mods::default() } } else { Mods { ctrl: true, ..Mods::default() } } }

/// A 2×2 PNG.
fn png() -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]));
    let mut out = std::io::Cursor::new(vec![]);
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn live(e: &Editor) -> Vec<&board_model::types::Element> { e.elements().iter().filter(|x| !x.is_deleted).collect() }

/// ⌘V asks the host for the clipboard; plain text pastes as a text element.
#[test]
fn paste_asks_for_the_clipboard_then_pastes_text() {
    let mut e = editor();
    e.handle(Input::PointerMove { at: [300., 300.], mods: Mods::default(), pressed: false, pressure: 0. }, 5.);
    let fx = e.handle(Input::KeyDown { key: "v".into(), mods: cmd() }, 10.);
    assert_eq!(fx.request, Some(HostRequest::ReadClipboard { plain: false }));
    let fx = e.handle(Input::Paste { data: ClipboardData { text: Some("hello".into()), ..Default::default() }, plain: false }, 20.);
    assert!(fx.changed);
    let els = live(&e);
    assert_eq!(els.len(), 1);
    assert_eq!(els[0].text().unwrap().original_text, "hello");
}

/// A pasted picture becomes an image element with its file.
#[test]
fn paste_image_bytes() {
    let mut e = editor();
    let fx = e.handle(Input::Paste { data: ClipboardData { files: vec![("image/png".into(), png())], ..Default::default() }, plain: false }, 20.);
    assert!(fx.changed);
    let els = live(&e);
    assert_eq!(els.len(), 1);
    assert!(els[0].is_image());
    let id = els[0].image().unwrap().file_id.clone().unwrap();
    assert!(e.files.get(&id).and_then(|f| f.data_url.as_deref()).is_some_and(|u| u.starts_with("data:image/png;base64,")));
    assert!(e.file().files.contains_key(&id));
}

/// The image tool's pick inserts the pictures.
#[test]
fn insert_images_from_the_picker() {
    let mut e = editor();
    let fx = e.handle(Input::KeyDown { key: "9".into(), mods: Mods::default() }, 10.);
    assert!(fx.pick_images);
    e.handle(Input::InsertImages(vec![("a.png".into(), png())]), 20.);
    assert!(live(&e).iter().any(|x| x.is_image()));
}

/// ⌘C writes Excalidraw's clipboard JSON; pasting it back duplicates.
#[test]
fn copy_then_paste_round_trips() {
    let mut e = editor();
    let m = Mods::default();
    e.handle(Input::KeyDown { key: "r".into(), mods: m }, 10.);
    e.handle(Input::PointerDown { at: [100., 100.], button: Button::Left, mods: m, clicks: 1, pressure: 0.5 }, 20.);
    e.handle(Input::PointerMove { at: [200., 180.], mods: m, pressed: true, pressure: 0.5 }, 30.);
    e.handle(Input::PointerUp { at: [200., 180.], button: Button::Left, mods: m }, 40.);
    let fx = e.handle(Input::KeyDown { key: "c".into(), mods: cmd() }, 50.);
    let text = fx.clipboard.and_then(|c| c.text).expect("copied");
    assert!(text.contains("excalidraw/clipboard"));
    e.handle(Input::Paste { data: ClipboardData { text: Some(text), ..Default::default() }, plain: false }, 60.);
    assert_eq!(live(&e).iter().filter(|x| x.ty() == board_model::types::ElementType::Rectangle).count(), 2);
}
