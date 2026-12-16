//! The gpui board view (feature `gpui`): a thin entity around `Editor`.
//! It turns gpui's events into `Input` (canvas px, `Mods`, a mouse's
//! pressure 0.5 as the DOM's), applies the `Effects` (repaint, `Changed`,
//! the clipboard, toasts, links, the image picker, the host's requests),
//! paints the scene (`paint`), hosts the in-place text field (`text_field`)
//! and draws the chrome (`chrome`).
//!
//! The host owns saving: it listens for `BoardEvent::Changed` and calls
//! `BoardView::file` when it wants to write. Icons come from `assets::Icons`,
//! which the host chains into its `AssetSource`.

pub mod assets;
mod chrome;
mod colors;
mod menu;
mod panel;
mod paint;
mod text_field;

use crate::canvas::Mods;
use crate::fonts::FontStack;
use crate::picture::{Picture, View};
use crate::{BoardHost, Button, ClipboardData, Cursor, Editor, Effects, HostRequest, Input};
use board_model::file::BoardFile;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;

/// What the board tells its host.
#[derive(Clone, Debug, PartialEq)]
pub enum BoardEvent {
    /// The elements changed: save (`BoardView::file`).
    Changed,
    /// Esc with nothing left to cancel.
    Exit,
    /// Follow a link out of the board.
    OpenLink(String),
    /// A dialog or panel that is the host's (export, the library, …).
    Request(HostRequest),
}

pub struct BoardView {
    pub editor: Editor,
    fonts: Rc<FontStack>,
    picture: Picture,
    images: paint::Images,
    focus: FocusHandle,
    /// The canvas's bounds on the window, as last laid out.
    canvas: Rc<Cell<Bounds<Pixels>>>,
    dark: bool,
    toast: Option<(SharedString, std::time::Instant)>,
    field: text_field::Field,
    chrome: chrome::Chrome,
    /// A button is down on the canvas.
    pressed: Option<Button>,
}

impl EventEmitter<BoardEvent> for BoardView {}

fn now_ms() -> f64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_secs_f64() * 1e3) }

pub(crate) fn mods(m: &Modifiers) -> Mods { Mods { shift: m.shift, alt: m.alt, cmd: m.platform, ctrl: m.control } }

fn button(b: MouseButton) -> Option<Button> {
    match b { MouseButton::Left => Some(Button::Left), MouseButton::Middle => Some(Button::Middle), MouseButton::Right => Some(Button::Right), _ => None }
}

fn cursor_style(c: Cursor) -> CursorStyle {
    match c {
        Cursor::Arrow | Cursor::None => CursorStyle::Arrow,
        Cursor::Crosshair => CursorStyle::Crosshair,
        Cursor::OpenHand => CursorStyle::OpenHand,
        Cursor::ClosedHand => CursorStyle::ClosedHand,
        Cursor::PointingHand => CursorStyle::PointingHand,
        Cursor::IBeam => CursorStyle::IBeam,
        Cursor::Move => CursorStyle::ClosedHand,
        Cursor::ResizeUpDown => CursorStyle::ResizeUpDown,
        Cursor::ResizeLeftRight => CursorStyle::ResizeLeftRight,
        Cursor::ResizeUpLeftDownRight => CursorStyle::ResizeUpLeftDownRight,
        Cursor::ResizeUpRightDownLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

impl BoardView {
    /// A board over `file`, measuring and drawing text with `fonts`.
    pub fn new(file: BoardFile, fonts: Rc<FontStack>, host: Rc<dyn BoardHost>, cx: &mut Context<Self>) -> BoardView {
        let editor = Editor::new(file, fonts.clone(), host);
        BoardView {
            editor, fonts, picture: Picture::new(), images: Default::default(), focus: cx.focus_handle(), canvas: Rc::new(Cell::new(Bounds::default())),
            dark: false, toast: None, field: Default::default(), chrome: Default::default(), pressed: None,
        }
    }

    /// What a save writes.
    pub fn file(&self) -> BoardFile { self.editor.file() }

    /// The file changed on disk: its scene comes in (not an undo step).
    pub fn reload(&mut self, file: &BoardFile, window: &mut Window, cx: &mut Context<Self>) {
        // an outside edit needn't bump versions (a hand edit, a merge): the
        // cached contours, keyed by version, would show the old shapes
        self.picture.clear();
        let fx = self.editor.reload(file);
        self.apply(fx, window, cx);
    }

    /// Light or dark.
    pub fn set_dark(&mut self, dark: bool, cx: &mut Context<Self>) {
        if self.dark != dark { self.dark = dark; self.images.clear(); cx.notify(); }
    }

    pub fn focus_handle(&self) -> &FocusHandle { &self.focus }

    /// A font arrived (`FontStack::forget` was called): text is measured
    /// and drawn again.
    pub fn fonts_changed(&mut self, cx: &mut Context<Self>) { self.picture.clear(); cx.notify(); }

    /// One input to the editor, its effects applied.
    pub fn send(&mut self, input: Input, window: &mut Window, cx: &mut Context<Self>) {
        let fx = self.editor.handle(input, now_ms());
        self.apply(fx, window, cx);
    }

    fn local(&self, p: Point<Pixels>) -> [f64; 2] {
        let o = self.canvas.get().origin;
        [f32::from(p.x - o.x) as f64, f32::from(p.y - o.y) as f64]
    }

    pub(crate) fn apply(&mut self, fx: Effects, window: &mut Window, cx: &mut Context<Self>) {
        if fx.redraw || fx.text_editor || fx.toast.is_some() { cx.notify(); }
        if fx.text_editor { self.field.sync(&self.editor); }
        if fx.changed { cx.emit(BoardEvent::Changed); }
        if let Some(c) = fx.clipboard { write_clipboard(c, cx); }
        if let Some(t) = fx.toast {
            self.toast = Some((t.into(), std::time::Instant::now()));
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(3200)).await;
                let _ = this.update(cx, |this, cx| {
                    if this.toast.as_ref().is_some_and(|(_, at)| at.elapsed().as_millis() >= 3000) { this.toast = None; cx.notify(); }
                });
            }).detach();
        }
        if let Some(l) = fx.open_link { cx.emit(BoardEvent::OpenLink(l)); }
        if fx.pick_images { self.pick_images(window, cx); }
        match fx.request {
            Some(HostRequest::ReadClipboard { plain }) => {
                let data = read_clipboard(cx);
                self.send(Input::Paste { data, plain }, window, cx);
            }
            Some(r) => cx.emit(BoardEvent::Request(r)),
            None => {}
        }
        if fx.close { cx.emit(BoardEvent::Exit); }
    }

    fn pick_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Insert".into()) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let files: Vec<(String, Vec<u8>)> = paths.iter().filter_map(|p| Some((p.file_name()?.to_string_lossy().into_owned(), std::fs::read(p).ok()?))).collect();
            if files.is_empty() { return; }
            let _ = this.update_in(cx, |this, window, cx| this.send(Input::InsertImages(files), window, cx));
        }).detach();
    }

    // ---- pointer

    fn mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let Some(b) = button(ev.button) else { return };
        let at = self.local(ev.position);
        let m = mods(&ev.modifiers);
        if b == Button::Left && !m.alt && self.field.press(&mut self.editor, &self.fonts, at, ev.click_count) {
            self.pressed = None;
            cx.notify();
            return;
        }
        self.pressed = Some(b);
        self.send(Input::PointerDown { at, button: b, mods: m, clicks: ev.click_count, pressure: 0.5 }, window, cx);
    }

    fn mouse_move(&mut self, ev: &MouseMoveEvent, hovered: bool, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.local(ev.position);
        if self.field.dragging() {
            if self.field.drag(&mut self.editor, &self.fonts, at) { self.send_text(window, cx); }
            return;
        }
        if self.pressed.is_none() && !hovered { return; }
        let pressed = self.pressed.is_some() && ev.pressed_button.is_some();
        self.send(Input::PointerMove { at, mods: mods(&ev.modifiers), pressed, pressure: if pressed { 0.5 } else { 0. } }, window, cx);
    }

    fn mouse_up(&mut self, ev: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.release() { return; }
        let Some(b) = button(ev.button) else { return };
        if self.pressed.take().is_none() { return; }
        let at = self.local(ev.position);
        self.send(Input::PointerUp { at, button: b, mods: mods(&ev.modifiers) }, window, cx);
    }

    fn scroll(&mut self, ev: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.local(ev.position);
        let d = ev.delta.pixel_delta(px(20.));
        // gpui's deltas move the content; the DOM's scroll it
        self.send(Input::Wheel { at, delta: [-f32::from(d.x) as f64, -f32::from(d.y) as f64], mods: mods(&ev.modifiers) }, window, cx);
    }

    fn pinch(&mut self, ev: &PinchEvent, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.local(ev.position);
        self.send(Input::Pinch { at, delta: ev.delta as f64 }, window, cx);
    }

    /// Files dropped on the canvas: the pictures among them go in where they fell.
    fn drop_files(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.local(window.mouse_position());
        let files: Vec<(String, Vec<u8>)> = paths.paths().iter().filter_map(|p| Some((p.file_name()?.to_string_lossy().into_owned(), std::fs::read(p).ok()?))).collect();
        if files.is_empty() { return; }
        window.focus(&self.focus, cx);
        self.send(Input::Drop { at, files }, window, cx);
    }

    // ---- keys

    fn key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let m = mods(&k.modifiers);
        // a field of the chrome's (the color picker's hex) has the keys
        if !self.focus.is_focused(window) {
            if k.key == "escape" { panel::set_pop(self, None, window, cx); window.focus(&self.focus, cx); cx.stop_propagation(); }
            return;
        }
        if k.key == "escape" && self.chrome.panel.pop.is_some() { panel::set_pop(self, None, window, cx); cx.stop_propagation(); return; }
        if self.editor.text.is_some() {
            match self.field.key(&mut self.editor, &self.fonts, &k.key, m, cx) {
                text_field::Key::Edited => { self.send_text(window, cx); cx.stop_propagation(); return; }
                text_field::Key::Moved => { cx.notify(); cx.stop_propagation(); return; }
                // typed characters come through the input handler
                text_field::Key::Typed => return,
                text_field::Key::Editor => {}
            }
        }
        self.send(Input::KeyDown { key: k.key.clone(), mods: m }, window, cx);
        cx.stop_propagation();
    }

    fn key_up(&mut self, ev: &KeyUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) { return; }
        let k = &ev.keystroke;
        self.send(Input::KeyUp { key: k.key.clone(), mods: mods(&k.modifiers) }, window, cx);
    }

    /// The field's value and selection went to the editor.
    fn send_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = &self.editor.text else { return };
        let (value, selection) = (self.field.value.clone(), self.field.selection());
        if value == t.value && selection == t.selection { cx.notify(); return; }
        self.send(Input::TextChanged { value, selection }, window, cx);
    }

    // ---- painting

    fn paint_canvas(&mut self, bounds: Bounds<Pixels>, hitbox: &Hitbox, window: &mut Window, cx: &mut Context<Self>) {
        let size = [f32::from(bounds.size.width) as f64, f32::from(bounds.size.height) as f64];
        if self.canvas.get().size != bounds.size {
            self.canvas.set(bounds);
            let fx = self.editor.handle(Input::Resize { width: size[0], height: size[1] }, now_ms());
            if fx.text_editor { self.field.sync(&self.editor); }
        }
        self.canvas.set(bounds);
        if self.editor.animating() {
            self.editor.frame(now_ms());
            window.request_animation_frame();
        }
        let dark = self.dark;
        let canvas = board_model::display::canvas_color(&self.editor.app.view_background_color, dark);
        let f = paint::Frame { at: bounds.origin, view: View::of(self.editor.viewport()), dark, canvas };
        let scale = window.scale_factor() as f64;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.paint_quad(fill(bounds, paint::hsla(canvas, 1.)));
            let app = &self.editor.app;
            if app.grid_mode_enabled { paint::paint_grid(window, &f, size, (app.grid_size, app.grid_step), scale); }
            let mut faded = self.editor.faded.clone();
            if let Some(id) = &self.editor.app.editing_text_element { faded.insert(id.clone(), 0.); }
            let v = f.view;
            let (a, b) = (v.to_scene([0., 0.]), v.to_scene(size));
            let shown = self.picture.visible(&self.editor.scene, &*self.fonts, &self.fonts, &faded, [a[0], a[1], b[0], b[1]], v.zoom * scale);
            self.images.sweep(window);
            paint::paint_scene(window, &f, &shown, &self.editor.files, &mut self.images, scale);
            let o = self.editor.overlay(dark);
            paint::paint_overlay(window, &f, &o, &self.fonts);
            self.field.paint(&self.editor, &self.fonts, &f, window);
        });
        window.set_cursor_style(cursor_style(self.editor.cursor()), hitbox);
        if self.editor.text.is_some() {
            window.handle_input(&self.focus, ElementInputHandler::new(bounds, cx.entity()), cx);
        }
    }
}

fn write_clipboard(c: ClipboardData, cx: &mut App) {
    if let Some((svg, scene)) = &c.png_svg && let Some(png) = svg_to_png(svg, scene) {
        cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, png)));
        return;
    }
    if let Some(t) = c.text { cx.write_to_clipboard(ClipboardItem::new_string(t)); }
}

/// A copy as PNG: the SVG at 2×, the scene in its `tEXt` chunk.
fn svg_to_png(svg: &str, scene: &str) -> Option<Vec<u8>> {
    let tree = paint::svg_tree(svg.as_bytes())?;
    let s = tree.size();
    let (w, h) = ((s.width() * 2.).ceil() as u32, (s.height() * 2.).ceil() as u32);
    let mut pm = resvg::tiny_skia::Pixmap::new(w.max(1), h.max(1))?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(2., 2.), &mut pm.as_mut());
    let png = pm.encode_png().ok()?;
    board_model::encode::encode_png_metadata(&png, scene).ok().or(Some(png))
}

fn read_clipboard(cx: &mut App) -> ClipboardData {
    let mut data = ClipboardData::default();
    let Some(item) = cx.read_from_clipboard() else { return data };
    for e in item.entries() {
        match e {
            ClipboardEntry::String(s) => { if data.text.is_none() { data.text = Some(s.text().to_string()); } }
            ClipboardEntry::Image(i) => data.files.push((i.format.mime_type().to_string(), i.bytes.clone())),
            ClipboardEntry::ExternalPaths(p) => for path in p.paths() {
                if let Ok(bytes) = std::fs::read(path) {
                    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                    let mime = match ext.as_str() { "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "gif" => "image/gif", "webp" => "image/webp", "svg" => "image/svg+xml", "bmp" => "image/bmp", _ => continue };
                    data.files.push((mime.into(), bytes));
                }
            },
        }
    }
    data
}

impl Focusable for BoardView {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus.clone() }
}

impl Render for BoardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let canvas_el = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, cx| {
                this.update(cx, |v, cx| v.paint_canvas(bounds, &hitbox, window, cx));
                let h = hitbox.clone();
                window.on_mouse_event({ let this = this.clone(); move |ev: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && h.is_hovered(window) { this.update(cx, |v, cx| v.mouse_down(ev, window, cx)); }
                }});
                let h = hitbox.clone();
                window.on_mouse_event({ let this = this.clone(); move |ev: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble { let hov = h.is_hovered(window); this.update(cx, |v, cx| v.mouse_move(ev, hov, window, cx)); }
                }});
                window.on_mouse_event({ let this = this.clone(); move |ev: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble { this.update(cx, |v, cx| v.mouse_up(ev, window, cx)); }
                }});
                let h = hitbox.clone();
                window.on_mouse_event({ let this = this.clone(); move |ev: &ScrollEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && h.is_hovered(window) { this.update(cx, |v, cx| v.scroll(ev, window, cx)); }
                }});
                let h = hitbox;
                window.on_mouse_event({ let this = this.clone(); move |ev: &PinchEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && h.is_hovered(window) { this.update(cx, |v, cx| v.pinch(ev, window, cx)); }
                }});
            },
        ).size_full();
        let toast = self.toast.as_ref().map(|(t, _)| t.clone());
        div()
            .id("board")
            .key_context("Board")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .overflow_hidden()
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.key_down(ev, window, cx)))
            .on_key_up(cx.listener(|this, ev: &KeyUpEvent, window, cx| this.key_up(ev, window, cx)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| this.drop_files(paths, window, cx)))
            .on_modifiers_changed(cx.listener(|this, ev: &ModifiersChangedEvent, window, cx| this.send(Input::Modifiers(mods(&ev.modifiers)), window, cx)))
            .child(canvas_el)
            .children(chrome::render(self, window, cx))
            .children(menu::render(self, cx))
            .children(toast.map(|t| {
                div().absolute().bottom(px(64.)).left_0().right_0().flex().justify_center().child(
                    div().px_3().py_2().rounded_md().bg(gpui_kit::black().opacity(0.8)).text_color(gpui_kit::white()).text_sm().child(t))
            }))
    }
}
