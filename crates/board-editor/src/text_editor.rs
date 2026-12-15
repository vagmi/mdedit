//! The wysiwyg text editor's state, after Excalidraw `wysiwyg/textWysiwyg.tsx`
//! and `App.text.ts`'s `handleTextWysiwyg` (from quiet-md's `text_editor.rs`,
//! its gpui field taken out). The model's `TextEditSession` places the text;
//! the host draws an input over it from `TextEditing::layout` and sends what
//! is typed as `Input::TextChanged`. Every change re-lays the element out
//! (containers grow, labels re-center) and arrows bound to it follow. Tab /
//! ⇧Tab indent / outdent the selected lines; Escape, ⌘Enter or a press
//! elsewhere submits; empty text is deleted. An alt-press on the field (the
//! selection or lasso tool) submits and hands the press to the canvas, which
//! alt-drags a duplicate of the text (`hand_over`).

use crate::Hooks;
use crate::editor::Editor;
use board_model::app_state::ToolType;
use board_model::binding::{UpdateBoundOpts, fix_bindings_after_deletion, update_bound_elements};
use board_model::history::CaptureUpdateAction;
use board_model::text_edit::{EditView, EditorLayout, TextEditSession, caret_index_at, get_max_text_width, indent, outdent};
use std::ops::Range;

pub struct TextEditing {
    pub session: TextEditSession,
    /// The field's text and selection (byte offsets).
    pub value: String,
    pub selection: Range<usize>,
    /// Where and how the host draws the field.
    pub layout: Option<EditorLayout>,
    /// The view or the element moved: lay the editor out again.
    pub restyle: bool,
}

fn edit_view(me: &Editor) -> EditView { EditView { viewport: me.viewport(), canvas: me.canvas() } }

fn max_width(me: &Editor) -> f64 {
    let pad = board_model::consts::TEXT_VIEWPORT_PADDING;
    get_max_text_width(me.canvas().width, pad, pad, me.app.zoom)
}

fn clamp_range(s: &str, r: Range<usize>) -> Range<usize> {
    let fit = |i: usize| { let mut i = i.min(s.len()); while !s.is_char_boundary(i) { i -= 1; } i };
    let (a, b) = (fit(r.start), fit(r.end));
    a.min(b)..a.max(b)
}

/// `handleTextWysiwyg`: starts editing the text `id`, the caret where
/// `caret_at` lands, or `select` selected (`initialSelection`), else all of it.
pub fn begin(me: &mut Editor, id: &str, existing: bool, caret_at: Option<[f64; 2]>, select: Option<Range<usize>>) {
    let m = me.m.clone();
    let mut session = TextEditSession::new(&me.scene, id, existing);
    let original = me.scene.get_element(id).and_then(|e| e.text()).map(|t| t.original_text.clone()).unwrap_or_default();
    let mw = max_width(me);
    session.update_element(&mut me.scene, &*m, &original, false, mw);
    let view = edit_view(me);
    let layout = session.update_style(&mut me.scene, &view).layout;
    me.app.editing_text_element = Some(id.to_string());
    // editing deselects (the container shows through the editor)
    me.clear_selection();
    me.set_linear(None);
    // a caret where the click landed, else everything selected (`autoSelect`)
    let selection = match (&layout, caret_at, select) {
        (_, _, Some(r)) => clamp_range(&original, r),
        (Some(l), Some(p), None) => { let i = caret_index_at(&*m, &l.text, &original, p, l.wraps); i..i }
        _ => 0..original.len(),
    };
    me.text = Some(TextEditing { session, value: original, selection, layout, restyle: false });
    me.fx.text_editor = true;
    me.commit(None);
}

/// `indent` / `outdent` on the selected lines (Tab, ⌘]; ⇧Tab, ⌘[).
pub fn indent_lines(me: &mut Editor, out: bool) {
    let Some(t) = &me.text else { return };
    let (v, r) = (t.value.clone(), t.selection.clone());
    let (next, a, b) = if out { outdent(&v, r.start, r.end) } else { indent(&v, r.start, r.end) };
    if next == v { return; }
    changed(me, &next, a..b);
}

/// `onChange`: the field's text is now `value`, with `selection`.
pub fn changed(me: &mut Editor, value: &str, selection: Range<usize>) {
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    let mw = max_width(me);
    let view = edit_view(me);
    let Some(t) = &mut me.text else { return };
    let res = t.session.on_change(&mut me.scene, &*m, value, mw, &view);
    let id = t.session.element_id.clone();
    t.layout = res.style.layout.clone();
    t.selection = clamp_range(&res.value, selection);
    t.value = res.value;
    me.fx.text_editor = true;
    update_bound_elements(&id, &mut me.scene, &UpdateBoundOpts::default(), &hooks);
    for c in res.style.resized_containers.iter().chain(res.sticky_container.iter()) {
        update_bound_elements(c, &mut me.scene, &UpdateBoundOpts::default(), &hooks);
    }
    me.commit(None);
}

/// `handleSubmit`: Escape / ⌘Enter (`via_keyboard`) or a press elsewhere.
pub fn submit(me: &mut Editor, via_keyboard: bool) {
    let Some(mut t) = me.text.take() else { return };
    me.fx.text_editor = true;
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    let mw = max_width(me);
    let id = t.session.element_id.clone();
    let out = t.session.submit(&mut me.scene, &*m, &t.value, via_keyboard, mw);
    me.app.editing_text_element = None;
    let mut capture = false;
    if let Some(o) = out {
        if o.is_deleted {
            if let Some(e) = me.scene.get_element(&id).cloned() { fix_bindings_after_deletion(&mut me.scene, &[e]); }
        } else {
            update_bound_elements(&id, &mut me.scene, &UpdateBoundOpts::default(), &hooks);
        }
        if let Some(c) = &o.sticky_container { update_bound_elements(c, &mut me.scene, &UpdateBoundOpts::default(), &hooks); }
        if let Some(c) = t.session.container_id.clone() { update_bound_elements(&c, &mut me.scene, &UpdateBoundOpts::default(), &hooks); }
        if let Some(s) = o.select_id.filter(|s| !me.app.active_tool.locked && me.scene.get_non_deleted_element(s).is_some()) {
            crate::tools::selection::select_only(me, &[s], false);
        }
        capture = o.capture;
    }
    if !me.app.active_tool.locked && me.app.active_tool.ty == ToolType::Text {
        me.app.active_tool = board_model::actions::update_active_tool(&me.app, ToolType::Selection);
    }
    me.commit(Some(if capture { CaptureUpdateAction::Immediately } else { CaptureUpdateAction::Eventually }));
}

/// The editor follows zoom, scroll and style changes (`updateWysiwygStyle`).
pub fn restyle(me: &mut Editor) {
    let view = edit_view(me);
    let Some(t) = &mut me.text else { return };
    if !t.restyle { return; }
    t.restyle = false;
    t.layout = t.session.update_style(&mut me.scene, &view).layout;
    me.fx.text_editor = true;
}

/// An alt-press on the field (`onPointerDown`, `handOverTextEditorPress`):
/// the edit ends as by the keyboard (the text stays selected) and the press
/// goes to the canvas as a press on the text, or its container, for an
/// alt-drag to duplicate. False: not such a press.
pub fn hand_over(me: &mut Editor, at: [f64; 2], mods: crate::canvas::Mods) -> bool {
    if !mods.alt || mods.ctrl_or_cmd() || !matches!(me.app.active_tool.ty, ToolType::Selection | ToolType::Lasso) { return false; }
    let Some(id) = me.text.as_ref().map(|t| t.session.element_id.clone()) else { return false };
    submit(me, true);
    me.pointer = at;
    let p = me.scene_point(at);
    crate::tools::selection::down_handed_over(me, p, mods, &id);
    true
}
