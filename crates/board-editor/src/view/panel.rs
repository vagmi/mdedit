//! The properties panel (upstream `SelectedShapeActions`, after quiet-md's
//! `chrome/properties.rs`): on the left while something is selected, a text
//! is edited or a drawing tool is active. Its sections are upstream's, each
//! shown when upstream shows it (`Show`) and set to `getFormValue` (mixed
//! values show nothing pressed). Its popups open beside it: the color picker
//! (the palette at the active shade, the hue's shades, a hex field), the
//! font list (hovering previews, as upstream) and the arrowhead pickers.
//!
//! Differs: no keyboard inside the popups (upstream's `IconPicker` and color
//! picker hotkeys), no custom-color row or top-pick drag and drop, no eye
//! dropper.

use super::BoardView;
use super::assets::icon;
use super::chrome::{action_button, section, swatch};
use super::colors;
use crate::Input;
use crate::action::{BoardAction, End, Layer, Tool};
use board_model::actions::{
    ColorTargetKind, align_actions_predicate, can_group, can_ungroup, get_form_value, get_stroke_width_key_for_element, has_legacy_roundness, resolve_color_target,
    show_polygon_toggle,
};
use board_model::align::{Axis, Position};
use board_model::app_state::{AppState, ArrowType, StrokeRoundness, StrokeWidthKey, ToolType};
use board_model::consts::{FONT_SIZES, STROKE_WIDTH, font_family};
use board_model::selection::{SelectedOpts, get_selected_elements, get_target_elements, show_selected_shape_actions};
use board_model::sticky::{ColorProperty, get_base_font_size, get_color_target_element};
use board_model::text::{should_allow_vertical_align, supports_horizontal_align};
use board_model::types::{Arrowhead, Element, ElementType, FillStyle, StrokeStyle, StrokeVariability, TextAlign, VerticalAlign};
use board_model::utils::*;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input as TextInput, InputEvent, InputState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use gpui_kit::component::{ActiveTheme as _, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// The panel's place and width.
const LEFT: f32 = 16.;
const TOP: f32 = 76.;
const WIDTH: f32 = 200.;

/// A popup beside the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pop { Stroke, Background, Font, Head(End) }

#[derive(Default)]
pub struct Panel {
    opacity: Option<(Entity<SliderState>, Subscription)>,
    pub pop: Option<Pop>,
    /// The color picker's hex field, while it's open.
    hex: Option<(Entity<InputState>, Subscription)>,
    /// The color the hex field last showed.
    hex_for: Option<String>,
}

/// Opens `p` (or shuts the popup when `p` is the open one or None). The font
/// list caches the elements for its previews while open (`font_list_opened`).
pub fn set_pop(me: &mut BoardView, p: Option<Pop>, window: &mut Window, cx: &mut Context<BoardView>) {
    let old = me.chrome.panel.pop;
    let p = if p == old { None } else { p };
    if old == p { return; }
    if old == Some(Pop::Font) { let fx = me.editor.font_list_closed(); me.apply(fx, window, cx); }
    if p == Some(Pop::Font) { me.editor.font_list_opened(); }
    me.chrome.panel.hex = None;
    me.chrome.panel.hex_for = None;
    if let Some(Pop::Stroke | Pop::Background) = p {
        let state = cx.new(|cx| InputState::new(window, cx));
        let prop = p;
        let sub = cx.subscribe_in(&state, window, move |this: &mut BoardView, s, ev: &InputEvent, window, cx| {
            if !matches!(ev, InputEvent::Change | InputEvent::PressEnter { .. }) { return; }
            let Some(c) = colors::normalize_input(&s.read(cx).value()) else { return };
            let a = if prop == Some(Pop::Stroke) { BoardAction::StrokeColor(c) } else { BoardAction::BackgroundColor(c) };
            this.send(Input::Action(a), window, cx);
            if matches!(ev, InputEvent::PressEnter { .. }) { set_pop(this, None, window, cx); window.focus(&this.focus, cx); }
        });
        me.chrome.panel.hex = Some((state, sub));
    }
    me.chrome.panel.pop = p;
    cx.notify();
}

/// Which sections show (`SelectedShapeActions`).
#[derive(Clone, Copy, Default)]
struct Show {
    extra: bool,
    stroke_color: bool,
    background_color: bool,
    fill: bool,
    stroke_width: bool,
    stroke_style: bool,
    freedraw_mode: bool,
    sloppiness: bool,
    roundness: bool,
    arrow_type: bool,
    arrowheads: bool,
    text: bool,
    text_align: bool,
    vertical_align: bool,
    layers: bool,
    align: bool,
    distribute: bool,
    crop_editor: bool,
    line_editor: bool,
    link: bool,
}

fn tool_type(t: ToolType) -> Option<ElementType> {
    Some(match t {
        ToolType::Rectangle => ElementType::Rectangle, ToolType::Diamond => ElementType::Diamond, ToolType::Ellipse => ElementType::Ellipse,
        ToolType::Arrow => ElementType::Arrow, ToolType::Line => ElementType::Line, ToolType::FreeDraw => ElementType::FreeDraw, ToolType::Text => ElementType::Text,
        ToolType::Frame => ElementType::Frame, ToolType::StickyNote => ElementType::StickyNote, ToolType::Image => ElementType::Image,
        ToolType::Embeddable => ElementType::Embeddable,
        _ => return None,
    })
}

fn show(tool: Tool, a: &AppState, elements: &[Element], targets: &[&Element], line_editing: bool) -> Show {
    let tt = tool_type(a.active_tool.ty);
    let for_tool_or_sel = |p: fn(ElementType) -> bool| tt.is_some_and(p) || targets.iter().any(|e| p(e.ty()));
    let map = array_to_map(elements);
    let single = targets.len() == 1;
    let single_container = targets.len() == 2 && (targets[0].has_bound_text() || targets[1].has_bound_text());
    // canChangeStrokeColor: one common type that isn't an image or a frame
    let common = targets.first().map(|e| e.ty()).filter(|t| targets.iter().all(|e| e.ty() == *t));
    let stroke_color = (tt.is_some_and(has_stroke_color) && !matches!(common, Some(ElementType::Image | ElementType::Frame | ElementType::MagicFrame)))
        || targets.iter().any(|e| has_stroke_color(e.ty()));
    let background_color = tt.is_some_and(has_background) || targets.iter().any(|e| has_background(get_color_target_element(e, ColorProperty::Background, &map).ty()));
    let freedraw_sel = get_selected_elements(elements, &a.selected_element_ids, SelectedOpts::default()).iter().any(|e| e.is_freedraw());
    Show {
        extra: !targets.is_empty() && a.editing_text_element.is_none(),
        stroke_color,
        background_color,
        fill: (tt.is_some_and(has_fill_style) && !is_transparent(&a.current_item_background_color)) || targets.iter().any(|e| has_fill_style(e.ty()) && !is_transparent(&e.background_color)),
        stroke_width: for_tool_or_sel(has_stroke_width),
        stroke_style: for_tool_or_sel(has_stroke_style),
        freedraw_mode: for_tool_or_sel(has_freedraw_mode),
        sloppiness: for_tool_or_sel(has_roughness),
        roundness: for_tool_or_sel(can_change_roundness),
        arrow_type: for_tool_or_sel(tool_is_arrow),
        arrowheads: for_tool_or_sel(can_have_arrowheads),
        text: tool == Tool::Text || targets.iter().any(|e| e.is_text()),
        text_align: tool == Tool::Text || supports_horizontal_align(targets, &map),
        vertical_align: should_allow_vertical_align(targets, &map),
        layers: (tool != Tool::FreeDraw && tool != Tool::Autoshape && !targets.iter().any(|e| e.is_freedraw())) || freedraw_sel,
        align: !single_container && align_actions_predicate(elements, a),
        distribute: targets.len() > 2,
        crop_editor: a.cropping_element_id.is_none() && single && targets[0].is_image(),
        line_editor: !line_editing && single && targets[0].is_linear() && !targets[0].is_elbow_arrow(),
        link: single || single_container,
    }
}

fn arrowhead_icon(h: Option<Arrowhead>) -> String { format!("arrowhead-{}", h.map_or("none", |h| h.as_str())) }

fn arrowhead_label(h: Option<Arrowhead>) -> &'static str {
    use Arrowhead::*;
    match h {
        None => "None",
        Some(Arrow) => "Arrow",
        Some(Bar) => "Bar",
        Some(Circle) => "Circle",
        Some(CircleOutline) => "Circle (outline)",
        Some(Triangle) => "Triangle",
        Some(TriangleOutline) => "Triangle (outline)",
        Some(Diamond) => "Diamond",
        Some(DiamondOutline) => "Diamond (outline)",
        Some(CardinalityOne) => "Cardinality (one)",
        Some(CardinalityMany) => "Cardinality (many)",
        Some(CardinalityOneOrMany) => "Cardinality (one or many)",
        Some(CardinalityExactlyOne) => "Cardinality (exactly one)",
        Some(CardinalityZeroOrOne) => "Cardinality (zero or one)",
        Some(CardinalityZeroOrMany) => "Cardinality (zero or many)",
    }
}

/// `getArrowheadOptions`, in rows: the common four, the other shapes, the
/// cardinalities.
const HEADS: [&[Option<Arrowhead>]; 3] = {
    use Arrowhead::*;
    [
        &[None, Some(Arrow), Some(Triangle), Some(TriangleOutline), Some(Bar)],
        &[Some(Circle), Some(CircleOutline), Some(Diamond), Some(DiamondOutline)],
        &[Some(CardinalityOne), Some(CardinalityMany), Some(CardinalityOneOrMany), Some(CardinalityExactlyOne), Some(CardinalityZeroOrOne), Some(CardinalityZeroOrMany)],
    ]
};

/// The start picker shows the icons flipped (`getArrowheadOptions(!isRTL)`).
fn head_glyph(h: Option<Arrowhead>, start: bool, fg: Hsla) -> Svg {
    let g = svg().path(icon(&arrowhead_icon(h))).w(px(28.)).h(px(16.)).flex_none().text_color(fg);
    if start { g.with_transformation(Transformation::scale(size(-1., 1.))) } else { g }
}

/// `FONT_FAMILY` names.
pub fn font_name(f: u32) -> &'static str {
    match f {
        font_family::VIRGIL => "Virgil", font_family::HELVETICA => "Helvetica", font_family::CASCADIA => "Cascadia", font_family::EXCALIFONT => "Excalifont",
        font_family::NUNITO => "Nunito", font_family::LILITA_ONE => "Lilita One", font_family::COMIC_SHANNS => "Comic Shanns", font_family::LIBERATION_SANS => "Liberation Sans",
        _ => "Assistant",
    }
}

fn font_deprecated(f: u32) -> bool { matches!(f, font_family::CASCADIA | font_family::HELVETICA | font_family::VIRGIL) }

/// `FontPickerList`'s fonts: those in the scene (deprecated ones too), then
/// the rest but the deprecated, each by name.
fn font_lists(used: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let mut all = [font_family::COMIC_SHANNS, font_family::EXCALIFONT, font_family::LILITA_ONE, font_family::NUNITO, font_family::CASCADIA, font_family::HELVETICA, font_family::VIRGIL];
    all.sort_by_key(|f| font_name(*f).to_lowercase());
    let scene = all.iter().copied().filter(|f| used.contains(f)).collect();
    let rest = all.iter().copied().filter(|f| !used.contains(f) && !font_deprecated(*f)).collect();
    (scene, rest)
}

/// The panel's values (`getFormValue` for each section).
struct Model {
    s: Show,
    stroke_kind: ColorTargetKind,
    bg_kind: ColorTargetKind,
    stroke: Option<String>,
    background: Option<String>,
    fill: Option<FillStyle>,
    width: Option<StrokeWidthKey>,
    style: Option<StrokeStyle>,
    rough: Option<i64>,
    freedraw_mode: StrokeVariability,
    round: Option<StrokeRoundness>,
    polygon: bool,
    arrow_type: Option<ArrowType>,
    start_head: Option<Option<Arrowhead>>,
    end_head: Option<Option<Arrowhead>>,
    family: Option<u32>,
    font_size: Option<f64>,
    align: Option<TextAlign>,
    valign: Option<VerticalAlign>,
    opacity: Option<f64>,
    zigzag: bool,
    all_hachure: bool,
    can_group: bool,
    can_ungroup: bool,
    editing_arrow: bool,
    linked: bool,
    embeddable: bool,
    /// The scene's font families, for the font list.
    families: Vec<u32>,
}

fn model(me: &BoardView) -> Option<Model> {
    let ed = &me.editor;
    let (a, elements, tool) = (&ed.app, ed.elements(), ed.tool());
    if a.zen_mode_enabled || a.view_mode_enabled { return None; }
    if !show_selected_shape_actions(a, elements) { return None; }
    let targets = get_target_elements(elements, a);
    let s = show(tool, a, elements, &targets, ed.linear.as_ref().is_some_and(|l| l.is_editing));
    let stroke_target = resolve_color_target(a, elements, ColorProperty::Stroke);
    let bg_target = resolve_color_target(a, elements, ColorProperty::Background);
    let stroke = get_form_value(elements, a, |e| has_stroke_color(e.ty()).then(|| e.stroke_color.clone()), |e| has_stroke_color(e.ty()), |sel| (!sel).then(|| stroke_target.current_value.clone()));
    let background = get_form_value(elements, a, |e| has_background(e.ty()).then(|| e.background_color.clone()), |e| has_background(e.ty()), |sel| (!sel).then(|| bg_target.current_value.clone()));
    let fill = get_form_value(elements, a, |e| has_fill_style(e.ty()).then_some(e.fill_style), |e| has_fill_style(e.ty()), |sel| (!sel).then_some(a.current_item_fill_style));
    let width = get_form_value(elements, a, |e| if has_stroke_width(e.ty()) { get_stroke_width_key_for_element(e) } else { None }, |e| has_stroke_width(e.ty()), |sel| (!sel).then_some(a.current_item_stroke_width_key));
    let style = get_form_value(elements, a, |e| has_stroke_style(e.ty()).then_some(e.stroke_style), |e| has_stroke_style(e.ty()), |sel| (!sel).then_some(a.current_item_stroke_style));
    let rough = get_form_value(elements, a, |e| Some(e.roughness.round() as i64), |_| true, |sel| (!sel).then_some(a.current_item_roughness.round() as i64));
    // legacy roundness anywhere in the targets shows as mixed (`hasLegacyRoundness`)
    let legacy = has_legacy_roundness(&targets);
    let round = get_form_value(elements, a, |e| if legacy { None } else { Some(if e.roundness.is_some() { StrokeRoundness::Round } else { StrokeRoundness::Sharp }) }, |e| !e.is_arrow() && can_change_roundness(e.ty()), |sel| (!sel).then_some(a.current_item_roundness));
    let freedraw_mode = get_form_value(elements, a, |e| e.freedraw().map(|f| f.stroke_options.variability), |e| e.is_freedraw(), |sel| (!sel).then_some(a.current_item_stroke_variability)).unwrap_or(a.current_item_stroke_variability);
    let arrow_type = get_form_value(elements, a, |e| e.is_arrow().then(|| if e.is_elbow_arrow() { ArrowType::Elbow } else if e.roundness.is_some() { ArrowType::Round } else { ArrowType::Sharp }), |e| e.is_arrow(), |sel| (!sel).then_some(a.current_item_arrow_type));
    let head = |start: bool| {
        let cur = if start { a.current_item_start_arrowhead } else { a.current_item_end_arrowhead };
        get_form_value(elements, a, |e| if e.is_linear() && can_have_arrowheads(e.ty()) { Some(e.linear().and_then(|l| if start { l.start_arrowhead } else { l.end_arrowhead })) } else { Some(cur) }, |_| true, |sel| (!sel).then_some(cur))
    };
    // text values come from the text itself or a container's label
    let map = array_to_map(elements);
    let text_of = |e: &Element| -> Option<Element> { if e.is_text() { Some(e.clone()) } else { e.bound_text_id().and_then(|id| ed.scene.get_element(id)).cloned() } };
    let has_text = |e: &Element| e.is_text() || e.has_bound_text();
    let family = get_form_value(elements, a, |e| text_of(e).and_then(|t| t.text().map(|t| t.font_family)), has_text, |sel| (!sel).then_some(a.current_item_font_family));
    // a note's label shows the size picked, not the one it shrank to (`getBaseFontSize`)
    let font_size = get_form_value(elements, a, |e| text_of(e).map(|t| get_base_font_size(&t, &map)), has_text, |sel| (!sel).then_some(a.current_item_font_size));
    let align = get_form_value(elements, a, |e| text_of(e).and_then(|t| t.text().map(|t| t.text_align)), has_text, |sel| (!sel).then_some(a.current_item_text_align));
    let valign = get_form_value(elements, a, |e| text_of(e).and_then(|t| t.text().map(|t| t.vertical_align)), has_text, |sel| (!sel).then_some(VerticalAlign::Middle));
    let opacity = get_form_value(elements, a, |e| Some(e.opacity), |_| true, |sel| (!sel).then_some(a.current_item_opacity));
    // the first fill option is hachure, or zigzag when all are
    let fills: Vec<FillStyle> = if s.fill { get_selected_elements(elements, &a.selected_element_ids, SelectedOpts::default()).iter().filter(|e| has_fill_style(e.ty())).map(|e| e.fill_style).collect() } else { vec![] };
    let sel = ed.selected_elements();
    Some(Model {
        stroke_kind: stroke_target.kind, bg_kind: bg_target.kind, stroke, background, fill, width, style, rough, freedraw_mode, round,
        polygon: show_polygon_toggle(elements, a), arrow_type, start_head: head(true), end_head: head(false),
        family, font_size, align, valign, opacity,
        zigzag: !fills.is_empty() && fills.iter().all(|f| *f == FillStyle::Zigzag),
        all_hachure: fills.iter().all(|f| *f == FillStyle::Hachure),
        can_group: s.extra && can_group(elements, a),
        can_ungroup: s.extra && can_ungroup(a),
        editing_arrow: targets.first().is_some_and(|e| e.is_arrow()),
        linked: sel.len() == 1 && sel[0].link.as_deref().is_some_and(|l| !l.is_empty()),
        embeddable: sel.first().is_some_and(|e| e.ty() == ElementType::Embeddable),
        families: elements.iter().filter(|e| !e.is_deleted).filter_map(|e| e.text().map(|t| t.font_family)).collect(),
        s,
    })
}

/// A choice: its icon, pressed when it's the current value.
fn opt(id: impl Into<ElementId>, name: &str, on: bool, tip: &str, a: BoardAction, cx: &mut Context<BoardView>) -> Button {
    Button::new(id).icon(gpui_kit::component::Icon::empty().path(icon(name))).ghost().small().selected(on).tooltip(tip.to_string())
        .on_click(cx.listener(move |this, _, window, cx| this.send(Input::Action(a.clone()), window, cx)))
}

fn row(items: impl IntoIterator<Item = impl IntoElement>) -> Div { h_flex().gap_0p5().flex_wrap().children(items) }

/// The trigger beside the top picks: the current color (mixed shows empty),
/// opening the picker.
fn color_trigger(id: &str, current: Option<&str>, p: Pop, open: bool, cx: &mut Context<BoardView>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let c = current.and_then(board_model::color::parse_color);
    div().id(SharedString::from(id.to_string())).size(px(24.)).rounded(px(4.)).border_1()
        .border_color(if open { theme.primary } else { theme.border })
        .when_some(c, |d, c| d.bg(super::paint::hsla(c, 1.)))
        .when(c.is_none_or(|c| c.a == 0), |d| d.child(div().size_full().flex().items_center().justify_center().text_xs().text_color(theme.muted_foreground).child(if c.is_none() { "?" } else { "⁄" })))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, window, cx| set_pop(this, Some(p), window, cx)))
}

fn color_section(title: &str, id: &str, current: Option<&str>, picks: &[&str], p: Pop, make: fn(String) -> BoardAction, open: bool, cx: &mut Context<BoardView>) -> Div {
    let border = cx.theme().border;
    let mut r = h_flex().gap_1().items_center();
    for (i, c) in picks.iter().enumerate() {
        let on = current.is_some_and(|v| v.eq_ignore_ascii_case(c));
        r = r.child(swatch(format!("{id}-{i}"), c, on, make(c.to_string()), cx));
    }
    r = r.child(div().w(px(1.)).h(px(20.)).mx_0p5().bg(border)).child(color_trigger(&format!("{id}-more"), current, p, open, cx));
    section(title, r, cx)
}

pub fn render(me: &mut BoardView, window: &mut Window, cx: &mut Context<BoardView>) -> Vec<AnyElement> {
    let Some(m) = model(me) else {
        if me.chrome.panel.pop.take() == Some(Pop::Font) { let _ = me.editor.font_list_closed(); }
        me.chrome.panel.hex = None;
        return vec![];
    };
    let Model { s, stroke_kind, bg_kind, .. } = m;
    let pop = me.chrome.panel.pop;
    let theme = cx.theme().clone();
    let fg = theme.foreground;
    let mut col = v_flex().gap_3().w(px(WIDTH)).p_2();

    if s.stroke_color {
        let title = if stroke_kind == ColorTargetKind::Sticky { "Text color" } else { "Stroke" };
        col = col.child(color_section(title, "stroke", m.stroke.as_deref(), &colors::STROKE_PICKS, Pop::Stroke, BoardAction::StrokeColor, pop == Some(Pop::Stroke), cx));
    }
    if s.background_color {
        let picks: &[&str] = if bg_kind == ColorTargetKind::Sticky { &colors::STICKY_BACKGROUND_PICKS } else { &colors::BACKGROUND_PICKS };
        col = col.child(color_section("Background", "bg", m.background.as_deref(), picks, Pop::Background, BoardAction::BackgroundColor, pop == Some(Pop::Background), cx));
    }
    if s.fill {
        let (zigzag, all_hachure) = (m.zigzag, m.all_hachure);
        let first_tip = format!("{} ({}-Click)", if zigzag { "Zigzag" } else { "Hachure" }, if cfg!(target_os = "macos") { "Option" } else { "Alt" });
        let first = Button::new("fill-0").icon(gpui_kit::component::Icon::empty().path(icon(if zigzag { "fill-zigzag" } else { "fill-hachure" })))
            .ghost().small().selected(zigzag || m.fill == Some(FillStyle::Hachure)).tooltip(first_tip)
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                let f = if ev.modifiers().alt && all_hachure { FillStyle::Zigzag } else { FillStyle::Hachure };
                this.send(Input::Action(BoardAction::FillStyle(f)), window, cx)
            }));
        col = col.child(section("Fill", row([
            first,
            opt("fill-1", "fill-cross-hatch", m.fill == Some(FillStyle::CrossHatch), "Cross-hatch", BoardAction::FillStyle(FillStyle::CrossHatch), cx),
            opt("fill-2", "fill-solid", m.fill == Some(FillStyle::Solid), "Solid", BoardAction::FillStyle(FillStyle::Solid), cx),
        ]), cx));
    }
    if s.stroke_width {
        let o = |k: StrokeWidthKey, i: usize, ic: &str, tip: &str, cx: &mut Context<BoardView>| opt(("width", i), ic, m.width == Some(k), tip, BoardAction::StrokeWidth(STROKE_WIDTH[i]), cx);
        col = col.child(section("Stroke width", row([
            o(StrokeWidthKey::Thin, 0, "stroke-width-base", "Thin", cx),
            o(StrokeWidthKey::Medium, 1, "stroke-width-bold", "Bold", cx),
            o(StrokeWidthKey::Bold, 2, "stroke-width-extra-bold", "Extra bold", cx),
        ]), cx));
    }
    if s.stroke_style {
        let o = |v: StrokeStyle, i: usize, ic: &str, tip: &str, cx: &mut Context<BoardView>| opt(("style", i), ic, m.style == Some(v), tip, BoardAction::StrokeStyle(v), cx);
        col = col.child(section("Stroke style", row([
            o(StrokeStyle::Solid, 0, "stroke-width-base", "Solid", cx),
            o(StrokeStyle::Dashed, 1, "stroke-style-dashed", "Dashed", cx),
            o(StrokeStyle::Dotted, 2, "stroke-style-dotted", "Dotted", cx),
        ]), cx));
    }
    if s.freedraw_mode {
        let o = |v: StrokeVariability, i: usize, ic: &str, tip: &str, cx: &mut Context<BoardView>| opt(("pressure", i), ic, m.freedraw_mode == v, tip, BoardAction::FreedrawMode(v), cx);
        col = col.child(section("Pressure", row([
            o(StrokeVariability::Constant, 0, "stroke-variability-constant", "Constant", cx),
            o(StrokeVariability::Variable, 1, "stroke-variability-variable", "Variable", cx),
        ]), cx));
    }
    if s.sloppiness {
        let o = |v: i64, ic: &str, tip: &str, cx: &mut Context<BoardView>| opt(("rough", v as usize), ic, m.rough == Some(v), tip, BoardAction::Roughness(v as f64), cx);
        col = col.child(section("Sloppiness", row([
            o(0, "sloppiness-architect", "Architect", cx),
            o(1, "sloppiness-artist", "Artist", cx),
            o(2, "sloppiness-cartoonist", "Cartoonist", cx),
        ]), cx));
    }
    if s.roundness {
        let mut r = row([
            opt("edge-sharp", "edge-sharp", m.round == Some(StrokeRoundness::Sharp), "Sharp", BoardAction::Roundness(false), cx),
            opt("edge-round", "edge-round", m.round == Some(StrokeRoundness::Round), "Round", BoardAction::Roundness(true), cx),
        ]);
        // `renderAction("togglePolygon")`: pressed, it breaks the polygons
        if m.polygon { r = r.child(div().w(px(8.))).child(opt("polygon", "polygon", true, "Break polygon", BoardAction::TogglePolygon, cx)); }
        col = col.child(section("Edges", r, cx));
    }
    if s.arrow_type {
        let o = |v: ArrowType, i: usize, ic: &str, tip: &str, cx: &mut Context<BoardView>| opt(("arrow-type", i), ic, m.arrow_type == Some(v), tip, BoardAction::ArrowType(v), cx);
        col = col.child(section("Arrow type", row([
            o(ArrowType::Sharp, 0, "arrow-sharp", "Sharp arrow", cx),
            o(ArrowType::Round, 1, "arrow-round", "Curved arrow", cx),
            o(ArrowType::Elbow, 2, "arrow-elbow", "Elbow arrow", cx),
        ]), cx));
    }
    if s.text {
        // the three quick picks, then the trigger for the whole list
        let quick = [(font_family::EXCALIFONT, "font-family-normal", "Hand-drawn"), (font_family::NUNITO, "font-family-heading", "Normal"), (font_family::COMIC_SHANNS, "font-family-code", "Code")];
        let mut r = row(quick.iter().enumerate().map(|(i, (f, ic, tip))| opt(("family", i), ic, m.family == Some(*f), tip, BoardAction::FontFamily(*f), cx)).collect::<Vec<_>>());
        let other = m.family.filter(|f| !quick.iter().any(|q| q.0 == *f));
        r = r.child(div().w(px(1.)).h(px(20.)).mx_0p5().bg(theme.border)).child(
            Button::new("family-more").icon(gpui_kit::component::Icon::empty().path(icon("font-family-normal"))).ghost().small()
                .selected(pop == Some(Pop::Font) || other.is_some())
                .tooltip(other.map_or("Fonts".to_string(), |f| font_name(f).to_string()))
                .on_click(cx.listener(|this, _, window, cx| set_pop(this, Some(Pop::Font), window, cx))));
        col = col.child(section("Font family", r, cx));
        let sizes = [("font-size-small", "Small"), ("font-size-medium", "Medium"), ("font-size-large", "Large"), ("font-size-extra-large", "Very large")];
        col = col.child(section("Font size", row(sizes.iter().enumerate().map(|(i, (ic, tip))| opt(("font-size", i), ic, m.font_size == Some(FONT_SIZES[i]), tip, BoardAction::FontSize(FONT_SIZES[i]), cx)).collect::<Vec<_>>()), cx));
        if s.text_align {
            let o = |v: TextAlign, i: usize, ic: &str, tip: &str, cx: &mut Context<BoardView>| opt(("text-align", i), ic, m.align == Some(v), tip, BoardAction::TextAlign(v), cx);
            col = col.child(section("Text align", row([
                o(TextAlign::Left, 0, "text-align-left", "Left", cx),
                o(TextAlign::Center, 1, "text-align-center", "Center", cx),
                o(TextAlign::Right, 2, "text-align-right", "Right", cx),
            ]), cx));
        }
    }
    if s.vertical_align {
        // (no legend upstream)
        let o = |v: VerticalAlign, i: usize, ic: &str, tip: &str, cx: &mut Context<BoardView>| opt(("valign", i), ic, m.valign == Some(v), tip, BoardAction::VerticalAlign(v), cx);
        col = col.child(row([
            o(VerticalAlign::Top, 0, "text-align-top", "Align top", cx),
            o(VerticalAlign::Middle, 1, "text-align-middle", "Center vertically", cx),
            o(VerticalAlign::Bottom, 2, "text-align-bottom", "Align bottom", cx),
        ]));
    }
    if s.arrowheads {
        let trig = |end: End, cur: Option<Option<Arrowhead>>, cx: &mut Context<BoardView>| {
            let start = end == End::Start;
            let mut b = Button::new(if start { "head-start" } else { "head-end" }).ghost().small().selected(pop == Some(Pop::Head(end)))
                .tooltip(if start { "Start arrowhead" } else { "End arrowhead" })
                .on_click(cx.listener(move |this, _, window, cx| set_pop(this, Some(Pop::Head(end)), window, cx)));
            b = match cur { Some(h) => b.child(head_glyph(h, start, fg)), None => b.label("—") };
            b
        };
        col = col.child(section("Arrowheads", row([trig(End::Start, m.start_head, cx), trig(End::End, m.end_head, cx)]), cx));
    }
    col = col.child(opacity(me, m.opacity, window, cx));
    if s.layers && s.extra {
        let (back, front) = if cfg!(target_os = "macos") { ("⌥⌘[", "⌥⌘]") } else { ("Ctrl+Shift+[", "Ctrl+Shift+]") };
        col = col.child(section("Layers", row([
            action_button("send-back", "send-to-back", &format!("Send to back — {back}"), BoardAction::Layer(Layer::Back), cx),
            action_button("send-backward", "send-backward", "Send backward — ⌘[", BoardAction::Layer(Layer::Backward), cx),
            action_button("bring-forward", "bring-forward", "Bring forward — ⌘]", BoardAction::Layer(Layer::Forward), cx),
            action_button("bring-front", "bring-to-front", &format!("Bring to front — {front}"), BoardAction::Layer(Layer::Front), cx),
        ]), cx));
    }
    if s.align {
        let mut x = vec![
            action_button("align-left", "align-left", "Align left — ⇧⌘←", BoardAction::Align(Axis::X, Position::Start), cx),
            action_button("align-hcenter", "center-horizontally", "Center horizontally", BoardAction::Align(Axis::X, Position::Center), cx),
            action_button("align-right", "align-right", "Align right — ⇧⌘→", BoardAction::Align(Axis::X, Position::End), cx),
        ];
        let mut y = vec![
            action_button("align-top", "align-top", "Align top — ⇧⌘↑", BoardAction::Align(Axis::Y, Position::Start), cx),
            action_button("align-vcenter", "center-vertically", "Center vertically", BoardAction::Align(Axis::Y, Position::Center), cx),
            action_button("align-bottom", "align-bottom", "Align bottom — ⇧⌘↓", BoardAction::Align(Axis::Y, Position::End), cx),
        ];
        if s.distribute {
            x.push(action_button("distribute-h", "distribute-horizontally", "Distribute horizontally — ⌥H", BoardAction::Distribute(Axis::X), cx));
            y.push(action_button("distribute-v", "distribute-vertically", "Distribute vertically — ⌥V", BoardAction::Distribute(Axis::Y), cx));
        }
        col = col.child(section("Align", v_flex().gap_1().child(row(x)).child(row(y)), cx));
    }
    if s.extra {
        let mut v = vec![
            action_button("duplicate", "duplicate", "Duplicate — ⌘D", BoardAction::Duplicate, cx),
            action_button("delete", "trash", "Delete", BoardAction::Delete, cx),
        ];
        if m.can_group { v.push(action_button("group", "group", "Group selection — ⌘G", BoardAction::Group, cx)); }
        if m.can_ungroup { v.push(action_button("ungroup", "ungroup", "Ungroup selection — ⇧⌘G", BoardAction::Ungroup, cx)); }
        if s.link { v.push(action_button("link", "element-link", if m.embeddable { "Link & embed — ⌘K" } else { "Link — ⌘K" }, BoardAction::Link, cx).selected(m.linked)); }
        if s.crop_editor { v.push(action_button("crop", "crop", "Crop image", BoardAction::ToggleCrop, cx)); }
        if s.line_editor { v.push(action_button("line-editor", "line-editor", if m.editing_arrow { "Edit arrow" } else { "Edit line" }, BoardAction::ToggleLinearEditor, cx)); }
        col = col.child(section("Actions", row(v), cx));
    }

    let mut out = vec![div().absolute().top(px(TOP)).left(px(LEFT)).child(
        div().id("board-properties").occlude()
            .on_hover({ let h = me.chrome.panel_hovered.clone(); move |on: &bool, _, _| h.set(*on) }).rounded_lg().border_1().bg(theme.background).border_color(theme.border).shadow_md()
            .max_h(px(560.)).overflow_y_scroll().child(col)).into_any_element()];
    if let Some(p) = pop { out.push(popup(me, p, &m, window, cx)); }
    out
}

fn opacity(me: &mut BoardView, value: Option<f64>, window: &mut Window, cx: &mut Context<BoardView>) -> Div {
    let op = value.unwrap_or(me.editor.app.current_item_opacity);
    let slider = me.chrome.panel.opacity.get_or_insert_with(|| {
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
    let label = match value { Some(v) => format!("Opacity {}", v.round()), None => "Opacity".into() };
    section(&label, Slider::new(&slider), cx)
}

/// The open popup, beside the panel.
fn popup(me: &mut BoardView, p: Pop, m: &Model, _window: &mut Window, cx: &mut Context<BoardView>) -> AnyElement {
    let theme = cx.theme().clone();
    let body: AnyElement = match p {
        Pop::Stroke | Pop::Background => {
            let stroke = p == Pop::Stroke;
            let current = if stroke { m.stroke.clone() } else { m.background.clone() };
            let make: fn(String) -> BoardAction = if stroke { BoardAction::StrokeColor } else { BoardAction::BackgroundColor };
            let found = current.as_deref().and_then(colors::find);
            let shade = found.map_or(if stroke { colors::STROKE_SHADE } else { colors::BACKGROUND_SHADE }, |(_, s)| s);
            let mut grid = v_flex().gap_1();
            for (r, chunk) in colors::grid(shade).chunks(5).enumerate() {
                let mut rw = h_flex().gap_1();
                for (i, c) in chunk.iter().enumerate() {
                    let on = current.as_deref().is_some_and(|v| v.eq_ignore_ascii_case(c));
                    rw = rw.child(swatch(format!("pal-{r}-{i}"), c, on, make(c.to_string()), cx).into_any_element());
                }
                grid = grid.child(rw);
            }
            let shades: AnyElement = match found {
                Some((h, _)) => {
                    let mut rw = h_flex().gap_1();
                    for (i, c) in colors::HUES[h].1.iter().enumerate() {
                        let on = current.as_deref().is_some_and(|v| v.eq_ignore_ascii_case(c));
                        rw = rw.child(swatch(format!("shade-{i}"), c, on, make(c.to_string()), cx));
                    }
                    rw.into_any_element()
                }
                None => div().text_xs().text_color(theme.muted_foreground).child("No shades available for this color").into_any_element(),
            };
            let mut col = v_flex().gap_3().child(section("Colors", grid, cx)).child(section("Shades", shades, cx));
            if let Some((hex, _)) = &me.chrome.panel.hex {
                let hex = hex.clone();
                let now = current.as_deref().map(|c| c.trim_start_matches('#').to_string()).unwrap_or_default();
                // follow the color when it changes, but not under the user's typing
                if me.chrome.panel.hex_for != current {
                    let typed = colors::normalize_input(&hex.read(cx).value());
                    if typed.is_none() || typed != current { hex.update(cx, |s, cx| s.set_value(now, _window, cx)); }
                    me.chrome.panel.hex_for = current.clone();
                }
                col = col.child(section("Hex code", h_flex().gap_1().items_center().child(div().text_sm().text_color(theme.muted_foreground).child("#")).child(TextInput::new(&hex).small()), cx));
            }
            col.into_any_element()
        }
        Pop::Font => {
            let (scene, rest) = font_lists(&m.families);
            let current = m.family;
            let item = |f: u32, cx: &mut Context<BoardView>| {
                let deprecated = font_deprecated(f);
                Button::new(("font", f as usize)).label(font_name(f)).ghost().small().w_full().selected(current == Some(f))
                    .when(deprecated, |b| b.tooltip("Deprecated"))
                    .on_hover(cx.listener(move |this, hovered: &bool, window, cx| { let fx = this.editor.preview_font(hovered.then_some(f)); this.apply(fx, window, cx); }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        set_pop(this, None, window, cx);
                        this.send(Input::Action(BoardAction::FontFamily(f)), window, cx);
                        window.focus(&this.focus, cx);
                    }))
            };
            let mut col = v_flex().gap_1().w(px(180.));
            if !scene.is_empty() {
                col = col.child(div().text_xs().text_color(theme.muted_foreground).child("In this scene"));
                for f in scene { col = col.child(item(f, cx)); }
            }
            if !rest.is_empty() {
                col = col.child(div().text_xs().text_color(theme.muted_foreground).child("Available fonts"));
                for f in rest { col = col.child(item(f, cx)); }
            }
            col.into_any_element()
        }
        Pop::Head(end) => {
            let start = end == End::Start;
            let current = if start { m.start_head } else { m.end_head };
            let mut col = v_flex().gap_1();
            for (r, heads) in HEADS.iter().enumerate() {
                let mut rw = h_flex().gap_0p5();
                for (i, h) in heads.iter().enumerate() {
                    let h = *h;
                    rw = rw.child(Button::new(("head", r * 10 + i)).ghost().small().selected(current == Some(h)).tooltip(arrowhead_label(h))
                        .child(head_glyph(h, start, theme.foreground))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.send(Input::Action(BoardAction::Arrowhead(end, h)), window, cx);
                            set_pop(this, None, window, cx);
                        })));
                }
                col = col.child(rw);
            }
            col.into_any_element()
        }
    };
    div().absolute().top(px(TOP)).left(px(LEFT + WIDTH + 8.)).child(
        div().id("board-popup").occlude().p_2().rounded_lg().border_1().bg(theme.background).border_color(theme.border).shadow_md()
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                // the panel's own triggers toggle; anywhere else shuts
                if !this.chrome.panel_hovered.get() { set_pop(this, None, window, cx); }
            }))
            .child(body)).into_any_element()
}
