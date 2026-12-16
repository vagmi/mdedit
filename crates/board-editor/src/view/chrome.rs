//! The board's chrome on gpui-kit, in upstream's places: the tool bar at the
//! top centre (lock, hand, selection, the shapes, arrow, line, pen, text,
//! image, eraser, then frame, sticky note, lasso, laser), the properties
//! panel on the left (`panel`), and zoom and undo / redo at the bottom left.
//! Everything goes through `Editor`'s public inputs (`Input::Action`,
//! `pick_tool`).

use super::BoardView;
use super::assets::icon;
use crate::Input;
use crate::action::{BoardAction, Tool};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(Default)]
pub struct Chrome {
    pub panel: super::panel::Panel,
    /// The pointer is over the properties panel (its triggers toggle their popups).
    pub panel_hovered: std::rc::Rc<std::cell::Cell<bool>>,
}

const TOOLS: &[(Tool, &str, &str)] = &[
    (Tool::Hand, "hand", "Hand (panning tool) — H"),
    (Tool::Selection, "selection", "Selection — V or 1"),
    (Tool::Rectangle, "rectangle", "Rectangle — R or 2"),
    (Tool::Diamond, "diamond", "Diamond — D or 3"),
    (Tool::Ellipse, "ellipse", "Ellipse — O or 4"),
    (Tool::Arrow, "arrow", "Arrow — A or 5"),
    (Tool::Line, "line", "Line — L or 6"),
    (Tool::FreeDraw, "freedraw", "Draw — P or 7"),
    (Tool::Text, "text", "Text — T or 8"),
    (Tool::Image, "image", "Insert image — 9"),
    (Tool::Eraser, "eraser", "Eraser — E or 0"),
];
const MORE: &[(Tool, &str, &str)] = &[
    (Tool::Frame, "frame", "Frame tool — F"),
    (Tool::StickyNote, "sticky-note", "Sticky note — N"),
    (Tool::Lasso, "lasso", "Lasso selection"),
    (Tool::Laser, "laser", "Laser pointer — K"),
];

fn panel() -> Div {
    div().occlude().p_1().rounded_lg().border_1()
}

pub fn render(me: &mut BoardView, window: &mut Window, cx: &mut Context<BoardView>) -> Vec<AnyElement> {
    // view mode has no tool bar (`LayerUI`: `!viewModeEnabled`)
    let mut out = vec![bottom(me, cx).into_any_element()];
    if !me.editor.app.view_mode_enabled { out.push(toolbar(me, cx).into_any_element()); }
    out.extend(super::panel::render(me, window, cx));
    out
}

fn tool_button(me: &BoardView, t: Tool, name: &str, tip: &str, cx: &mut Context<BoardView>) -> Button {
    Button::new(SharedString::from(format!("tool-{name}")))
        .icon(Icon::empty().path(icon(name)))
        .ghost()
        .small()
        .selected(me.editor.tool() == t)
        .tooltip(tip.to_string())
        .on_click(cx.listener(move |this, _, window, cx| {
            let fx = this.editor.pick_tool(t);
            this.apply(fx, window, cx);
            window.focus(&this.focus, cx);
        }))
}

pub(super) fn action_button(id: &str, name: &str, tip: &str, a: BoardAction, cx: &mut Context<BoardView>) -> Button {
    Button::new(SharedString::from(id.to_string()))
        .icon(Icon::empty().path(icon(name)))
        .ghost()
        .small()
        .tooltip(tip.to_string())
        .on_click(cx.listener(move |this, _, window, cx| this.send(Input::Action(a.clone()), window, cx)))
}

fn toolbar(me: &BoardView, cx: &mut Context<BoardView>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let locked = me.editor.tool_locked();
    let lock = Button::new("tool-lock")
        .icon(Icon::empty().path(icon(if locked { "locked" } else { "unlocked" })))
        .ghost().small().selected(locked)
        .tooltip("Keep selected tool active after drawing — Q")
        .on_click(cx.listener(|this, _, window, cx| this.send(Input::Action(BoardAction::ToggleToolLock), window, cx)));
    let border = theme.border;
    let sep = || div().w(px(1.)).h(px(20.)).mx_1().bg(border);
    let mut row = h_flex().gap_0p5().items_center().child(lock).child(sep());
    for (t, n, tip) in TOOLS { row = row.child(tool_button(me, *t, n, tip, cx)); }
    row = row.child(sep());
    for (t, n, tip) in MORE { row = row.child(tool_button(me, *t, n, tip, cx)); }
    div().absolute().top(px(16.)).left_0().right_0().flex().justify_center().child(
        panel().bg(theme.background).border_color(theme.border).shadow_md().child(row))
}

fn bottom(me: &BoardView, cx: &mut Context<BoardView>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let zoom = format!("{}%", (me.editor.app.zoom * 100.).round());
    let zooms = h_flex().gap_0p5().items_center()
        .child(action_button("zoom-out", "zoom-out", "Zoom out — ⌘-", BoardAction::ZoomOut, cx))
        .child(Button::new("zoom-reset").label(zoom).ghost().small().tooltip("Reset zoom — ⌘0")
            .on_click(cx.listener(|this, _, window, cx| this.send(Input::Action(BoardAction::ResetZoom), window, cx))))
        .child(action_button("zoom-in", "zoom-in", "Zoom in — ⌘+", BoardAction::ZoomIn, cx));
    let undo = action_button("undo", "undo", "Undo — ⌘Z", BoardAction::Undo, cx).disabled(!me.editor.can_undo());
    let redo = action_button("redo", "redo", "Redo — ⇧⌘Z", BoardAction::Redo, cx).disabled(!me.editor.can_redo());
    div().absolute().bottom(px(16.)).left(px(16.)).flex().gap_2()
        .child(panel().bg(theme.background).border_color(theme.border).child(zooms))
        .child(panel().bg(theme.background).border_color(theme.border).child(h_flex().gap_0p5().child(undo).child(redo)))
}

pub(super) fn swatch(id: String, color: &str, current: bool, a: BoardAction, cx: &mut Context<BoardView>) -> impl IntoElement {
    let c = board_model::color::parse_color(color).unwrap_or(board_model::color::Rgba::TRANSPARENT);
    let fillc = super::paint::hsla(c, 1.);
    let ring = cx.theme().primary;
    let border = cx.theme().border;
    div().id(SharedString::from(id)).size(px(22.)).rounded(px(4.)).border_1()
        .border_color(if current { ring } else { border })
        .when(current, |d| d.border_2())
        .bg(fillc)
        .when(c.a == 0, |d| d.child(div().size_full().flex().items_center().justify_center().text_xs().text_color(border).child("⁄")))
        .cursor_pointer()
        .tooltip({ let tip = format!("{} {}", super::colors::name(color), color); move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx) })
        .on_click(cx.listener(move |this, _, window, cx| this.send(Input::Action(a.clone()), window, cx)))
}

pub(super) fn section(title: &str, body: impl IntoElement, cx: &App) -> Div {
    v_flex().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child(title.to_string())).child(body)
}

