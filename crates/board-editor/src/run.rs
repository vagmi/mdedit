//! `Editor::run`: every `BoardAction` through the model's `actions/*` (one
//! function per upstream action), recorded per its `captureUpdate`, plus
//! what upstream's action manager does around them: undo / redo with the
//! history hooks, the clipboard (`actionClipboard.tsx`, `App.clipboard.ts`:
//! the `excalidraw/clipboard` JSON as text, which excalidraw.com pastes;
//! pasted text, HTML and images), copy / paste styles, grid and snapping.

use crate::editor::Editor;
use crate::action::{BoardAction, End, Layer};
use board_model::actions::*;
use board_model::align::Alignment;
use board_model::app_state::{StrokeRoundness, StrokeWidthKey, ToolType};
use board_model::binding::BindingHistoryHooks;
use board_model::clipboard::{PasteContent, PasteOpts, add_elements_from_paste_or_library, copy_to_clipboard, get_elements_to_copy, parse_clipboard, restore_pasted_elements, route_paste, text_elements_from_paste};
use board_model::history::CaptureUpdateAction;
use board_model::selection::{SelectedOpts, get_selected_elements};
use board_model::text::get_text_from_elements;
use board_model::text::TextHooks;
use board_model::types::StartOrEnd;
use crate::{FIT_OFFSETS, Hooks};
use crate::editor::ClipboardData;

pub fn run(me: &mut Editor, a: BoardAction) {
    // an action (picked from it or not) shuts the context menu
    if me.menu.take().is_some() { me.fx.redraw = true; }
    // view mode runs only its own (`ActionManager`: `viewMode: true`)
    if me.app.view_mode_enabled && !a.in_view_mode() { return; }
    // the preferences kept in the app's (`prefs.rs`)
    let pref = matches!(a, BoardAction::ToggleSnap | BoardAction::ToggleGrid | BoardAction::ToggleArrowBinding | BoardAction::ToggleShowHints | BoardAction::ToggleMidpointSnapping
        | BoardAction::ToggleZenMode | BoardAction::ToggleStats | BoardAction::ToggleStatsPanel(_) | BoardAction::BoxSelection(_) | BoardAction::InputDevice(_));
    // viewport-only actions: no element copy, no store commit (its diff is
    // linear in the scene; the viewport isn't recorded anyway)
    match a {
        BoardAction::ZoomIn => return me.zoom_in(),
        BoardAction::ZoomOut => return me.zoom_out(),
        BoardAction::ResetZoom => return me.reset_zoom(),
        BoardAction::ZoomToFit => return me.zoom_to_fit(),
        BoardAction::ZoomToSelection | BoardAction::ZoomToFitSelection => {
            let f = if a == BoardAction::ZoomToSelection { action_zoom_to_fit_selection_in_viewport } else { action_zoom_to_fit_selection };
            let r = f(me.scene.elements_including_deleted(), &me.app, me.canvas(), Some(FIT_OFFSETS), None);
            if let Some(n) = r.app_state { me.set_viewport(n.viewport()); }
            return;
        }
        BoardAction::ShowHelp => { me.help = !me.help; me.fx.redraw = true; return; }
        // the host's dialogs and panels (the link editor, the library, export, the theme)
        BoardAction::Link | BoardAction::CopyElementLink | BoardAction::LinkToElement | BoardAction::AddToLibrary | BoardAction::ToggleLibrary
            | BoardAction::ExportImage | BoardAction::SaveToDisk | BoardAction::LoadScene | BoardAction::ToggleAppearance => {
            me.finish_pending();
            me.fx.request = Some(crate::editor::HostRequest::Action(a));
            return;
        }
        _ => {}
    }
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    // style changes reach the text being edited; others end it first
    let style = matches!(a, BoardAction::StrokeColor(_) | BoardAction::BackgroundColor(_) | BoardAction::FontSize(_) | BoardAction::FontFamily(_) | BoardAction::TextAlign(_) | BoardAction::VerticalAlign(_) | BoardAction::Opacity(_));
    if !style { me.finish_pending(); }
    // a pick applies to the elements as they were, not the preview
    if matches!(a, BoardAction::FontFamily(_)) { font_restore(me); }
    let (els, app) = (me.scene.elements_including_deleted().to_vec(), me.app.clone());
    let r = match a {
        BoardAction::Undo | BoardAction::Redo => { history(me, a == BoardAction::Undo); return; }
        BoardAction::SelectAll => action_select_all(&els, &app),
        BoardAction::Deselect => action_deselect(&els, &app),
        BoardAction::Delete => {
            if me.linear.as_ref().is_some_and(|l| l.is_editing) { delete_points(me); return; }
            action_delete_selected(&els, &app, false)
        }
        BoardAction::Duplicate => { duplicate(me); return; }
        BoardAction::Copy => { copy(me); return; }
        BoardAction::CopyAsSvg => { copy_picture(me, false); return; }
        BoardAction::CopyAsPng => { copy_picture(me, true); return; }
        BoardAction::Cut => { copy(me); action_delete_selected(&els, &app, false) }
        BoardAction::Paste => { paste(me, false); return; }
        BoardAction::CopyStyles => { me.copied_styles = action_copy_styles(&els, &app); me.fx.toast = Some("Copied styles.".into()); return; }
        BoardAction::PasteStyles => action_paste_styles(&els, &app, &me.copied_styles.clone(), &*m, &hooks),
        BoardAction::Group => action_group(&els, &app),
        BoardAction::Ungroup => action_ungroup(&els, &app),
        BoardAction::Layer(Layer::Forward) => action_bring_forward(&els, &app),
        BoardAction::Layer(Layer::Backward) => action_send_backward(&els, &app),
        BoardAction::Layer(Layer::Front) => action_bring_to_front(&els, &app),
        BoardAction::Layer(Layer::Back) => action_send_to_back(&els, &app),
        BoardAction::Align(axis, position) => action_align(&els, &app, Alignment { position, axis }, &hooks),
        BoardAction::Distribute(axis) => action_distribute(&els, &app, axis, &hooks),
        BoardAction::FlipHorizontal => action_flip_horizontal(&els, &app, &*m, &hooks),
        BoardAction::FlipVertical => action_flip_vertical(&els, &app, &*m, &hooks),
        BoardAction::ToggleLock => action_toggle_element_lock(&els, &app),
        BoardAction::UnlockAll => action_unlock_all_elements(&els, &app),
        BoardAction::ToggleCrop => {
            // `actionToggleCropEditor`
            let sel = me.selected_elements();
            if me.app.cropping_element_id.is_some() || sel.len() != 1 || !sel[0].is_image() { return; }
            let mut a = app.clone();
            (a.is_cropping, a.cropping_element_id) = (false, Some(sel[0].id.clone()));
            ActionResult::new(None, Some(a), CaptureUpdateAction::Immediately)
        }
        BoardAction::FrameFromSelection => action_wrap_selection_in_frame(&els, &app),
        BoardAction::RemoveFromFrame => action_remove_all_elements_from_frame(&els, &app),
        BoardAction::StrokeColor(c) => action_change_stroke_color(&els, &app, &c),
        BoardAction::BackgroundColor(c) => action_change_background_color(&els, &app, &c),
        BoardAction::ViewBackgroundColor(c) => action_change_view_background_color(&app, &c),
        BoardAction::BucketFillColor(c) => { let mut a = app.clone(); a.current_item_background_color = c; ActionResult::new(None, Some(a), CaptureUpdateAction::Eventually) }
        BoardAction::CopyText => {
            let sel: Vec<_> = get_selected_elements(&els, &app.selected_element_ids, SelectedOpts { include_bound_text_element: true, ..Default::default() }).into_iter().cloned().collect();
            write_clipboard(me, get_text_from_elements(&sel, "\n\n"));
            return;
        }
        BoardAction::SelectAllInFrame => action_select_all_elements_in_frame(&els, &app),
        BoardAction::TextAutoResize => action_text_auto_resize(&els, &app, None, &*m, &hooks),
        BoardAction::UnbindText | BoardAction::BindText | BoardAction::WrapTextInContainer => { bound_text(me, a); return; }
        BoardAction::ToggleWrap => {
            let mut mem = std::mem::take(&mut me.wrap);
            let r = action_toggle_wrap(&els, &app, &mut mem, &*m, &hooks);
            me.wrap = mem;
            r
        }
        BoardAction::SwitchShape(to, back) => {
            // the shape-switch popup's cache: the selection as it was when it opened
            let cache = me.convert_cache.get_or_insert_with(board_model::actions::ConversionCache::default).clone();
            let t = get_conversion_type_from_elements(&me.selected_elements());
            let r = convert_element_types(&els, &app, t, to, back, &cache, &*m, &hooks);
            // the converted line gets a new editor (its points changed)
            me.linear = None;
            r
        }
        BoardAction::FillStyle(f) => action_change_fill_style(&els, &app, f),
        BoardAction::StrokeWidth(w) => action_change_stroke_width(&els, &app, if w <= 1. { StrokeWidthKey::Thin } else if w <= 2. { StrokeWidthKey::Medium } else { StrokeWidthKey::Bold }),
        BoardAction::StrokeStyle(s) => action_change_stroke_style(&els, &app, s),
        BoardAction::Roughness(r) => action_change_sloppiness(&els, &app, r),
        BoardAction::ClearCanvas => action_clear_canvas(&els, &app),
        BoardAction::Opacity(o) => action_change_opacity(&els, &app, o),
        BoardAction::FontSize(s) => action_change_font_size(&els, &app, s, &*m, &hooks),
        BoardAction::FontFamily(f) => action_change_font_family(&els, &app, f, false, &*m, &hooks),
        BoardAction::TextAlign(t) => action_change_text_align(&els, &app, t, &*m, &hooks),
        BoardAction::VerticalAlign(v) => action_change_vertical_align(&els, &app, v, &*m, &hooks),
        BoardAction::Roundness(r) => action_change_roundness(&els, &app, if r { StrokeRoundness::Round } else { StrokeRoundness::Sharp }),
        BoardAction::TogglePolygon => action_toggle_polygon(&els, &app),
        BoardAction::FreedrawMode(v) => action_change_freedraw_mode(&els, &app, v),
        BoardAction::Arrowhead(end, h) => action_change_arrowhead(&els, &app, if end == End::Start { StartOrEnd::Start } else { StartOrEnd::End }, h),
        BoardAction::ArrowType(t) => action_change_arrow_type(&els, &app, t),
        BoardAction::ZoomIn | BoardAction::ZoomOut | BoardAction::ResetZoom | BoardAction::ZoomToFit | BoardAction::ZoomToSelection | BoardAction::ZoomToFitSelection | BoardAction::ShowHelp
            | BoardAction::Link | BoardAction::CopyElementLink | BoardAction::LinkToElement | BoardAction::AddToLibrary | BoardAction::ToggleLibrary
            | BoardAction::ExportImage | BoardAction::SaveToDisk | BoardAction::LoadScene | BoardAction::ToggleAppearance => unreachable!(),
        BoardAction::ToggleGrid => {
            let mut a = app.clone();
            a.grid_mode_enabled = !a.grid_mode_enabled;
            a.objects_snap_mode_enabled = false;
            ActionResult::new(None, Some(a), CaptureUpdateAction::Eventually)
        }
        BoardAction::ToggleSnap => {
            let mut a = app.clone();
            a.objects_snap_mode_enabled = !a.objects_snap_mode_enabled;
            a.grid_mode_enabled = false;
            ActionResult::new(None, Some(a), CaptureUpdateAction::Eventually)
        }
        BoardAction::ToggleArrowBinding => {
            let mut a = app.clone();
            a.binding_preference = !a.binding_preference;
            a.is_binding_enabled = a.binding_preference;
            ActionResult::new(None, Some(a), CaptureUpdateAction::Never)
        }
        BoardAction::ToggleShowHints => {
            let mut a = app.clone();
            a.show_hints = !a.show_hints;
            ActionResult::new(None, Some(a), CaptureUpdateAction::Never)
        }
        BoardAction::ToggleMidpointSnapping => {
            let mut a = app.clone();
            a.is_midpoint_snapping_enabled = !a.is_midpoint_snapping_enabled;
            ActionResult::new(None, Some(a), CaptureUpdateAction::Never)
        }
        BoardAction::ToggleToolLock => {
            // `toggleLock`: locks the current tool; unlocking goes back to the
            // preferred selection tool
            let mut a = app.clone();
            let locked = !a.active_tool.locked;
            if !locked { a.active_tool = update_active_tool(&app, app.preferred_selection_tool.ty); }
            a.active_tool.locked = locked;
            if !locked && app.active_tool.ty != a.active_tool.ty {
                // what `setActiveTool` drops on leaving a drawing tool
                me.suggested = None;
                me.snap_lines.clear();
                a.frame_to_highlight = None;
            }
            ActionResult::new(None, Some(a), CaptureUpdateAction::Eventually)
        }
        BoardAction::ToggleZenMode => {
            let mut a = app.clone();
            a.zen_mode_enabled = !a.zen_mode_enabled;
            ActionResult::new(None, Some(a), CaptureUpdateAction::Never)
        }
        BoardAction::ToggleViewMode => view_mode(me),
        BoardAction::ToggleStats => {
            let mut a = app.clone();
            a.stats.open = !a.stats.open;
            ActionResult::new(None, Some(a), CaptureUpdateAction::Never)
        }
        BoardAction::ToggleStatsPanel(bit) => {
            let mut a = app.clone();
            a.stats.panels ^= bit;
            ActionResult::new(None, Some(a), CaptureUpdateAction::Never)
        }
        BoardAction::BoxSelection(m) => { let mut a = app.clone(); a.box_selection_mode = m; ActionResult::new(None, Some(a), CaptureUpdateAction::Never) }
        BoardAction::InputDevice(d) => { let mut a = app.clone(); a.input_device = d; ActionResult::new(None, Some(a), CaptureUpdateAction::Never) }
        BoardAction::InsertImage => { me.set_tool(crate::action::Tool::Image); return; }
        BoardAction::ToggleLinearEditor => {
            let sel = me.selected_elements();
            if !board_model::linear::can_toggle_linear_editor(&sel, me.linear.as_ref()) && !me.linear.as_ref().is_some_and(|l| l.is_editing) { return; }
            let id = me.linear.as_ref().map(|l| l.element_id.clone()).or_else(|| sel.first().map(|e| e.id.clone()));
            let l = me.linear.clone().or_else(|| id.and_then(|id| board_model::linear::LinearElementEditor::new(&id, &mut me.scene, false)));
            me.set_linear(l.map(|l| board_model::linear::toggle_linear_editor(&l)));
            me.commit(Some(CaptureUpdateAction::Immediately));
            return;
        }
    };
    let mut r = r;
    if me.sliding() { r.capture_update = CaptureUpdateAction::Eventually; }
    me.apply(r);
    if pref { me.host.store_prefs(&me.app); }
    // the editor follows style changes
    if style && let Some(t) = &mut me.text { t.restyle = true; }
}

/// `actionToggleViewMode` (⌥R): what's going on ends (the crop, the menus
/// and popups, the unlock popup); the selection goes either way; a drawing
/// tool gives way to the selection tool.
fn view_mode(me: &mut Editor) -> ActionResult {
    let on = !me.app.view_mode_enabled;
    crate::tools::crop::finish(me);
    me.menu = None;
    me.help = false;
    me.convert_cache = None;
    me.clear_selection();
    me.set_linear(None);
    let mut a = me.app.clone();
    a.view_mode_enabled = on;
    a.active_locked_id = None;
    if on && !matches!(a.active_tool.ty, ToolType::Selection | ToolType::Lasso | ToolType::Hand) {
        a.active_tool = update_active_tool(&me.app, a.preferred_selection_tool.ty);
        me.suggested = None;
        me.snap_lines.clear();
    }
    ActionResult::new(None, Some(a), CaptureUpdateAction::Never)
}

/// `actionDuplicateSelection` (⌘D): nothing mid-drag; the selected points
/// while a line is being edited (`duplicateSelectedPoints`); else the
/// selection, then (`advanceListMarkers`, after the commit, as its own undo
/// step) the duplicated list items numbered on.
fn duplicate(me: &mut Editor) {
    if me.gesture.as_ref().is_some_and(|g| matches!(g, crate::canvas::Gesture::Select(s) if s.dragged)) { return; }
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    if let Some(le) = me.linear.clone().filter(|l| l.is_editing) {
        let Some(next) = le.duplicate_selected_points(&mut me.scene, &hooks) else { return };
        me.set_linear(Some(next));
        me.commit(Some(CaptureUpdateAction::Immediately));
        return;
    }
    let before: rustc_hash::FxHashSet<String> = me.scene.elements_including_deleted().iter().map(|e| e.id.clone()).collect();
    let r = action_duplicate_selection(me.scene.elements_including_deleted(), &me.app, &hooks);
    me.apply(r);
    let dups: Vec<String> = me.scene.elements_including_deleted().iter().filter(|e| !before.contains(&e.id)).map(|e| e.id.clone()).collect();
    if !board_model::list_marker::advance_duplicated_list_markers(&dups, &mut me.scene, &*m).is_empty() {
        me.commit(Some(CaptureUpdateAction::Immediately));
    }
}

/// `actionDeleteSelected` while a line is being edited: its selected points
/// (none: nothing, as deleting the line is most likely a slip), all of them
/// the line; the point before the first deleted one is selected after.
fn delete_points(me: &mut Editor) {
    let Some(le) = me.linear.clone() else { return };
    let Some(sel) = le.selected_points_indices.clone().filter(|s| !s.is_empty()) else { return };
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    let n = me.scene.get_non_deleted_element(&le.element_id).and_then(|e| e.points().map(|p| p.len())).unwrap_or(0);
    if sel.len() < n { board_model::linear::delete_points(&mut me.scene, &le.element_id, &sel, Some(&le), &hooks); }
    let gone = sel.len() >= n || me.scene.get_element(&le.element_id).is_none_or(|e| e.is_deleted || e.points().is_none_or(|p| p.len() < 2));
    if gone {
        me.scene.mutate_element(&le.element_id, true, |e| e.is_deleted = true);
        me.clear_selection();
        me.set_linear(None);
    } else {
        me.set_linear(Some(board_model::linear::LinearElementEditor { selected_points_indices: Some(vec![sel[0].saturating_sub(1)]), ..le }));
    }
    me.commit(Some(CaptureUpdateAction::Immediately));
}

/// The font list's hover (`onHover` / `onLeave`): back to the elements as
/// they were when it opened, then (`Some`) the hovered family previewed on
/// the selection, uncaptured.
pub(crate) fn font_preview(me: &mut Editor, family: Option<u32>) {
    font_restore(me);
    let Some(f) = family else { return };
    if me.font_cache.is_none() { return; }
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    let r = action_change_font_family(me.scene.elements_including_deleted(), &me.app, f, true, &*m, &hooks);
    me.apply(r);
    me.font_previewing = true;
}

/// Undoes a preview: the elements it changed go back to their cached state.
pub(crate) fn font_restore(me: &mut Editor) {
    if !std::mem::take(&mut me.font_previewing) { return; }
    let Some(cache) = me.font_cache.as_ref() else { return };
    let changed: Vec<board_model::types::Element> = cache.iter()
        .filter(|c| me.scene.get_element(&c.id).is_some_and(|e| e.version != c.version || e.version_nonce != c.version_nonce)).cloned().collect();
    for c in changed { me.scene.mutate_element(&c.id.clone(), true, move |e| *e = c); }
    me.commit(Some(CaptureUpdateAction::Eventually));
}

/// `actionBoundText.tsx`: unbind the selection's labels (the freed texts
/// join the selection), bind a text to a container, or wrap free texts in
/// new rectangles (selected).
fn bound_text(me: &mut Editor, a: BoardAction) {
    use board_model::text::{bind_text_pair, bind_text_to_container, can_bind_text, unbind_text, wrap_texts_in_containers};
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    let sel: Vec<String> = me.selected_elements().iter().map(|e| e.id.clone()).collect();
    let select: Vec<String> = match a {
        BoardAction::UnbindText => {
            let mut freed = vec![];
            for id in &sel {
                let sticky = me.scene.get_element(id).is_some_and(|e| e.is_sticky_note());
                if let Some(t) = unbind_text(&mut me.scene, id, &*m) {
                    freed.push(t);
                    if sticky { board_model::binding::update_bound_elements(id, &mut me.scene, &Default::default(), &hooks); }
                }
            }
            if freed.is_empty() { return; }
            sel.into_iter().chain(freed).collect()
        }
        BoardAction::BindText => {
            let pair = { let s = me.selected_elements(); can_bind_text(&s, &me.scene).then(|| bind_text_pair(&s)).flatten() };
            let Some((t, c)) = pair else { return };
            bind_text_to_container(&mut me.scene, &t, &c, &*m);
            vec![c]
        }
        _ => {
            let texts: Vec<String> = me.selected_elements().iter().filter(|e| e.is_text() && !e.is_bound_to_container()).map(|e| e.id.clone()).collect();
            if texts.is_empty() { return; }
            // upstream rounds per the default app state, not the current item's
            wrap_texts_in_containers(&mut me.scene, &texts, board_model::app_state::AppState::default().current_item_roundness == StrokeRoundness::Round, &*m)
        }
    };
    let els = me.scene.elements_including_deleted().to_vec();
    let targets: Vec<&board_model::types::Element> = select.iter().filter_map(|id| els.iter().find(|e| e.id == *id && !e.is_deleted)).collect();
    if a == BoardAction::WrapTextInContainer {
        me.app.selected_element_ids = select.iter().cloned().collect();
        me.app.selected_group_ids.clear();
    } else {
        board_model::selection::get_selection_state_for_elements(&targets, &els, &me.app, false).apply(&mut me.app);
    }
    me.sync_linear();
    me.commit(Some(CaptureUpdateAction::Immediately));
}

/// ⌘Z / ⇧⌘Z: not mid-gesture or while editing text.
fn history(me: &mut Editor, undo: bool) {
    if me.gesture.is_some() || me.text.is_some() || me.multi.is_some() { return; }
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    let mut hh = BindingHistoryHooks { text: TextHooks(&*m), hooks: &hooks };
    let els = me.scene.elements_including_deleted().to_vec();
    let out = if undo { me.history.undo(&mut me.store, &els, &me.app, &mut hh) } else { me.history.redo(&mut me.store, &els, &me.app, &mut hh) };
    let Some((next, app)) = out else { return };
    me.scene.replace_all_elements(next);
    // undo restores the observed part (selection, editing group, line editor)
    let vp = me.app.viewport();
    let keep = me.app.clone();
    me.app = board_model::app_state::AppState { active_tool: keep.active_tool, scroll_x: vp.scroll_x, scroll_y: vp.scroll_y, zoom: vp.zoom, ..app };
    me.sync_linear();
    me.commit(Some(CaptureUpdateAction::Never));
}

/// Text for the clipboard (`Effects::clipboard`).
pub(crate) fn write_clipboard(me: &mut Editor, text: String) {
    me.fx.clipboard = Some(ClipboardData { text: Some(text), ..Default::default() });
}

/// `actionCopy`: the selection (with labels and frame children) and its
/// files as `excalidraw/clipboard` JSON, pictures as data URLs (what
/// excalidraw.com pastes).
fn copy(me: &mut Editor) {
    let els = me.scene.elements_including_deleted();
    let sel = get_elements_to_copy(els, &me.app);
    if sel.is_empty() { return; }
    let used: rustc_hash::FxHashSet<&str> = sel.iter().filter_map(|e| e.image().and_then(|i| i.file_id.as_deref())).collect();
    let files: std::collections::BTreeMap<String, board_model::types::FileData> = me.files.iter().filter(|(k, _)| used.contains(k.as_str())).map(|(k, f)| (k.clone(), f.clone())).collect();
    let out = copy_to_clipboard(&sel, Some(&files));
    if let Some((_, json)) = out.into_iter().find(|(t, _)| *t == board_model::image::mime::TEXT) { write_clipboard(me, json); }
}

/// `actionCopyAsSvg` / `actionCopyAsPng` (`exportCanvas("clipboard-svg" |
/// "clipboard")`): the selection with its labels and frame children, or the
/// whole board, as SVG text, or as a picture the host rasterizes at 2×
/// (`ClipboardData::png_svg`, with the scene to embed in it). Unlike
/// upstream's clipboard copies the scene goes along (the SVG `<metadata>`
/// payload, the PNG `tEXt` chunk), so pasting the picture back gives the
/// elements.
fn copy_picture(me: &mut Editor, png: bool) {
    use board_model::export_svg::{SvgExportOpts, export_to_svg};
    let all = me.scene.elements_including_deleted();
    let els: Vec<board_model::types::Element> = if me.app.selected_element_ids.is_empty() { me.scene.non_deleted_elements().cloned().collect() }
        else { get_elements_to_copy(all, &me.app).into_iter().cloned().collect() };
    if els.is_empty() { return; }
    let used: rustc_hash::FxHashSet<&str> = els.iter().filter_map(|e| e.image().and_then(|i| i.file_id.as_deref())).collect();
    let files: std::collections::BTreeMap<_, _> = me.files.iter().filter(|(k, _)| used.contains(k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
    let app = me.app.for_export();
    let scene = board_model::json::serialize_as_json(&els, &app, &files, board_model::file::FILE_SOURCE);
    let opts = SvgExportOpts { background: me.app.view_background_color.clone(), ..Default::default() };
    let svg = export_to_svg(&els, &files, &*me.m, &opts);
    let what = if me.app.selected_element_ids.is_empty() { "canvas" } else { "selection" };
    if png {
        me.fx.clipboard = Some(ClipboardData { png_svg: Some((svg, scene)), ..Default::default() });
        me.fx.toast = Some(format!("Copied {what} to clipboard as PNG (Light mode)"));
    } else {
        let svg = svg.replacen("<metadata></metadata>", &format!("<metadata>{}</metadata>", board_model::encode::encode_svg_base64_payload(&scene)), 1);
        write_clipboard(me, svg);
        me.fx.toast = Some(format!("Copied {what} to clipboard as SVG (Light mode)"));
    }
}

/// A scene from a file or a picture put in at `at` (`addElementsFromPasteOrLibrary`).
pub fn insert_scene(me: &mut Editor, els: &[board_model::types::Element], files: Option<&std::collections::BTreeMap<String, board_model::types::FileData>>, at: [f64; 2], retain_seed: bool) {
    insert_scene_as(me, els, files, at, retain_seed, false)
}

/// `insert_scene` of something made in one piece (a chart): into the frame
/// there only if all of it fits inside.
pub fn insert_whole(me: &mut Editor, els: &[board_model::types::Element], files: Option<&std::collections::BTreeMap<String, board_model::types::FileData>>, at: [f64; 2]) {
    insert_scene_as(me, els, files, at, false, true)
}

fn insert_scene_as(me: &mut Editor, els: &[board_model::types::Element], files: Option<&std::collections::BTreeMap<String, board_model::types::FileData>>, at: [f64; 2], retain_seed: bool, whole: bool) {
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    let frame = me.top_frame_at(at, &Default::default());
    let o = PasteOpts { scene_point: at, grid_size: me.grid(Default::default()), retain_seed, preserve_frame_children_order: false, top_layer_frame: frame.as_deref(), whole, measure: &*m, hooks: &hooks };
    let app = me.app.clone();
    if let Some(r) = add_elements_from_paste_or_library(&mut me.scene, &mut me.files, els, files, &app, &o) {
        r.selection.apply(&mut me.app);
        me.sync_linear();
        me.app.active_tool = update_active_tool(&me.app, ToolType::Selection);
        me.commit(Some(CaptureUpdateAction::Immediately));
    }
}

/// The middle of the canvas, in scene coordinates (`position: "center"`).
pub(crate) fn view_center(me: &Editor) -> [f64; 2] {
    let c = me.canvas();
    me.scene_point([c.offset_left + c.width / 2., c.offset_top + c.height / 2.])
}

/// The scene embedded in a pasted PNG or SVG (`loadFromBlob`), if any.
fn embedded_scene(bytes: &[u8], mime: &str) -> Option<board_model::restore::SceneData> {
    board_model::restore::load_from_blob(bytes, mime, "", None, None, &board_model::restore::RestoreOpts::load()).ok()
}

/// ⌘V (⇧⌘V: text as one element): the host reads its clipboard and sends it
/// back as `Input::Paste` (`paste_data`).
pub fn paste(me: &mut Editor, plain: bool) {
    me.finish_pending();
    me.fx.request = Some(crate::editor::HostRequest::ReadClipboard { plain });
}

/// What was pasted: elements, images, text.
pub fn paste_data(me: &mut Editor, data: ClipboardData, plain: bool) {
    me.finish_pending();
    let parsed = parse_clipboard(data.text.as_deref(), data.html.as_deref(), plain);
    let mimes: Vec<&str> = data.files.iter().map(|(m, _)| m.as_str()).collect();
    let c = me.canvas();
    let inside = me.pointer[0] >= 0. && me.pointer[1] >= 0. && me.pointer[0] <= c.width && me.pointer[1] <= c.height;
    let at = if inside { me.scene_point(me.pointer) } else { view_center(me) };
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    match route_paste(&parsed, &mimes, plain) {
        PasteContent::Elements { elements, files, skeletons } => {
            let els = if skeletons {
                board_model::transform::convert_to_excalidraw_elements(&elements, &board_model::transform::TransformOpts { regenerate_ids: true, measure: &*m, hooks: &hooks }).unwrap_or_default()
            } else { restore_pasted_elements(&elements) };
            let files = files.as_ref().map(|f| board_model::restore::restore_files(Some(f)));
            insert_scene(me, &els, files.as_ref(), at, plain);
        }
        PasteContent::ImageFiles(ix) => {
            // a lone PNG with a scene in it pastes the scene (`insertClipboardContent`)
            if let [i] = ix.as_slice() && let Some((mime, bytes)) = data.files.get(*i).filter(|(m, _)| m == board_model::image::mime::PNG)
                && let Some(s) = embedded_scene(bytes, mime) {
                insert_scene(me, &s.elements, Some(&s.files), at, false);
                return;
            }
            let imgs: Vec<(Vec<u8>, String, Option<String>)> = ix.iter().filter_map(|i| data.files.get(*i))
                .map(|(mime, b)| (b.clone(), mime.rsplit('/').next().unwrap_or("png").replace("svg+xml", "svg").replace("jpeg", "jpg"), None)).collect();
            if imgs.is_empty() && !ix.is_empty() { me.fx.toast = Some("Couldn't insert image. Try again later...".into()); return; }
            crate::tools::image::insert_images(me, imgs, at);
        }
        // the charts dialog is the host's (`openDialog: charts`)
        PasteContent::Spreadsheet { .. } => me.fx.request = Some(crate::editor::HostRequest::Charts(data.text.unwrap_or_default())),
        PasteContent::Text(t) => if !paste_embeds(me, &t, plain, at) { paste_text(me, &t, plain, at) },
        PasteContent::MixedContent(items) => {
            let t: Vec<String> = items.into_iter().filter_map(|i| if let board_model::clipboard::MixedItem::Text(t) = i { Some(t) } else { None }).collect();
            paste_text(me, &t.join("\n"), plain, at);
        }
        PasteContent::SvgText(t) => match embedded_scene(t.as_bytes(), board_model::image::mime::SVG) {
            Some(s) => insert_scene(me, &s.elements, Some(&s.files), at, false),
            None => crate::tools::image::insert_images(me, vec![(t.into_bytes(), "svg".into(), None)], at),
        },
        PasteContent::Nothing => {}
    }
}

/// "Pure embeddable URLs" (`App.clipboard.ts`): text whose every line is a
/// link that can embed pastes as web embeds, side by side 20 apart from the
/// pointer (`insertEmbeddableElement`: top left there, on the grid), selected.
fn paste_embeds(me: &mut Editor, t: &str, plain: bool, at: [f64; 2]) -> bool {
    use board_model::embeddable::{embeddable_urls_from_paste, new_embeddable_for_link};
    let urls = embeddable_urls_from_paste(t, plain);
    if urls.is_empty() { return false; }
    let grid = me.app.grid_mode_enabled.then_some(me.app.grid_size);
    let (mut ids, mut malformed, mut x) = (vec![], false, at[0]);
    for u in &urls {
        let [gx, gy] = board_model::utils::get_grid_point(x, at[1], grid);
        let Some((e, bad)) = new_embeddable_for_link(&board_model::utils::normalize_link(u), gx, gy, &me.app) else { continue };
        malformed |= bad;
        x = e.x + e.width + 20.;
        ids.push(e.id.clone());
        me.insert_new_element(e);
    }
    // `toast.unrecognizedLinkFormat`
    if malformed { me.fx.toast = Some("It looks like you pasted a link that's not in a recognized format. Try to paste the 'embed' string provided by the site.".into()); }
    if ids.is_empty() { return true; }
    crate::tools::selection::select_only(me, &ids, false);
    me.commit(Some(CaptureUpdateAction::Immediately));
    true
}

fn paste_text(me: &mut Editor, t: &str, plain: bool, at: [f64; 2]) {
    let m = me.m.clone();
    let pad = board_model::consts::TEXT_VIEWPORT_PADDING;
    let max = board_model::text_edit::get_max_text_width(me.canvas().width, pad, pad, me.app.zoom);
    let frames = |p: [f64; 2]| me.top_frame_at(p, &Default::default());
    // its lines as elements of their own unless pasted plain (`splitOnPaste`)
    let els = text_elements_from_paste(t, !plain && me.app.split_on_paste, at, &me.app, max, &*m, &frames).elements;
    if els.is_empty() { return; }
    let ids: Vec<String> = els.iter().map(|e| e.id.clone()).collect();
    me.insert_new_elements(els);
    crate::tools::selection::select_only(me, &ids, false);
    me.app.active_tool = update_active_tool(&me.app, ToolType::Selection);
    me.commit(Some(CaptureUpdateAction::Immediately));
    // `toast.pasteAsSingleElement`, once a session
    if !plain && ids.len() > 1 && !std::mem::replace(&mut me.plain_paste_hinted, true) {
        me.fx.toast = Some("Use CtrlOrCmd+Shift+V to paste as a single element, or paste into an existing text editor".into());
    }
}

/// ⇧⌘> / ⇧⌘<.
pub fn font_step(me: &mut Editor, bigger: bool) {
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    let els = me.scene.elements_including_deleted().to_vec();
    let r = if bigger { action_increase_font_size(&els, &me.app, &*m, &hooks) } else { action_decrease_font_size(&els, &me.app, &*m, &hooks) };
    me.apply(r);
    // (⌘⇧> / ⌘⇧< in the text editor: the edited text's size)
    if let Some(t) = &mut me.text { t.restyle = true; }
}
