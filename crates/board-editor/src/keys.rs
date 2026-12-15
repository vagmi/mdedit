//! The board's keyboard, after Excalidraw `actions/shortcuts.ts`, the
//! actions' `keyTest`s (`actions/manager.tsx` runs them) and `App.tsx`'s
//! `onKeyDown` / `onKeyUp` (tool keys, Q, arrows, page keys, Enter, Escape)
//! (from quiet-md's `keys.rs`, its gpui key bindings turned into a table).
//!
//! Keys are named as gpui names them: `escape`, `enter`, `backspace`,
//! `delete`, `tab`, `left` / `right` / `up` / `down`, `pageup` /
//! `pagedown`, `space`, or the character typed (`a`, `1`, `?`, `]`).
//! `cmd` in a binding is the platform's command key: ⌘ on the Mac, Ctrl
//! elsewhere (`Mods::ctrl_or_cmd`). Not here yet (the chrome's, B4/B6):
//! the eye dropper (⇧S, I, ⇧G), G / S / ⇧F opening the pickers, Tab's
//! shape switch, the element-link dialog, find (⌘F) and the palette (⌘/).

use crate::Hooks;
use crate::action::{BoardAction, Layer, Tool};
use crate::canvas::Mods;
use crate::editor::Editor;
use board_model::align::{Axis, Position};
use board_model::app_state::ToolType;
use board_model::consts::{ELEMENT_SHIFT_TRANSLATE_AMOUNT, ELEMENT_TRANSLATE_AMOUNT};
use board_model::flowchart::LinkDirection;
use board_model::history::CaptureUpdateAction;
use board_model::selection::{SelectedOpts, get_selected_elements};

/// What a bound key does.
#[derive(Clone, Debug)]
enum Act {
    Run(BoardAction),
    Escape,
    Enter,
    PastePlain,
    SubmitText,
    TextIndent(bool),
    TextZoom(fn(board_model::viewport::Viewport, board_model::viewport::Canvas, Option<[f64; 2]>, Option<&board_model::viewport::ScrollConstraints>) -> board_model::viewport::Viewport),
    FontStep(bool),
    Nudge([f64; 2], bool),
    Flow(LinkDirection),
    Nav(LinkDirection),
    Page(bool, bool),
}

/// Where a binding applies (quiet-md's key contexts).
#[derive(Clone, Copy, PartialEq)]
enum Ctx {
    /// The board, view mode too.
    Board,
    /// The board, not in view mode (editing keys).
    Edit,
    /// The text editor.
    Text,
}

/// The bindings: (keys, what, where). Written for the Mac's ⌘ as `cmd`.
fn bindings() -> Vec<(&'static str, Act, Ctx)> {
    use Act::*;
    use BoardAction as B;
    use Ctx::*;
    let (front, back) = if cfg!(target_os = "macos") { ("cmd-alt-]", "cmd-alt-[") } else { ("cmd-shift-]", "cmd-shift-[") };
    vec![
        ("escape", Escape, Board),
        ("enter", Enter, Edit),
        ("cmd-enter", Enter, Edit),
        ("cmd-z", Run(B::Undo), Edit),
        ("cmd-shift-z", Run(B::Redo), Edit),
        ("cmd-y", Run(B::Redo), Edit),
        ("cmd-a", Run(B::SelectAll), Edit),
        ("backspace", Run(B::Delete), Edit),
        ("delete", Run(B::Delete), Edit),
        ("cmd-d", Run(B::Duplicate), Edit),
        ("cmd-c", Run(B::Copy), Edit),
        ("cmd-x", Run(B::Cut), Edit),
        ("cmd-v", Run(B::Paste), Edit),
        ("cmd-shift-v", PastePlain, Edit),
        ("cmd-alt-c", Run(B::CopyStyles), Edit),
        ("cmd-alt-v", Run(B::PasteStyles), Edit),
        ("cmd-g", Run(B::Group), Edit),
        ("cmd-shift-g", Run(B::Ungroup), Edit),
        ("cmd-]", Run(B::Layer(Layer::Forward)), Edit),
        ("cmd-[", Run(B::Layer(Layer::Backward)), Edit),
        (front, Run(B::Layer(Layer::Front)), Edit),
        (back, Run(B::Layer(Layer::Back)), Edit),
        ("shift-h", Run(B::FlipHorizontal), Edit),
        ("shift-v", Run(B::FlipVertical), Edit),
        ("cmd-shift-l", Run(B::ToggleLock), Edit),
        ("cmd-'", Run(B::ToggleGrid), Board),
        ("alt-s", Run(B::ToggleSnap), Edit),
        ("alt-z", Run(B::ToggleZenMode), Board),
        ("alt-r", Run(B::ToggleViewMode), Board),
        ("alt-/", Run(B::ToggleStats), Board),
        ("shift-alt-d", Run(B::ToggleAppearance), Board),
        ("cmd-=", Run(B::ZoomIn), Board),
        ("cmd-+", Run(B::ZoomIn), Board),
        ("shift-=", Run(B::ZoomIn), Board),
        ("cmd--", Run(B::ZoomOut), Board),
        ("shift--", Run(B::ZoomOut), Board),
        ("cmd-0", Run(B::ResetZoom), Board),
        ("shift-0", Run(B::ResetZoom), Board),
        ("shift-1", Run(B::ZoomToFit), Board),
        ("shift-!", Run(B::ZoomToFit), Board),
        ("shift-2", Run(B::ZoomToSelection), Board),
        ("shift-@", Run(B::ZoomToSelection), Board),
        ("shift-3", Run(B::ZoomToFitSelection), Board),
        ("shift-#", Run(B::ZoomToFitSelection), Board),
        ("shift-alt-c", Run(B::CopyAsPng), Edit),
        ("cmd-shift-e", Run(B::ExportImage), Board),
        ("cmd-shift-s", Run(B::SaveToDisk), Board),
        ("alt-h", Run(B::Distribute(Axis::X)), Edit),
        ("alt-v", Run(B::Distribute(Axis::Y)), Edit),
        ("pageup", Page(false, false), Board),
        ("pagedown", Page(true, false), Board),
        ("shift-pageup", Page(false, true), Board),
        ("shift-pagedown", Page(true, true), Board),
        ("shift-?", Run(B::ShowHelp), Board),
        ("?", Run(B::ShowHelp), Board),
        ("cmd-k", Run(B::Link), Edit),
        ("cmd-shift-up", Run(B::Align(Axis::Y, Position::Start)), Edit),
        ("cmd-shift-down", Run(B::Align(Axis::Y, Position::End)), Edit),
        ("cmd-shift-left", Run(B::Align(Axis::X, Position::Start)), Edit),
        ("cmd-shift-right", Run(B::Align(Axis::X, Position::End)), Edit),
        ("cmd-shift-.", FontStep(true), Edit),
        ("cmd-shift->", FontStep(true), Edit),
        ("cmd-shift-,", FontStep(false), Edit),
        ("cmd-shift-<", FontStep(false), Edit),
        ("left", Nudge([-1., 0.], false), Edit),
        ("right", Nudge([1., 0.], false), Edit),
        ("up", Nudge([0., -1.], false), Edit),
        ("down", Nudge([0., 1.], false), Edit),
        ("shift-left", Nudge([-1., 0.], true), Edit),
        ("shift-right", Nudge([1., 0.], true), Edit),
        ("shift-up", Nudge([0., -1.], true), Edit),
        ("shift-down", Nudge([0., 1.], true), Edit),
        ("cmd-left", Flow(LinkDirection::Left), Edit),
        ("cmd-right", Flow(LinkDirection::Right), Edit),
        ("cmd-up", Flow(LinkDirection::Up), Edit),
        ("cmd-down", Flow(LinkDirection::Down), Edit),
        ("alt-left", Nav(LinkDirection::Left), Edit),
        ("alt-right", Nav(LinkDirection::Right), Edit),
        ("alt-up", Nav(LinkDirection::Up), Edit),
        ("alt-down", Nav(LinkDirection::Down), Edit),
        // in the text editor (`textWysiwyg`'s `onkeydown`): ⌘Enter submits,
        // ⌘] / ⌘[ indent, the zoom about the caret, the font size
        ("cmd-enter", SubmitText, Text),
        ("escape", SubmitText, Text),
        ("cmd-]", TextIndent(false), Text),
        ("cmd-[", TextIndent(true), Text),
        ("cmd-=", TextZoom(board_model::viewport::zoom_in), Text),
        ("cmd-+", TextZoom(board_model::viewport::zoom_in), Text),
        ("cmd--", TextZoom(board_model::viewport::zoom_out), Text),
        ("cmd-0", TextZoom(board_model::viewport::reset_zoom), Text),
        ("cmd-shift-.", FontStep(true), Text),
        ("cmd-shift->", FontStep(true), Text),
        ("cmd-shift-,", FontStep(false), Text),
        ("cmd-shift-<", FontStep(false), Text),
    ]
}

/// Whether `binding` ("cmd-shift-z") is the key with exactly these modifiers.
fn matches(binding: &str, key: &str, m: Mods) -> bool {
    // the key is the last part ("cmd--" is cmd and "-")
    let (mods, k) = match binding.rsplit_once('-') {
        Some((a, "")) => (a.strip_suffix('-').unwrap_or(a), "-"),
        Some((a, b)) => (a, b),
        None => ("", binding),
    };
    let has = |n: &str| mods.split('-').any(|p| p == n);
    // a shifted character is its key with shift, however it was written
    let (bk, bshift) = unshift(k, has("shift"));
    let (ek, eshift) = unshift(key, m.shift);
    if !bk.eq_ignore_ascii_case(ek) { return false; }
    let ctrl_is_cmd = !cfg!(target_os = "macos");
    has("cmd") == m.ctrl_or_cmd() && bshift == eshift && has("alt") == m.alt && (ctrl_is_cmd || has("ctrl") == m.ctrl)
}

/// The US layout's shifted characters as (key, shift): gpui reports ⇧1 as
/// `!` without shift, the DOM as `!` with it, and the table writes either.
fn unshift(key: &str, shift: bool) -> (&str, bool) {
    const PAIRS: [(&str, &str); 21] = [
        ("!", "1"), ("@", "2"), ("#", "3"), ("$", "4"), ("%", "5"), ("^", "6"), ("&", "7"), ("*", "8"), ("(", "9"), (")", "0"),
        ("_", "-"), ("+", "="), ("{", "["), ("}", "]"), ("|", "\\"), (":", ";"), ("\"", "'"), ("<", ","), (">", "."), ("?", "/"), ("~", "`"),
    ];
    match PAIRS.iter().find(|(s, _)| *s == key) {
        Some((_, base)) => (base, true),
        None => (key, shift),
    }
}

fn lookup(me: &Editor, key: &str, m: Mods) -> Option<Act> {
    let editing_text = me.text.is_some();
    bindings().into_iter().find(|(b, _, ctx)| {
        let here = match ctx { Ctx::Text => editing_text, Ctx::Board => !editing_text, Ctx::Edit => !editing_text && !me.app.view_mode_enabled };
        here && matches(b, key, m)
    }).map(|(_, a, _)| a)
}

/// A key goes down: a binding, else the tool keys.
pub fn key_down(me: &mut Editor, key: &str, m: Mods) {
    if key == "space" && me.text.is_none() && !me.space { me.space = true; me.fx.redraw = true; }
    if let Some(a) = lookup(me, key, m) {
        run_act(me, a, m);
        return;
    }
    if me.text.is_none() { tool_key(me, key, m); }
}

fn run_act(me: &mut Editor, a: Act, m: Mods) {
    match a {
        Act::Run(b) => me.run(b),
        Act::Escape => escape(me),
        Act::Enter => enter(me, m),
        Act::PastePlain => crate::run::paste(me, true),
        Act::SubmitText => crate::text_editor::submit(me, true),
        Act::TextIndent(out) => crate::text_editor::indent_lines(me, out),
        Act::TextZoom(f) => text_zoom(me, f),
        Act::FontStep(bigger) => crate::run::font_step(me, bigger),
        Act::Nudge(dir, big) => nudge(me, dir, big),
        Act::Flow(d) => crate::tools::flowchart::create(me, d),
        Act::Nav(d) => crate::tools::flowchart::navigate(me, d),
        Act::Page(down, shift) => page(me, down, shift),
    }
}

/// Tool keys (`findShapeByKey`) and Q (tool lock), with no modifiers but
/// Shift for digits' symbols.
fn tool_key(me: &mut Editor, key: &str, m: Mods) {
    let cmd = m.ctrl_or_cmd();
    // view mode: of the tools only the hand and the laser
    if me.app.view_mode_enabled && !(matches!(key, "h" | "k") && !cmd && !m.alt && !m.ctrl && !m.shift) { return; }
    let drawing = me.gesture.as_ref().is_some_and(|g| !matches!(g, crate::canvas::Gesture::Pan { .. }));
    // ⇧X: draw to shape (`TOOLS.autoshape`: X with Shift; X alone is the pen's)
    if key == "x" && m.shift && !m.cmd && !m.ctrl && !m.alt && !drawing {
        me.set_tool(Tool::Autoshape);
        return;
    }
    if m.cmd || m.ctrl || m.alt || m.shift { return; }
    // not while something is being drawn, boxed or dragged; a pan is fine
    if drawing { return; }
    if key == "q" { me.run(BoardAction::ToggleToolLock); return; }
    // `actionToggleWrap`: something selected
    if key == "w" {
        if board_model::actions::can_toggle_wrap(me.elements(), &me.app) { me.run(BoardAction::ToggleWrap); }
        return;
    }
    // the pen also takes X (`letterKey: [P, X]`)
    let key = if key == "x" { "p" } else { key };
    let tools = [Tool::Selection, Tool::Rectangle, Tool::Diamond, Tool::Ellipse, Tool::Arrow, Tool::Line, Tool::FreeDraw, Tool::Text, Tool::Image, Tool::Eraser, Tool::Hand, Tool::Frame, Tool::StickyNote, Tool::Laser, Tool::BucketFill];
    let Some(t) = tools.into_iter().find(|t| t.shortcut().is_some_and(|(l, n)| l == key || n.is_some_and(|n| n.to_string() == key))) else { return };
    if t == Tool::Image {
        me.run(BoardAction::InsertImage);
    } else if t == Tool::Arrow && me.tool() == Tool::Arrow {
        // the arrow tool again: the next arrow type (sharp → round → elbow)
        me.app.current_item_arrow_type = me.app.current_item_arrow_type.next();
        me.commit(None);
    } else if t == Tool::BucketFill && me.tool() == Tool::BucketFill {
        // B again: the bucket's next color (`cycleBackgroundColor`)
        crate::tools::bucket::cycle(me);
    } else if t == Tool::Selection {
        // V / 1: whichever selection tool is preferred
        me.set_tool(crate::tool_of(me.app.preferred_selection_tool.ty));
    } else if matches!(t, Tool::Hand | Tool::Eraser) && me.tool() == t {
        let back = me.app.active_tool.last_active_tool.map(crate::tool_of).unwrap_or(Tool::Selection);
        me.set_tool(back);
    } else {
        me.set_tool(t);
    }
}

/// Escape: finish or cancel what's going on, then leave a group or the
/// selection, then the tool; with nothing left, close the board.
fn escape(me: &mut Editor) {
    if crate::tools::flowchart::cancel(me) { return; }
    if crate::tools::crop::finish(me) { return; }
    if me.menu.is_some() { me.menu = None; me.fx.redraw = true; return; }
    if me.help { me.help = false; me.fx.redraw = true; return; }
    // a pending center click goes with the tool (`AppTextTool.cancel`)
    if matches!(me.gesture, Some(crate::canvas::Gesture::TextPending(_))) { me.gesture = None; me.text_tool_hover = None; }
    if me.gesture.is_some() { return; }
    if me.multi.is_some() { crate::tools::linear::finalize(me); return; }
    if me.linear.as_ref().is_some_and(|l| l.is_editing) {
        // `actionFinalize`
        let m = me.m.clone();
        let hooks = Hooks(&*m);
        let le = me.linear.clone().unwrap();
        let ctx = crate::lctx(&me.app, &hooks, false);
        let (_, next) = board_model::linear::finalize_element(&le.element_id, Some(&le), &Default::default(), &mut me.scene, &ctx);
        me.set_linear(next.map(|l| board_model::linear::LinearElementEditor { is_editing: false, ..l }));
        me.commit(Some(CaptureUpdateAction::Immediately));
        return;
    }
    let tool = me.app.active_tool.ty;
    if !me.app.selected_element_ids.is_empty() || me.app.editing_group_id.is_some() || tool != ToolType::Selection {
        me.run(BoardAction::Deselect);
        return;
    }
    me.close();
}

/// Enter: edit the selected text or label, open the line editor (⌘ for
/// arrows), crop an image. (Renaming a frame is the view's, B4.)
fn enter(me: &mut Editor, m: Mods) {
    if me.multi.is_some() { crate::tools::linear::finalize(me); return; }
    if crate::tools::crop::finish(me) { return; }
    let sel: Vec<_> = me.selected_elements().into_iter().cloned().collect();
    let [e] = sel.as_slice() else { return };
    if e.is_image() { crate::tools::crop::start(me, &e.id); return; }
    if m.ctrl_or_cmd() || e.is_line() {
        if e.is_linear() && !me.linear.as_ref().is_some_and(|l| l.is_editing && l.element_id == e.id) && !e.is_elbow_arrow() {
            me.store.schedule_capture();
            me.run(BoardAction::ToggleLinearEditor);
        }
    } else if e.is_text() || board_model::text::is_valid_text_container(e.ty()) {
        let c = board_model::text::get_container_center(e, &me.scene);
        let container = (!e.is_text()).then(|| e.id.clone());
        crate::tools::text::start_editing(me, c, container, true, None);
    }
}

/// ⌘= / ⌘- / ⌘0 in the text editor: the zoom about the text (upstream's
/// caret, `getCaretZoomAnchor`; the host's field knows the caret), the editor
/// following.
fn text_zoom(me: &mut Editor, f: fn(board_model::viewport::Viewport, board_model::viewport::Canvas, Option<[f64; 2]>, Option<&board_model::viewport::ScrollConstraints>) -> board_model::viewport::Viewport) {
    let c = me.canvas();
    let at = me.text.as_ref().and_then(|t| t.layout.as_ref()).map(|l| [l.placement.anchor[0].clamp(0., c.width), l.placement.anchor[1].clamp(0., c.height)]);
    let v = f(me.viewport(), c, at, None);
    me.set_viewport(v);
}

/// PageUp / PageDown (⇧: left / right): a page (`maybeHandlePageScrollKeyDown`).
fn page(me: &mut Editor, down: bool, shift: bool) {
    let v = board_model::viewport::page_scroll(me.viewport(), me.canvas(), down, shift);
    me.set_viewport(v);
}

/// A key comes up (`onKeyUp`): after arrow keys moved the selection, the
/// moved arrows' bindings settle. As upstream, the moves aren't an undo step
/// of their own: they go with the next one captured.
pub fn key_up(me: &mut Editor, key: &str, m: Mods) {
    if key == "space" && me.space { me.space = false; me.fx.redraw = true; }
    crate::tools::flowchart::key_up(me, key, m);
    if !matches!(key, "left" | "right" | "up" | "down") || !std::mem::take(&mut me.nudged) { return; }
    let ms = me.m.clone();
    let hooks = Hooks(&*ms);
    let ctx = board_model::binding::BindingCtx { hooks: &hooks, ..board_model::binding::BindingCtx::from_app(&me.app) };
    let sel: Vec<String> = me.selected_elements().iter().map(|e| e.id.clone()).collect();
    board_model::binding::rebind_after_nudge(&sel, &mut me.scene, &ctx);
    me.commit(None);
}

/// Arrow keys: move the selection one pixel (Shift: 5), or a grid step,
/// uncaptured (upstream's `onKeyDown`).
fn nudge(me: &mut Editor, dir: [f64; 2], big: bool) {
    let grid = me.app.grid_mode_enabled.then_some(me.app.grid_size);
    let step = match grid { Some(g) => if big { ELEMENT_TRANSLATE_AMOUNT } else { g }, None => if big { ELEMENT_SHIFT_TRANSLATE_AMOUNT } else { ELEMENT_TRANSLATE_AMOUNT } };
    let (dx, dy) = (dir[0] * step, dir[1] * step);
    let els = me.scene.elements_including_deleted().to_vec();
    let sel: Vec<_> = get_selected_elements(&els, &me.app.selected_element_ids, SelectedOpts { include_bound_text_element: true, include_elements_in_frames: true });
    if sel.is_empty() { return; }
    let ids: rustc_hash::FxHashSet<String> = sel.iter().map(|e| e.id.clone()).collect();
    let frame_arrows = board_model::binding::get_frame_arrow_ids_to_reattach(&sel);
    let moved: Vec<String> = sel.iter().filter(|e| !e.is_binding_element(false) || frame_arrows.contains(&e.id) || !board_model::binding::is_bound_to_element_not_in(e, &ids)).map(|e| e.id.clone()).collect();
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    let simul: rustc_hash::FxHashSet<String> = moved.iter().cloned().collect();
    for id in &moved {
        if frame_arrows.contains(id) { continue; }
        me.scene.mutate_element(id, true, |e| { e.x += dx; e.y += dy; });
        board_model::binding::update_bound_elements(id, &mut me.scene, &board_model::binding::UpdateBoundOpts { simultaneously_updated: Some(&simul), changed_elements: &[] }, &hooks);
    }
    board_model::binding::move_frame_arrows(&frame_arrows, [dx, dy], &mut me.scene, None, &hooks);
    board_model::frame::remove_arrows_without_end_in_frame(&moved, &mut me.scene);
    me.nudged = true;
    me.commit(None);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(s: &str) -> Mods {
        let cmd_is_ctrl = !cfg!(target_os = "macos");
        Mods { shift: s.contains('s'), alt: s.contains('a'), cmd: s.contains('c') && !cmd_is_ctrl, ctrl: s.contains('c') && cmd_is_ctrl }
    }

    #[test]
    fn bindings_match_exactly() {
        assert!(matches("cmd-z", "z", mods("c")));
        assert!(!matches("cmd-z", "z", mods("cs")));
        assert!(matches("cmd-shift-z", "z", mods("cs")));
        assert!(matches("cmd--", "-", mods("c")));
        assert!(matches("shift--", "-", mods("s")));
        assert!(matches("escape", "escape", mods("")));
        assert!(!matches("escape", "escape", mods("s")));
        assert!(matches("?", "?", mods("")));
        assert!(matches("shift-?", "?", mods("s")));
    }

    /// gpui on macOS reports shift with punctuation as the shifted
    /// character, shift dropped; the DOM keeps shift. Both match either way
    /// the table writes a binding.
    #[test]
    fn shifted_characters_match_both_spellings() {
        // ⇧1 (zoom to fit): gpui "!" without shift, DOM "!" with shift
        assert!(matches("shift-1", "!", mods("")));
        assert!(matches("shift-1", "!", mods("s")));
        assert!(matches("shift-!", "!", mods("")));
        assert!(matches("shift-1", "1", mods("s")));
        // ⇧= zooms in; plain = doesn't
        assert!(matches("shift-=", "+", mods("")));
        assert!(!matches("shift-=", "=", mods("")));
        // ⌘⇧> (font size up), gpui "cmd->"
        assert!(matches("cmd-shift-.", ">", mods("c")));
        assert!(matches("cmd-shift->", ">", mods("c")));
        // ⌘- is not ⌘_
        assert!(matches("cmd--", "-", mods("c")));
        assert!(!matches("cmd--", "_", mods("c")));
        assert!(matches("shift--", "_", mods("")));
    }
}
