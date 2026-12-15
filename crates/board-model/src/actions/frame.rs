//! Frame actions. Port of Excalidraw `packages/excalidraw/actions/actionFrame.ts`
//! @ 0d9da45: select all in frame, remove all from frame, toggle frame
//! rendering, wrap the selection in a frame (or unwrap). Labels and
//! predicates for menus are plain functions too.

use super::ActionResult;
use crate::app_state::AppState;
use crate::binding::fix_bindings_after_deletion;
use crate::bounds::{bounds_contain_bounds, do_bounds_intersect, get_common_bounds, get_element_bounds};
use crate::fractional_index::sync_moved_indices;
use crate::frame::{add_elements_to_frame, get_elements_in_new_frame, get_frame_children, remove_all_elements_from_frame};
use crate::groups::get_elements_in_group;
use crate::history::CaptureUpdateAction;
use crate::new_element::{ElementOpts, new_frame_element};
use crate::selection::{SelectedOpts, get_selected_elements, get_selection_state_for_elements};
use crate::types::Element;
use crate::utils::{ElementsMap, array_to_map};
use rustc_hash::FxHashSet;
use std::collections::BTreeSet;

fn selected<'a>(elements: &'a [Element], a: &AppState) -> Vec<&'a Element> { get_selected_elements(elements, &a.selected_element_ids, SelectedOpts::default()) }

/// `isSingleFrameSelected`: predicate of the two frame-menu actions.
pub fn is_single_frame_selected(elements: &[Element], a: &AppState) -> bool {
    let s = selected(elements, a);
    s.len() == 1 && s[0].is_frame_like()
}

/// `actionSelectAllElementsInFrame`.
pub fn action_select_all_elements_in_frame(elements: &[Element], a: &AppState) -> ActionResult {
    let Some(frame) = selected(elements, a).first().copied().filter(|e| e.is_frame_like()) else { return ActionResult::none() };
    let ids: BTreeSet<String> = get_frame_children(elements, &frame.id).into_iter()
        .filter(|e| !e.is_deleted && !(e.is_text() && e.container_id().is_some())).map(|e| e.id.clone()).collect();
    let mut next = a.clone();
    next.selected_element_ids = ids;
    ActionResult::new(None, Some(next), CaptureUpdateAction::Immediately)
}

/// `actionRemoveAllElementsFromFrame`.
pub fn action_remove_all_elements_from_frame(elements: &[Element], a: &AppState) -> ActionResult {
    let Some(frame) = selected(elements, a).first().copied().filter(|e| e.is_frame_like()) else { return ActionResult::none() };
    let id = frame.id.clone();
    let mut next = elements.to_vec();
    remove_all_elements_from_frame(&mut next, &id);
    let mut s = a.clone();
    s.selected_element_ids = BTreeSet::from([id]);
    ActionResult::new(Some(next), Some(s), CaptureUpdateAction::Immediately)
}

/// `actionupdateFrameRendering`: toggles `frameRendering.enabled`.
pub fn action_update_frame_rendering(a: &AppState) -> ActionResult {
    let mut s = a.clone();
    s.frame_rendering.enabled = !s.frame_rendering.enabled;
    ActionResult::new(None, Some(s), CaptureUpdateAction::Eventually)
}

pub const FRAME_PADDING: f64 = 16.;

/// `getFrameToUnwrap`: the one frame the selection holds (with any of its
/// children), or, with no frame selected, the frame whose children are all
/// selected.
pub fn get_frame_to_unwrap<'a>(selected: &[&Element], map: &'a dyn ElementsMap, all: &[Element]) -> Option<&'a Element> {
    let els: Vec<&&Element> = selected.iter().filter(|e| !e.is_bound_to_container()).collect();
    let frames: Vec<&&&Element> = els.iter().filter(|e| e.is_frame_like()).collect();
    if frames.len() > 1 { return None; }
    let fid = frames.first().map(|f| f.id.clone()).or_else(|| els.first().and_then(|e| e.frame_id.clone()))?;
    let frame = map.get_element(&fid).filter(|f| !f.is_deleted && f.is_frame_like())?;
    let children = els.iter().filter(|e| e.frame_id.as_deref() == Some(frame.id.as_str())).count();
    if children + frames.len() != els.len() { return None; }
    if !frames.is_empty() { return Some(frame); }
    let all_children = get_frame_children(all, &frame.id).into_iter().filter(|e| !e.is_deleted && !e.is_bound_to_container()).count();
    (all_children == children).then_some(frame)
}

/// `unwrapFrame`: deletes the frame, its children selected in its place.
pub fn unwrap_frame(elements: &[Element], a: &AppState, frame_id: &str) -> ActionResult {
    let children: Vec<String> = get_frame_children(elements, frame_id).into_iter().filter(|e| !e.is_deleted).map(|e| e.id.clone()).collect();
    let mut next = elements.to_vec();
    remove_all_elements_from_frame(&mut next, frame_id);
    let Some(i) = next.iter().position(|e| e.id == frame_id) else { return ActionResult::none() };
    crate::mutate::mutate_element(&mut next[i], |e| e.is_deleted = true);
    let frame = next[i].clone();
    fix_bindings_after_deletion(&mut next, &[frame]);
    let live: Vec<Element> = next.iter().filter(|e| !e.is_deleted).cloned().collect();
    let kids: Vec<&Element> = children.iter().filter_map(|id| live.iter().find(|e| &e.id == id)).collect();
    let mut s = a.clone();
    s.editing_group_id = None;
    let sel = get_selection_state_for_elements(&kids, &live, &s, false);
    let mut out = a.clone();
    sel.apply(&mut out);
    ActionResult::new(Some(next), Some(out), CaptureUpdateAction::Immediately)
}

/// `padBounds`: an element's box around `b`, `padding` wider each side.
fn pad_bounds(b: [f64; 4], padding: f64) -> ElementOpts {
    ElementOpts { x: b[0] - padding, y: b[1] - padding, width: b[2] - b[0] + padding * 2., height: b[3] - b[1] + padding * 2., ..Default::default() }
}

/// `getElementsFramedWithSelection`: the deselected elements framed along
/// with the selection: those within its bounds, or reaching out of them by
/// no more than the frame's padding. Groups go in whole (as when dragged into
/// a frame). Ids, possibly repeated.
fn get_elements_framed_with_selection(live: &[Element], selected: &FxHashSet<&str>, selection_bounds: [f64; 4], map: &dyn ElementsMap) -> Vec<String> {
    let overlaps = |e: &Element| do_bounds_intersect(Some(get_element_bounds(e, map, false)), Some(selection_bounds));
    // what drawing a frame around the padded selection would take in (a
    // frame made as upstream makes it, drawing from the same random stream)
    let probe = new_frame_element(pad_bounds(selection_bounds, FRAME_PADDING), None);
    let mut out = vec![];
    for e in get_elements_in_new_frame(live, &probe, map) {
        if selected.contains(e.id.as_str()) { continue; }
        let group: Vec<&Element> = match e.group_ids.last() { Some(g) => get_elements_in_group(live, g), None => vec![e] };
        if group.iter().any(|g| overlaps(g)) { out.extend(group.iter().map(|g| g.id.clone())); }
    }
    out
}

/// `wrapInFrame`: a new frame around the selection and the deselected
/// elements within it (edge to edge around an image holding the rest),
/// taking them in. The frame takes the place of its lowest child in the
/// z-order, so it stays below what is on top of it. A partially selected
/// edited group loses the selected part. (upstream 82190fb28)
pub fn wrap_in_frame(elements: &[Element], a: &AppState, selected_ids: &[String]) -> ActionResult {
    let live: Vec<Element> = elements.iter().filter(|e| !e.is_deleted).cloned().collect();
    let map = array_to_map(&live);
    let sel: Vec<&Element> = selected_ids.iter().filter_map(|id| map.get(id.as_str()).copied()).collect();
    let selection_bounds = get_common_bounds(sel.iter().copied(), &map);
    let selected: FxHashSet<&str> = sel.iter().map(|e| e.id.as_str()).collect();
    let mut children: FxHashSet<String> = sel.iter().map(|e| e.id.clone()).collect();
    children.extend(get_elements_framed_with_selection(&live, &selected, selection_bounds, &map));
    // an image framed along with what's drawn on it keeps no margin, clipping
    // what reaches out of it
    let is_image_frame = sel.iter().any(|e| e.is_image() && bounds_contain_bounds(get_element_bounds(e, &map, false), selection_bounds));
    let frame = if is_image_frame { new_frame_element(pad_bounds(selection_bounds, 0.), None) } else {
        let kids: Vec<&Element> = live.iter().filter(|e| children.contains(&e.id)).collect();
        new_frame_element(pad_bounds(get_common_bounds(kids.iter().copied(), &map), FRAME_PADDING), None)
    };
    let fid = frame.id.clone();
    let mut next = elements.to_vec();
    if let Some(g) = &a.editing_group_id {
        for e in next.iter_mut().filter(|e| selected_ids.contains(&e.id)) {
            if let Some(i) = e.group_ids.iter().position(|x| x == g) { crate::mutate::mutate_element(e, |e| e.group_ids.truncate(i)); }
        }
    }
    let at = next.iter().position(|e| children.contains(&e.id)).unwrap_or(next.len());
    next.insert(at, frame);
    sync_moved_indices(&mut next, &FxHashSet::from_iter([fid.clone()]));
    let child_ids: Vec<String> = next.iter().filter(|e| children.contains(&e.id)).map(|e| e.id.clone()).collect();
    add_elements_to_frame(&mut next, &child_ids, &fid);
    let live: Vec<Element> = next.iter().filter(|e| !e.is_deleted).cloned().collect();
    let f = live.iter().find(|e| e.id == fid).unwrap();
    let mut out = a.clone();
    // (dropping the line editor of a framed arrow)
    get_selection_state_for_elements(&[f], &live, a, false).apply(&mut out);
    ActionResult::new(Some(next), Some(out), CaptureUpdateAction::Immediately)
}

/// `actionWrapSelectionInFrame`'s predicate: something selected, no frames.
pub fn can_wrap_selection_in_frame(elements: &[Element], a: &AppState) -> bool {
    let s = selected(elements, a);
    !s.is_empty() && !s.iter().any(|e| e.is_frame_like())
}

/// `actionWrapSelectionInFrame`'s label: "Remove frame" when the action
/// would unwrap (`getFrameToUnwrap` hits), else "Wrap selection in frame".
pub fn wrap_selection_removes_frame(elements: &[Element], a: &AppState) -> bool {
    let s = selected(elements, a);
    let live: Vec<Element> = elements.iter().filter(|e| !e.is_deleted).cloned().collect();
    let map = array_to_map(&live);
    get_frame_to_unwrap(&s, &map, elements).is_some()
}

/// `actionWrapSelectionInFrame`: wraps the selection in a frame, or, when it
/// is all of a frame's children (or the frame), removes that frame.
pub fn action_wrap_selection_in_frame(elements: &[Element], a: &AppState) -> ActionResult {
    let s = selected(elements, a);
    let live: Vec<Element> = elements.iter().filter(|e| !e.is_deleted).cloned().collect();
    let map = array_to_map(&live);
    if let Some(f) = get_frame_to_unwrap(&s, &map, elements) { return unwrap_frame(elements, a, &f.id.clone()); }
    let ids: Vec<String> = s.iter().map(|e| e.id.clone()).collect();
    wrap_in_frame(elements, a, &ids)
}
