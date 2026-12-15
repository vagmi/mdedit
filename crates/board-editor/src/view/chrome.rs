//! The board's minimal chrome on gpui-kit, in upstream's places: the tool
//! bar at the top centre (lock, hand, selection, the shapes, arrow, line,
//! pen, text, image, eraser, then frame, sticky note, lasso, laser), the
//! properties panel on the left while something is selected or a drawing
//! tool is active (upstream's `SelectedShapeActions` sections, each showing
//! `getFormValue`), and zoom and undo / redo at the bottom left. Everything
//! goes through `Editor`'s public inputs (`Input::Action`, `pick_tool`).
//! The rest of upstream's chrome (menus, the context menu, the full colour
//! and font pickers, help) is B6.

use super::BoardView;
use super::assets::icon;
use crate::Input;
use crate::action::{BoardAction, Layer, Tool};
use board_model::actions::{ColorTargetKind, get_form_value, resolve_color_target};
use board_model::consts::font_family;
use board_model::sticky::ColorProperty;
use board_model::types::{Element, ElementType, FillStyle, StrokeStyle, TextAlign};
use board_model::utils::{can_change_roundness, has_background, has_stroke_style, has_stroke_width};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(Default)]
pub struct Chrome {
    opacity: Option<(Entity<SliderState>, Subscription)>,
}

impl Chrome {
    pub fn close_popups(&mut self) {}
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

/// Upstream's quick picks (`DEFAULT_ELEMENT_STROKE_PICKS`, `…_BACKGROUND_PICKS`).
const STROKE_PICKS: [&str; 5] = ["#1e1e1e", "#e03131", "#2f9e44", "#1971c2", "#f08c00"];
const BACKGROUND_PICKS: [&str; 5] = ["transparent", "#ffc9c9", "#b2f2bb", "#a5d8ff", "#ffec99"];

fn tool_type(t: Tool) -> Option<ElementType> {
    Some(match t {
        Tool::Rectangle => ElementType::Rectangle, Tool::Diamond => ElementType::Diamond, Tool::Ellipse => ElementType::Ellipse,
        Tool::Arrow => ElementType::Arrow, Tool::Line => ElementType::Line, Tool::FreeDraw => ElementType::FreeDraw, Tool::Text => ElementType::Text,
        Tool::Frame => ElementType::Frame, Tool::StickyNote => ElementType::StickyNote, Tool::Image => ElementType::Image,
        _ => return None,
    })
}

fn panel() -> Div {
    div().occlude().p_1().rounded_lg().border_1()
}

pub fn render(me: &mut BoardView, window: &mut Window, cx: &mut Context<BoardView>) -> Vec<AnyElement> {
    let mut out = vec![toolbar(me, cx).into_any_element(), bottom(me, cx).into_any_element()];
    if let Some(p) = properties(me, window, cx) { out.push(p.into_any_element()); }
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

fn action_button(id: &str, name: &str, tip: &str, a: BoardAction, cx: &mut Context<BoardView>) -> Button {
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

fn swatch(id: String, color: &str, current: bool, a: BoardAction, cx: &mut Context<BoardView>) -> impl IntoElement {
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
        .on_click(cx.listener(move |this, _, window, cx| this.send(Input::Action(a.clone()), window, cx)))
}

fn section(title: &str, body: impl IntoElement, cx: &App) -> Div {
    v_flex().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child(title.to_string())).child(body)
}

/// A row of choices, the current one pressed.
fn choices<T: PartialEq + Copy + 'static>(id: &str, opts: &[(T, &str, &str)], current: Option<T>, make: impl Fn(T) -> BoardAction + 'static, cx: &mut Context<BoardView>) -> Div {
    let make = std::rc::Rc::new(make);
    let mut row = h_flex().gap_0p5();
    for (i, (v, name, tip)) in opts.iter().enumerate() {
        let (v, make) = (*v, make.clone());
        let b = Button::new(SharedString::from(format!("{id}-{i}")))
            .ghost().small().selected(current == Some(v)).tooltip(tip.to_string())
            .on_click(cx.listener(move |this, _, window, cx| this.send(Input::Action(make(v)), window, cx)));
        let b = if name.starts_with('#') { b.label(name.trim_start_matches('#').to_string()) } else { b.icon(Icon::empty().path(icon(name))) };
        row = row.child(b);
    }
    row
}

fn properties(me: &mut BoardView, window: &mut Window, cx: &mut Context<BoardView>) -> Option<impl IntoElement + use<>> {
    let ed = &me.editor;
    let tool = ed.tool();
    let tt = tool_type(tool);
    // the text being edited counts as selected (upstream keeps its panel up)
    let editing = ed.app.editing_text_element.as_deref().and_then(|id| ed.scene.get_non_deleted_element(id));
    let sel: Vec<Element> = match editing {
        Some(t) => vec![t.clone()],
        None => ed.selected_elements().into_iter().cloned().collect(),
    };
    if sel.is_empty() && tt.is_none() { return None; }
    let els = ed.elements();
    let a = &ed.app;
    let any = |p: fn(ElementType) -> bool| tt.is_some_and(p) || sel.iter().any(|e| p(e.ty()));
    let theme = cx.theme().clone();
    let mut col = v_flex().gap_3().w(px(184.)).p_2();

    // stroke and background colors
    let stroke = resolve_color_target(a, els, ColorProperty::Stroke);
    let mut row = h_flex().gap_1();
    for (i, c) in STROKE_PICKS.iter().enumerate() {
        row = row.child(swatch(format!("stroke-{i}"), c, stroke.current_value.eq_ignore_ascii_case(c), BoardAction::StrokeColor(c.to_string()), cx));
    }
    col = col.child(section("Stroke", row, cx));
    if any(has_background) {
        let bg = resolve_color_target(a, els, ColorProperty::Background);
        let mut row = h_flex().gap_1();
        for (i, c) in BACKGROUND_PICKS.iter().enumerate() {
            row = row.child(swatch(format!("bg-{i}"), c, bg.current_value.eq_ignore_ascii_case(c), BoardAction::BackgroundColor(c.to_string()), cx));
        }
        col = col.child(section("Background", row, cx));
        let fill = get_form_value(els, a, |e| Some(e.fill_style), |e| has_background(e.ty()), |_| Some(a.current_item_fill_style));
        let transparent = board_model::color::parse_color(&bg.current_value).is_none_or(|c| c.a == 0);
        if !transparent || bg.kind == ColorTargetKind::Mixed {
            col = col.child(section("Fill", choices("fill", &[(FillStyle::Hachure, "fill-hachure", "Hachure"), (FillStyle::CrossHatch, "fill-cross-hatch", "Cross-hatch"), (FillStyle::Solid, "fill-solid", "Solid")], fill, BoardAction::FillStyle, cx), cx));
        }
    }
    if any(has_stroke_width) {
        let w = get_form_value(els, a, |e| Some(e.stroke_width), |e| has_stroke_width(e.ty()), |_| Some(a.current_item_stroke_width(tool == Tool::FreeDraw)));
        let freedraw = tool == Tool::FreeDraw || sel.iter().all(|e| e.is_freedraw()) && !sel.is_empty();
        let ws = if freedraw { board_model::consts::FREEDRAW_STROKE_WIDTH } else { board_model::consts::STROKE_WIDTH };
        col = col.child(section("Stroke width", choices("width", &[(ws[0], "stroke-width-base", "Thin"), (ws[1], "stroke-width-bold", "Bold"), (ws[2], "stroke-width-extra-bold", "Extra bold")], w, BoardAction::StrokeWidth, cx), cx));
    }
    if any(has_stroke_style) {
        let s = get_form_value(els, a, |e| Some(e.stroke_style), |e| has_stroke_style(e.ty()), |_| Some(a.current_item_stroke_style));
        col = col.child(section("Stroke style", choices("style", &[(StrokeStyle::Solid, "stroke-width-base", "Solid"), (StrokeStyle::Dashed, "stroke-style-dashed", "Dashed"), (StrokeStyle::Dotted, "stroke-style-dotted", "Dotted")], s, BoardAction::StrokeStyle, cx), cx));
        let r = get_form_value(els, a, |e| Some(e.roughness), |e| has_stroke_style(e.ty()), |_| Some(a.current_item_roughness));
        col = col.child(section("Sloppiness", choices("rough", &[(0., "sloppiness-architect", "Architect"), (1., "sloppiness-artist", "Artist"), (2., "sloppiness-cartoonist", "Cartoonist")], r, BoardAction::Roughness, cx), cx));
    }
    if any(can_change_roundness) {
        let round = get_form_value(els, a, |e| Some(e.roundness.is_some()), |e| can_change_roundness(e.ty()), |_| Some(a.current_item_roundness == board_model::app_state::StrokeRoundness::Round));
        col = col.child(section("Edges", choices("edges", &[(false, "edge-sharp", "Sharp"), (true, "edge-round", "Round")], round, BoardAction::Roundness, cx), cx));
    }
    let text_like = tool == Tool::Text || sel.iter().any(|e| e.is_text() || e.bound_text_id().is_some());
    if text_like {
        let scene = &ed.scene;
        fn text_of<'a>(e: &'a Element, scene: &'a board_model::scene::Scene) -> Option<&'a Element> { if e.is_text() { Some(e) } else { e.bound_text_id().and_then(|id| scene.get_element(id)) } }
        let font_of = |e: &Element| text_of(e, scene).and_then(|t| t.text()).cloned();
        let fam = get_form_value(els, a, |e| font_of(e).map(|t| t.font_family), |e| font_of(e).is_some(), |_| Some(a.current_item_font_family));
        col = col.child(section("Font family", choices("family", &[(font_family::EXCALIFONT, "font-family-normal", "Hand-drawn"), (font_family::NUNITO, "font-family-heading", "Normal"), (font_family::COMIC_SHANNS, "font-family-code", "Code")], fam, BoardAction::FontFamily, cx), cx));
        let size = get_form_value(els, a, |e| font_of(e).map(|t| t.font_size), |e| font_of(e).is_some(), |_| Some(a.current_item_font_size));
        col = col.child(section("Font size", choices("size", &[(16., "font-size-small", "Small"), (20., "font-size-medium", "Medium"), (28., "font-size-large", "Large"), (36., "font-size-extra-large", "Extra large")], size, BoardAction::FontSize, cx), cx));
        let align = get_form_value(els, a, |e| font_of(e).map(|t| t.text_align), |e| font_of(e).is_some(), |_| Some(a.current_item_text_align));
        col = col.child(section("Text align", choices("align", &[(TextAlign::Left, "text-align-left", "Left"), (TextAlign::Center, "text-align-center", "Center"), (TextAlign::Right, "text-align-right", "Right")], align, BoardAction::TextAlign, cx), cx));
    }
    // opacity
    let op = get_form_value(els, a, |e| Some(e.opacity), |_| true, |_| Some(a.current_item_opacity)).unwrap_or(100.);
    let slider = me.chrome.opacity.get_or_insert_with(|| {
        let s = cx.new(|_| SliderState::new().min(0.).max(100.).step(10.).default_value(op as f32));
        let sub = cx.subscribe_in(&s, window, |this: &mut BoardView, _, ev: &SliderEvent, window, cx| match ev {
            SliderEvent::Change(SliderValue::Single(v)) => {
                if !this.editor.sliding() { this.editor.begin_slider(); }
                this.send(Input::Action(BoardAction::Opacity(*v as f64)), window, cx);
            }
            SliderEvent::Release(SliderValue::Single(v)) => {
                this.send(Input::Action(BoardAction::Opacity(*v as f64)), window, cx);
                let fx = this.editor.end_slider();
                this.apply(fx, window, cx);
            }
            _ => {}
        });
        (s, sub)
    }).0.clone();
    if !me.editor.sliding() { slider.update(cx, |s, cx| s.set_value(op as f32, window, cx)); }
    col = col.child(section(&format!("Opacity {}", op.round()), Slider::new(&slider), cx));
    if !sel.is_empty() && editing.is_none() {
        let layers = h_flex().gap_0p5()
            .child(action_button("send-back", "send-to-back", "Send to back", BoardAction::Layer(Layer::Back), cx))
            .child(action_button("send-backward", "send-backward", "Send backward — ⌘[", BoardAction::Layer(Layer::Backward), cx))
            .child(action_button("bring-forward", "bring-forward", "Bring forward — ⌘]", BoardAction::Layer(Layer::Forward), cx))
            .child(action_button("bring-front", "bring-to-front", "Bring to front", BoardAction::Layer(Layer::Front), cx));
        col = col.child(section("Layers", layers, cx));
        let actions = h_flex().gap_0p5()
            .child(action_button("duplicate", "duplicate", "Duplicate — ⌘D", BoardAction::Duplicate, cx))
            .child(action_button("delete", "trash", "Delete", BoardAction::Delete, cx))
            .child(action_button("group", "group", "Group selection — ⌘G", BoardAction::Group, cx))
            .child(action_button("ungroup", "ungroup", "Ungroup — ⇧⌘G", BoardAction::Ungroup, cx));
        col = col.child(section("Actions", actions, cx));
    }
    Some(div().absolute().top(px(76.)).left(px(16.)).child(
        div().id("board-properties").occlude().rounded_lg().border_1().bg(theme.background).border_color(theme.border).shadow_md()
            .max_h(px(560.)).overflow_y_scroll().child(col)))
}
