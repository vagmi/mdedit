//! Input on the board canvas, after Excalidraw's `App.tsx` handlers @
//! 0d9da45 (from quiet-md's `canvas.rs`, its gpui plumbing taken out):
//! `handleCanvasPointerDown` (what the active tool starts),
//! `onPointerMoveFromPointerDownHandler` / `onPointerUpFromPointerDownHandler`
//! (the gesture in progress, `Gesture`), `handleCanvasPointerMove` (hover:
//! cursor, the line being drawn click by click), `handleCanvasDoubleClick`,
//! `handleCanvasContextMenu`, `handleWheel` (`App.wheel.ts`) and panning
//! (`App.pan.ts`). Hit testing is `getElementAtPosition` /
//! `getElementsAtPosition` / `hitElement`, with an AABB cache per element
//! version in front of the model's exact tests. Not here yet: dragging a
//! tool out of the tool bar and the stats fields (the chrome's, B6), scroll
//! bars (off on excalidraw.com).

use crate::editor::{Button, Cursor, Editor, Input};
use board_model::app_state::ToolType;
use board_model::bounds::get_element_bounds;
use board_model::collision::{FrameNameBounds, HitTestArgs, hit_element_bound_text, hit_element_bounding_box, hit_element_itself};
use board_model::consts::DEFAULT_COLLISION_THRESHOLD;
use board_model::handles::has_bounding_box;
use crate::tools;
use board_model::types::Element;
use board_model::viewport::{Viewport, zoom_by_pinch};
use rustc_hash::FxHashMap;

/// The gesture in progress, from pointer down to up (`PointerDownState`
/// plus the tool's transients).
#[allow(clippy::large_enum_variant)]
pub enum Gesture {
    /// Dragging the canvas (`AppPan`): the pointer and scroll it started at,
    /// the button. The right button pans only once it has moved past
    /// `RIGHT_PAN_THRESHOLD` (`engaged`); released before, it is a right-click.
    Pan { from: [f64; 2], scroll: (f64, f64), button: Button, engaged: bool },
    Select(Box<tools::selection::SelectGesture>),
    Shape(tools::shape::ShapeGesture),
    Linear(tools::linear::LinearGesture),
    FreeDraw(tools::freedraw::FreeDrawGesture),
    /// Draw to shape: the stroke and the shape it reads as.
    Autoshape(tools::autoshape::AutoshapeGesture),
    Lasso(tools::lasso::LassoGesture),
    Eraser(tools::eraser::EraserGesture),
    /// A new free text being dragged out to a width.
    Text(tools::text::TextDrag),
    /// The text tool's press on an empty container's center, not decided yet.
    TextPending(tools::text::Pending),
    /// The laser's trail being drawn (`laserTrails`).
    Laser,
    /// A bucket fill armed at its press (`AppBucketFill.pending`).
    Bucket([f64; 2]),
}

/// CSS `move` (`CURSOR_TYPE.MOVE`).
pub(crate) const MOVE: Cursor = Cursor::Move;

/// `SECONDARY_BUTTON_PAN_THRESHOLD` (px).
const RIGHT_PAN_THRESHOLD: f64 = 5.;

/// Pointer and key modifiers as upstream reads them off events. `cmd` is
/// the Mac's command key (the platform key elsewhere is `ctrl`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods { pub shift: bool, pub alt: bool, pub cmd: bool, pub ctrl: bool }
impl Mods {
    /// `event[KEYS.CTRL_OR_CMD]`.
    pub fn ctrl_or_cmd(&self) -> bool { if cfg!(target_os = "macos") { self.cmd } else { self.ctrl } }
    pub fn linear(&self) -> board_model::linear::Modifiers { board_model::linear::Modifiers { shift: self.shift, alt: self.alt, ctrl_or_cmd: self.ctrl_or_cmd() } }
    pub fn snap(&self) -> Option<board_model::snapping::SnapModifiers> { Some(board_model::snapping::SnapModifiers { ctrl_or_cmd: self.ctrl_or_cmd() }) }
}

/// Routes an input.
pub(crate) fn handle(me: &mut Editor, input: Input) {
    match input {
        Input::Resize { width, height } => { me.size = [width, height]; if let Some(t) = &mut me.text { t.restyle = true; } me.fx.redraw = true; }
        Input::PointerDown { at, button: Button::Right, .. } => right_down(me, at),
        Input::PointerDown { at, button, mods, clicks, pressure } => { set_pressure(me, pressure); down(me, at, button, mods, clicks) }
        Input::PointerMove { at, mods, pressed, pressure } => { if pressed { set_pressure(me, pressure); } moved(me, at, mods, pressed) }
        Input::PointerUp { at, button, mods } => up(me, at, button, mods),
        Input::Wheel { at, delta, mods } => wheel(me, at, delta, mods),
        Input::Pinch { at, delta } => { let next = zoom_by_pinch(at[0], at[1], delta, me.viewport(), me.canvas()); me.set_viewport(next); }
        Input::Pressure(p) => tools::freedraw::pressure(me, p),
        Input::KeyDown { key, mods } => crate::keys::key_down(me, &key, mods),
        Input::KeyUp { key, mods } => crate::keys::key_up(me, &key, mods),
        Input::Modifiers(mods) => modifiers_changed(me, mods),
        Input::TextChanged { value, selection } => crate::text_editor::changed(me, &value, selection),
        Input::TextIndent { outdent } => crate::text_editor::indent_lines(me, outdent),
        Input::TextSubmit { via_keyboard } => crate::text_editor::submit(me, via_keyboard),
        Input::Action(a) => me.run(a),
        Input::Paste { data, plain } => crate::run::paste_data(me, data, plain),
        Input::Drop { at, files } => tools::image::drop_files(me, files, at),
        Input::InsertImages(files) => tools::image::insert_picked(me, files),
    }
}

/// A pointer event's pressure, as upstream reads it: 0.5 (a mouse) means
/// none known (`simulatePressure`); anything else is the pressure.
fn set_pressure(me: &mut Editor, pressure: f32) {
    me.pressure = (pressure != 0.5).then_some(pressure.clamp(0., 1.));
}

/// The modifiers changed: ⌘ / Ctrl inverts the binding preference while
/// held (`onKeyDown` / `onKeyUp`) and the hover runs again.
fn modifiers_changed(me: &mut Editor, mods: Mods) {
    tools::flowchart::modifiers_changed(me, mods);
    me.app.is_binding_enabled = me.app.binding_preference != mods.ctrl_or_cmd();
    let p = me.pointer;
    hover(me, p, mods);
}

/// `App.cursor.ts`: what the gesture or the hover asks for.
pub fn cursor(me: &Editor) -> Cursor {
    match &me.gesture {
        Some(Gesture::Pan { engaged: true, .. }) => Cursor::ClosedHand,
        Some(Gesture::Pan { .. }) => me.hover_cursor,
        Some(Gesture::Select(s)) if s.resize.is_some() => me.hover_cursor,
        Some(Gesture::Select(s)) if s.arrow_label => Cursor::ClosedHand,
        Some(Gesture::Select(s)) if s.dragged => MOVE,
        _ if me.space || me.app.active_tool.ty == ToolType::Hand || view_grabs(me) => Cursor::OpenHand,
        // drawn as a ring by the host (`Editor::eraser_ring`)
        Some(Gesture::Eraser(_)) => Cursor::None,
        _ => me.hover_cursor,
    }
}

/// A CSS resize cursor name to ours.
pub fn css_cursor(s: &str) -> Cursor {
    match s {
        "ns-resize" => Cursor::ResizeUpDown,
        "ew-resize" => Cursor::ResizeLeftRight,
        "nwse-resize" => Cursor::ResizeUpLeftDownRight,
        "nesw-resize" => Cursor::ResizeUpRightDownLeft,
        "grab" => Cursor::OpenHand,
        "move" => MOVE,
        _ => Cursor::Arrow,
    }
}

/// `AppWheel.handle` (the model's `wheel_viewport`), deltas in the DOM's
/// direction. The wheel button counts as held while the middle button's
/// drag-pan runs; its zoom moves the pan's anchor along.
fn wheel(me: &mut Editor, at: [f64; 2], delta: [f64; 2], mods: Mods) {
    let pan = match &me.gesture { Some(Gesture::Pan { button, .. }) => Some(*button), _ => None };
    let w = board_model::viewport::Wheel { dx: delta[0], dy: delta[1], shift: mods.shift, zoom_modifier: mods.cmd || mods.ctrl,
        wheel_button: pan == Some(Button::Middle), panning: pan.is_some(), mouse: me.app.input_device.resolve() == board_model::app_state::InputDevice::Mouse };
    let Some(next) = board_model::viewport::wheel_viewport(w, at, me.viewport(), me.canvas()) else { return };
    me.set_viewport(next);
    if let Some(Gesture::Pan { from, scroll, .. }) = &mut me.gesture { (*from, *scroll) = (at, (next.scroll_x, next.scroll_y)); }
    // the text tool's hover follows what is now under the still pointer (`AppTextTool.refresh`)
    if me.app.active_tool.ty == ToolType::Text { let p = me.pointer; hover(me, p, mods); }
}

fn down(me: &mut Editor, at: [f64; 2], button: Button, mods: Mods, clicks: usize) {
    // an alt-press on the text being edited hands it to the canvas
    if button == Button::Left && me.text.is_some() && crate::text_editor::hand_over(me, at, mods) { return; }
    me.pointer = at;
    me.menu = None;
    me.help = false;
    me.snap_lines.clear();
    // a press outside the text being edited submits it
    if me.text.is_some() {
        crate::text_editor::submit(me, false);
        if me.app.active_tool.ty != ToolType::Selection || clicks > 1 { return; }
    }
    if me.gesture.is_some() { return; }
    // panning: middle button, space, the hand tool, view mode but for the laser (`AppPan`)
    if button == Button::Middle || me.space || me.app.active_tool.ty == ToolType::Hand || view_grabs(me) {
        let v = me.viewport();
        me.gesture = Some(Gesture::Pan { from: at, scroll: (v.scroll_x, v.scroll_y), button, engaged: true });
        me.fx.redraw = true;
        return;
    }
    let p = me.scene_point(at);
    // the selected fixed-width text's handle unwraps it (`handleTextAutoResizeHandlePointerDown`)
    if tools::text::auto_resize_handle_down(me, p) { return; }
    // (an alt double-click is two alt-clicks: it neither edits nor makes a text)
    if clicks == 2 && matches!(me.app.active_tool.ty, ToolType::Selection | ToolType::Lasso) && me.multi.is_none()
        && !(mods.alt && !mods.ctrl_or_cmd() && me.app.cropping_element_id.is_none()) {
        tools::selection::double_click(me, p, mods);
        return;
    }
    match me.app.active_tool.ty {
        ToolType::Selection | ToolType::Lasso => tools::selection::down(me, p, mods),
        ToolType::Text => tools::text::down(me, p, mods),
        ToolType::Arrow | ToolType::Line => tools::linear::down(me, p, mods),
        ToolType::FreeDraw => tools::freedraw::down(me, p, mods),
        ToolType::Autoshape => tools::autoshape::down(me, p, mods),
        ToolType::Eraser => tools::eraser::down(me, p),
        ToolType::Laser => tools::laser::down(me, p),
        ToolType::BucketFill => tools::bucket::down(me, p),
        ToolType::Image => {}
        ToolType::Rectangle | ToolType::Diamond | ToolType::Ellipse | ToolType::Frame | ToolType::MagicFrame | ToolType::StickyNote | ToolType::Embeddable => tools::shape::down(me, p, mods),
        _ => {}
    }
    me.fx.redraw = true;
}

/// The right button (`AppPan.start`, secondary): a pan once it moves past
/// the threshold, else a right-click whose menu opens on release.
fn right_down(me: &mut Editor, at: [f64; 2]) {
    me.pointer = at;
    me.finish_pending();
    if me.gesture.is_some() { return; }
    me.menu = None;
    let v = me.viewport();
    me.gesture = Some(Gesture::Pan { from: at, scroll: (v.scroll_x, v.scroll_y), button: Button::Right, engaged: false });
}

/// `handleCanvasContextMenu`: selects what's under the pointer (unless it's
/// part of the selection) and opens the menu.
fn open_context_menu(me: &mut Editor, at: [f64; 2]) {
    let p = me.scene_point(at);
    let hit = me.element_at(p, false, false).map(|e| e.id.clone());
    let on_selection = match hit {
        Some(id) => {
            if !me.app.selected_element_ids.contains(&id) {
                tools::selection::select_only(me, &[id], false);
                me.commit(None);
            }
            true
        }
        None => {
            if !me.app.selected_element_ids.is_empty() && !tools::selection::hits_selection_box(me, p) {
                me.clear_selection();
                me.set_linear(None);
                me.commit(None);
            }
            !me.app.selected_element_ids.is_empty()
        }
    };
    me.menu = Some((at, on_selection));
    me.fx.redraw = true;
}

fn moved(me: &mut Editor, at: [f64; 2], mods: Mods, pressed: bool) {
    me.pointer = at;
    let finished = !pressed && me.gesture.as_ref().is_some_and(|g| !matches!(g, Gesture::Linear(l) if l.multi_click));
    // the button came up where we didn't see it
    if finished { finish(me, at, mods); }
    let Some(g) = me.gesture.take() else {
        hover(me, at, mods);
        return;
    };
    let p = me.scene_point(at);
    // a drag hides the unlock popup
    me.app.active_locked_id = None;
    let g = match g {
        Gesture::Pan { from, scroll, button, engaged: false } => {
            // a right-click until the pointer travels far enough for a drag
            let far = (at[0] - from[0]).hypot(at[1] - from[1]) > RIGHT_PAN_THRESHOLD;
            let v = me.viewport();
            Some(if far { Gesture::Pan { from: at, scroll: (v.scroll_x, v.scroll_y), button, engaged: true } } else { Gesture::Pan { from, scroll, button, engaged: false } })
        }
        Gesture::Pan { from, scroll, button, engaged } => {
            let v = me.viewport();
            me.set_viewport(Viewport { scroll_x: scroll.0 + (at[0] - from[0]) / v.zoom, scroll_y: scroll.1 + (at[1] - from[1]) / v.zoom, ..v });
            Some(Gesture::Pan { from, scroll, button, engaged })
        }
        Gesture::Select(s) => tools::selection::drag(me, *s, p, mods),
        Gesture::Shape(s) => tools::shape::drag(me, s, p, mods),
        Gesture::Linear(l) => tools::linear::drag(me, l, p, mods),
        Gesture::FreeDraw(f) => tools::freedraw::drag(me, f, p),
        Gesture::Autoshape(g) => tools::autoshape::drag(me, g, p),
        Gesture::Lasso(l) => tools::lasso::drag(me, l, p, mods),
        Gesture::Eraser(e) => tools::eraser::drag(me, e, p, mods),
        Gesture::Text(t) => tools::text::drag_text(me, t, p, mods),
        Gesture::TextPending(t) => tools::text::pending_drag(me, t, p, mods),
        Gesture::Laser => tools::laser::drag(me, p),
        Gesture::Bucket(at) => Some(Gesture::Bucket(at)),
    };
    if me.gesture.is_none() { me.gesture = g; }
    me.fx.redraw = true;
}

fn up(me: &mut Editor, at: [f64; 2], button: Button, mods: Mods) {
    me.pointer = at;
    // only the button the gesture went with ends it
    let ends = match &me.gesture { Some(Gesture::Pan { button: b, .. }) => *b == button, Some(_) => button == Button::Left, None => true };
    if !ends { return; }
    finish(me, at, mods);
}

fn finish(me: &mut Editor, at: [f64; 2], mods: Mods) {
    let Some(g) = me.gesture.take() else { return };
    let p = me.scene_point(at);
    me.snap_lines.clear();
    me.origin_snap_offset = None;
    me.app.frame_to_highlight = None;
    match g {
        // released without a drag: a right-click
        Gesture::Pan { button: Button::Right, engaged: false, .. } => { open_context_menu(me, at); return; }
        // view mode: a click leaves nothing selected (`handleCanvasPointerUp`)
        Gesture::Pan { button: Button::Left, .. } if me.app.view_mode_enabled && !me.app.selected_element_ids.is_empty() => { me.clear_selection(); me.set_linear(None); me.commit(None); }
        Gesture::Pan { .. } => {}
        Gesture::Select(s) => tools::selection::up(me, *s, p, mods),
        Gesture::Shape(s) => tools::shape::up(me, s, p, mods),
        Gesture::Linear(l) => tools::linear::up(me, l, p, mods),
        Gesture::FreeDraw(f) => tools::freedraw::up(me, f, p),
        Gesture::Autoshape(g) => tools::autoshape::up(me, g, p),
        Gesture::Lasso(l) => tools::lasso::up(me, l),
        Gesture::Eraser(e) => tools::eraser::up(me, e, p),
        Gesture::Text(_) => me.commit(None),
        Gesture::TextPending(t) => tools::text::pending_up(me, t, p, mods),
        Gesture::Laser => tools::laser::up(me, at),
        Gesture::Bucket(at) => tools::bucket::up(me, at),
    }
    hover(me, at, mods);
    me.fx.redraw = true;
}

/// `handleCanvasPointerMove` without a button: the line being drawn click
/// by click follows the pointer; the cursor follows what's under it.
pub fn hover(me: &mut Editor, at: [f64; 2], mods: Mods) {
    if me.gesture.as_ref().is_some_and(|g| !matches!(g, Gesture::Linear(l) if l.multi_click)) { return; }
    // view mode: nothing reacts to the pointer; it grabs
    if view_grabs(me) {
        me.hover_cursor = Cursor::OpenHand;
        return;
    }
    let p = me.scene_point(at);
    let ty = me.app.active_tool.ty;
    if ty != ToolType::Text && me.text_tool_hover.take().is_some() { me.fx.redraw = true; }
    // over the selected fixed-width text's handle: a pointer
    if matches!(ty, ToolType::Selection | ToolType::Lasso | ToolType::Text | ToolType::Eraser) && me.gesture.is_none() && tools::text::hits_auto_resize_handle(me, p) {
        me.text_tool_hover = None;
        me.hover_cursor = Cursor::PointingHand;
        return;
    }
    let cursor = match ty {
        ToolType::Selection | ToolType::Lasso => tools::selection::hover(me, p, mods),
        ToolType::Arrow | ToolType::Line => { tools::linear::hover(me, p, mods); Cursor::Crosshair }
        ToolType::Text => tools::text::hover(me, p, mods),
        ToolType::Hand => Cursor::OpenHand,
        ToolType::Eraser => Cursor::None,
        ToolType::Image => Cursor::Arrow,
        _ => Cursor::Crosshair,
    };
    origin_snap(me, p, mods);
    if cursor != me.hover_cursor { me.hover_cursor = cursor; me.fx.redraw = true; }
}

/// `handleCanvasPointerMove`'s snapping without a button: a shape, frame
/// or image tool shows where a new element would start
/// (`getSnapLinesAtPointer`, kept in `originSnapOffset` for the press);
/// other tools drop the lines.
fn origin_snap(me: &mut Editor, p: [f64; 2], mods: Mods) {
    use board_model::snapping::{get_snap_lines_at_pointer, is_active_tool_non_linear_snappable};
    let ty = me.app.active_tool.ty;
    let (offset, lines) = if is_active_tool_non_linear_snappable(ty) && ty != ToolType::Text {
        let (o, l) = get_snap_lines_at_pointer(me.scene.elements_including_deleted(), &me.snap_ctx(false), p, mods.snap(), &me.scene);
        (Some(o), l)
    } else if me.snap_lines.is_empty() { return } else { (None, vec![]) };
    if me.snap_lines != lines || (offset.is_some() && me.origin_snap_offset != offset) {
        me.snap_lines = lines;
        if offset.is_some() { me.origin_snap_offset = offset; }
        me.fx.redraw = true;
    }
}

impl Editor {
    /// `getScrollToContentState` (the "scroll back to content" button): the
    /// visible elements centered, or the one nearest the view's center when
    /// they don't fit.
    pub fn scroll_back_to_content(&mut self) {
        let els: Vec<Element> = board_model::utils::get_visible_elements(self.scene.elements_including_deleted()).cloned().collect();
        let common = (!els.is_empty()).then(|| board_model::bounds::get_common_bounds(&els, &self.scene));
        let (v, c) = (self.viewport(), self.canvas());
        let (x, y) = board_model::viewport::get_scroll_to_content_state(common, |p| board_model::bounds::get_closest_element_bounds(&els, p, &self.scene), v, c);
        self.set_viewport(Viewport { scroll_x: x, scroll_y: y, ..v });
    }

    /// The frame name's box in scene units: the editor's screen-size label
    /// (upstream measures its DOM name; `display::frame_label` is the label at
    /// zoom 1, anchored at the frame's top-left).
    fn frame_name_bounds(&self, e: &Element) -> Option<FrameNameBounds> {
        if !e.is_frame_like() { return None; }
        let (_, [x, y, w, h]) = board_model::display::frame_label(e, &*self.m);
        let z = self.app.zoom;
        Some(FrameNameBounds { x, y: e.y - (e.y - y) / z, width: w / z, height: h / z })
    }

    /// `getElementHitThreshold`.
    pub(crate) fn hit_threshold(&self, e: &Element) -> f64 { (e.stroke_width / 2. + 0.1).max(0.85 * (DEFAULT_COLLISION_THRESHOLD / self.app.zoom)) }

    /// The element's AABB (cached by version), padded for strokes, labels
    /// and frame names: what a hit can't be outside of.
    fn aabb(&self, e: &Element) -> [f64; 4] {
        let mut c = self.aabbs.borrow_mut();
        if let Some((v, n, b)) = c.get(&e.id) && *v == e.version && *n == e.version_nonce { return *b; }
        let mut b = get_element_bounds(e, &self.scene, false);
        if let Some(t) = e.bound_text_id().and_then(|id| self.scene.get_element(id)) {
            let tb = get_element_bounds(t, &self.scene, false);
            b = [b[0].min(tb[0]), b[1].min(tb[1]), b[2].max(tb[2]), b[3].max(tb[3])];
        }
        if e.is_frame_like() { b[1] -= 40.; }
        let pad = e.stroke_width + 4.;
        let b = [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad];
        c.insert(e.id.clone(), (e.version, e.version_nonce, b));
        b
    }

    /// `hitElement`: selected elements hit on their whole box.
    pub(crate) fn hit_element(&self, p: [f64; 2], e: &Element, consider_bbox: bool) -> bool {
        let t = self.hit_threshold(e);
        let b = self.aabb(e);
        if p[0] < b[0] - t || p[0] > b[2] + t || p[1] < b[1] - t || p[1] > b[3] + t { return false; }
        if consider_bbox && self.app.selected_element_ids.contains(&e.id) && has_bounding_box(&[e], self.linear_editing(), false) && hit_element_bounding_box(p, e, &self.scene, t) {
            return true;
        }
        if hit_element_bound_text(p, e, &self.scene, t) { return true; }
        let mut a = HitTestArgs::new(p, e, t, &self.scene);
        a.frame_name_bound = self.frame_name_bounds(e);
        hit_element_itself(&a)
    }

    /// The linear editor is editing points or dragging.
    pub(crate) fn linear_editing(&self) -> bool { self.linear.as_ref().is_some_and(|l| l.is_editing || l.is_dragging) }

    /// `getTextBindableContainerAtPosition` (core `text_tool`, with our hit tests).
    pub(crate) fn text_container_at(&self, p: [f64; 2]) -> Option<String> {
        let t = |e: &Element| self.hit_threshold(e);
        let clipped = |e: &Element| self.clipped_by_frame(p, e);
        board_model::text_tool::get_text_bindable_container_at_position(self.scene.non_deleted_elements(), &self.scene, p, &t, &clipped).map(|e| e.id.clone())
    }

    /// `isClippedByFrameAt`.
    fn clipped_by_frame(&self, p: [f64; 2], e: &Element) -> bool {
        let Some(f) = e.frame_id.as_deref().and_then(|f| self.scene.get_non_deleted_element(f)) else { return false };
        self.app.frame_rendering.enabled && self.app.frame_rendering.clip && board_model::bounds::is_frame_clippable(e, &self.scene)
            && !board_model::frame::is_cursor_in_frame(p[0], p[1], f, &self.scene)
    }

    /// `getElementsAtPosition`: bottom to top.
    pub(crate) fn elements_at(&self, p: [f64; 2], include_bound_text: bool, include_locked: bool) -> Vec<&Element> {
        let keep = |e: &&Element| !e.is_deleted && (include_locked || !e.locked) && (include_bound_text || !e.is_bound_to_container())
            && self.hit_element(p, e, true) && !self.clipped_by_frame(p, e);
        match self.hit_candidates(p) {
            Some(c) => { let els = self.scene.elements_including_deleted(); c.into_iter().map(|i| &els[i as usize]).filter(keep).collect() }
            None => self.scene.non_deleted_elements().filter(keep).collect(),
        }
    }

    /// The elements (positions in the scene, in order) whose AABB comes
    /// within reach of `p`: a superset of what `hit_element` can hit. None
    /// on the scene's first hit test since it last changed (built on the
    /// second, so a drag that hit-tests once a step doesn't rebuild it).
    fn hit_candidates(&self, p: [f64; 2]) -> Option<Vec<u32>> {
        let key = (self.scene.change_nonce(), self.scene.elements_including_deleted().len());
        let mut h = self.hits.borrow_mut();
        if h.key != Some(key) { *h = HitIndex { key: Some(key), ..Default::default() }; return None; }
        if !h.built {
            let els = self.scene.elements_including_deleted();
            h.build(els.iter().enumerate().filter(|(_, e)| !e.is_deleted).map(|(i, e)| (i as u32, self.aabb(e), e.stroke_width)));
        }
        let t = (h.stroke / 2. + 0.1).max(0.85 * (DEFAULT_COLLISION_THRESHOLD / self.app.zoom));
        h.query(p, t)
    }

    /// `getElementAtPosition`: the top hit, unless that's only its box while
    /// the one below is hit itself.
    pub(crate) fn element_at(&self, p: [f64; 2], include_bound_text: bool, include_locked: bool) -> Option<&Element> {
        let all = self.elements_at(p, include_bound_text, include_locked);
        self.pick_from(p, &all)
    }

    pub(crate) fn pick_from<'a>(&self, p: [f64; 2], all: &[&'a Element]) -> Option<&'a Element> {
        match all.len() {
            0 => None,
            1 => Some(all[0]),
            n => {
                let top = all[n - 1];
                let mut a = HitTestArgs::new(p, top, self.hit_threshold(top) / 2., &self.scene);
                a.frame_name_bound = self.frame_name_bounds(top);
                Some(if hit_element_itself(&a) { top } else { all[n - 2] })
            }
        }
    }

    /// `getTopLayerFrameAtSceneCoords`: the top frame containing the point.
    pub(crate) fn top_frame_at(&self, p: [f64; 2], exclude: &std::collections::BTreeSet<String>) -> Option<String> {
        self.scene.non_deleted_frame_likes().filter(|f| !exclude.contains(&f.id) && board_model::frame::is_cursor_in_frame(p[0], p[1], f, &self.scene)).last().map(|f| f.id.clone())
    }

    /// `getEffectiveGridSize`.
    pub(crate) fn grid(&self, mods: Mods) -> Option<f64> { (self.app.grid_mode_enabled && !mods.ctrl_or_cmd()).then_some(self.app.grid_size) }

    pub(crate) fn snap_ctx(&self, dragging: bool) -> board_model::snapping::SnapCtx<'_> {
        let c = self.canvas();
        board_model::snapping::SnapCtx { app: &self.app, width: c.width, height: c.height, dragging_selection: dragging }
    }
}

/// The scene's element AABBs (`Editor::aabb`) in a grid of square cells,
/// for `hit_candidates`; elements over more than 64 cells go in `big`.
#[derive(Default)]
pub(crate) struct HitIndex {
    /// The scene it was made for (change nonce, array length).
    key: Option<(i64, usize)>,
    built: bool,
    grid: FxHashMap<(i32, i32), Vec<u32>>,
    big: Vec<u32>,
    /// The widest stroke (the hit threshold's reach).
    stroke: f64,
}

impl HitIndex {
    const CELL: f64 = 256.;
    fn cell(p: [f64; 2]) -> [i32; 2] { [(p[0] / Self::CELL).floor().clamp(-1e9, 1e9) as i32, (p[1] / Self::CELL).floor().clamp(-1e9, 1e9) as i32] }
    fn span(a: [i32; 2], b: [i32; 2]) -> i64 { (b[0] as i64 - a[0] as i64 + 1) * (b[1] as i64 - a[1] as i64 + 1) }

    /// From (position, AABB, stroke width) of each element.
    fn build(&mut self, items: impl Iterator<Item = (u32, [f64; 4], f64)>) {
        for (i, b, stroke) in items {
            self.stroke = self.stroke.max(stroke);
            let (lo, hi) = (Self::cell([b[0], b[1]]), Self::cell([b[2], b[3]]));
            if !b.iter().all(|v| v.is_finite()) || Self::span(lo, hi) > 64 { self.big.push(i); continue; }
            for x in lo[0]..=hi[0] { for y in lo[1]..=hi[1] { self.grid.entry((x, y)).or_default().push(i); } }
        }
        self.built = true;
    }

    /// The elements whose AABB comes within `t` of `p`, and maybe others;
    /// None when that would be many cells (zoomed far out).
    fn query(&self, p: [f64; 2], t: f64) -> Option<Vec<u32>> {
        let (lo, hi) = (Self::cell([p[0] - t, p[1] - t]), Self::cell([p[0] + t, p[1] + t]));
        if Self::span(lo, hi) > 64 { return None; }
        let mut c = self.big.clone();
        for x in lo[0]..=hi[0] { for y in lo[1]..=hi[1] { if let Some(v) = self.grid.get(&(x, y)) { c.extend_from_slice(v); } } }
        c.sort_unstable();
        c.dedup();
        Some(c)
    }
}

/// View mode pans and grabs with any tool but the laser, which keeps the
/// pointer (`isActiveToolPointerCapturing`, `App.pan.ts` / `App.cursor.ts`).
fn view_grabs(me: &Editor) -> bool { me.app.view_mode_enabled && me.app.active_tool.ty != ToolType::Laser }

#[cfg(test)]
mod tests {
    use super::HitIndex;

    /// Every box within reach of the point is a candidate, in order.
    #[test]
    fn hit_index_keeps_every_reachable_box() {
        let mut seed = 7u64;
        let mut r = move || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed % 100_000) as f64 / 100_000. };
        for _ in 0..20 {
            let boxes: Vec<[f64; 4]> = (0..400).map(|_| {
                let (x, y) = (r() * 6000. - 3000., r() * 6000. - 3000.);
                let (w, h) = if r() < 0.05 { (r() * 5000., r() * 5000.) } else { (r() * 300., r() * 300.) };
                [x, y, x + w, y + h]
            }).collect();
            let mut h = HitIndex::default();
            h.build(boxes.iter().enumerate().map(|(i, b)| (i as u32, *b, 2.)));
            for _ in 0..200 {
                let (p, t) = ([r() * 7000. - 3500., r() * 7000. - 3500.], r() * 120.);
                let want: Vec<u32> = boxes.iter().enumerate().filter(|(_, b)| p[0] >= b[0] - t && p[0] <= b[2] + t && p[1] >= b[1] - t && p[1] <= b[3] + t).map(|(i, _)| i as u32).collect();
                let got = h.query(p, t).expect("a few cells");
                assert!(got.windows(2).all(|w| w[0] < w[1]));
                assert!(want.iter().all(|i| got.binary_search(i).is_ok()), "{p:?} {t}");
            }
        }
    }
}
