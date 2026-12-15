//! W: wrap the selection or unwrap it. Port of Excalidraw
//! `packages/excalidraw/components/App.wrap.ts` (`AppWrap.toggle` / `unwrap`
//! / `rewrap`) and `actions/actionToggleWrap.ts` @ 0d9da45, over the bound
//! text functions of `text.rs` (`actionBoundText.tsx`) and the frame actions
//! of `frame.rs` (`actionFrame.ts`).
//!
//! `AppWrap` remembers what the last toggle did, so the next one, with the
//! selection it left, takes it back: here that memory is a `WrapMemory` the
//! app holds. Upstream tells "the selection it left" by the identity of
//! `appState.selectedElementIds`, which any selection change replaces; here
//! the app calls `WrapMemory::observe` with the selection on every change (a
//! commit), which forgets the memory once the selection differs, and `toggle`
//! compares by value.

use super::{ActionResult, get_frame_to_unwrap, unwrap_frame, wrap_in_frame};
use crate::app_state::{AppState, StrokeRoundness};
use crate::binding::{BindingHooks, UpdateBoundOpts, fix_bindings_after_deletion, update_bound_elements};
use crate::history::CaptureUpdateAction;
use crate::scene::Scene;
use crate::selection::{SelectedOpts, get_selected_elements, get_selection_state_for_elements};
use crate::sticky::normalize_sticky_note_font_size;
use crate::text::{bind_text_to_container, get_bound_text_element, get_sticky_note_ink, mutate_in, push_container_below_text, push_text_above_container, redraw_text_bounding_box, unbind_text, update_original_container_cache, wrap_texts_in_containers};
use crate::text_measure::Measure;
use crate::types::{BoundElement, BoundType, Element, FixedPointBinding};
use std::collections::BTreeSet;

/// `UnwrappedContainer`: a container unwrapping freed the text of, and how
/// the text sat in it.
#[derive(Clone, Debug, PartialEq)]
pub struct UnwrappedContainer {
    pub container_id: String,
    pub text_id: String,
    /// Whether the container was removed (one that wrapping made).
    pub is_removed: bool,
    pub base_font_size: Option<f64>,
    pub label_position: Option<Option<f64>>,
    pub auto_resize: bool,
    /// The freed text as it landed (x, y, font size), to tell how far it
    /// moved since (it doesn't auto-resize, so a font size change doesn't
    /// move it) and whether it was resized.
    pub text: [f64; 3],
    /// The arrows bound to a removed container, as they were bound (id,
    /// start, end).
    pub arrows: Vec<(String, Option<FixedPointBinding>, Option<FixedPointBinding>)>,
}

/// `AppWrap.last`: what the last toggle did, to take back while its
/// selection stands.
#[derive(Clone, Debug, PartialEq)]
struct Last {
    selected: BTreeSet<String>,
    /// The containers it wrapped texts in (or brought back).
    created: Option<BTreeSet<String>>,
    /// The containers it unwrapped.
    unwrapped: Option<Vec<UnwrappedContainer>>,
}

/// What the last toggle did, while the selection it left stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WrapMemory { last: Option<Last> }

impl WrapMemory {
    /// The selection is now `selected`: a different one forgets the last
    /// toggle (upstream's identity check).
    pub fn observe(&mut self, selected: &BTreeSet<String>) {
        if self.last.as_ref().is_some_and(|l| &l.selected != selected) { self.last = None; }
    }
    pub fn is_empty(&self) -> bool { self.last.is_none() }
}

/// `actionToggleWrap.predicate` / its key test: something selected.
pub fn can_toggle_wrap(elements: &[Element], a: &AppState) -> bool {
    !get_selected_elements(elements, &a.selected_element_ids, SelectedOpts::default()).is_empty()
}

fn live<'a>(s: &'a Scene, id: &str) -> Option<&'a Element> { s.get_non_deleted_element(id) }

/// `AppWrap.toggle`: wraps the selection in what fits it, or unwraps it,
/// preferring containers over frames:
///
/// 1. a text and a container without one: binds the text to the container
/// 2. texts, with any labeled containers: wraps each text in a new container
/// 3. labeled containers: unbinds their texts, keeping both selected
/// 4. a frame with any of its children, or all of a frame's children: removes
///    the frame
/// 5. anything else without a frame: wraps it in a frame
///
/// While the selection it left stands, the next toggle takes (2) and (3)
/// back: the new containers (2) are removed rather than kept, and the
/// unwrapped texts (3) go back into their containers as they sat in them,
/// bringing the removed containers back.
pub fn action_toggle_wrap(elements: &[Element], a: &AppState, mem: &mut WrapMemory, m: &dyn Measure, hooks: &dyn BindingHooks) -> ActionResult {
    let last = mem.last.take().filter(|l| l.selected == a.selected_element_ids);

    if let Some(u) = last.as_ref().and_then(|l| l.unwrapped.as_ref())
        && let Some(r) = rewrap(elements, a, u, mem, m, hooks)
    {
        return r;
    }

    let selected: Vec<Element> = get_selected_elements(elements, &a.selected_element_ids, SelectedOpts::default()).into_iter()
        .filter(|e| !e.is_bound_to_container()).cloned().collect();
    if selected.is_empty() { return ActionResult::none(); }
    let texts: Vec<&Element> = selected.iter().filter(|e| e.is_text()).collect();
    let labeled: Vec<&Element> = selected.iter().filter(|e| e.has_bound_text()).collect();

    if selected.len() == 2 && texts.len() == 1 {
        let container = selected.iter().find(|e| e.id != texts[0].id).unwrap();
        if container.is_text_bindable_container(true) && !container.has_bound_text() {
            let mut scene = Scene::new(elements.to_vec());
            bind_text_to_container(&mut scene, &texts[0].id, &container.id, m);
            return select(scene.into_elements(), a, std::slice::from_ref(&container.id));
        }
    }

    if !texts.is_empty() && texts.len() + labeled.len() == selected.len() {
        let mut scene = Scene::new(elements.to_vec());
        let ids: Vec<String> = texts.iter().map(|t| t.id.clone()).collect();
        // a default rectangle (upstream rounds per the default app state)
        let created = wrap_texts_in_containers(&mut scene, &ids, AppState::default().current_item_roundness == StrokeRoundness::Round, m);
        let mut next = a.clone();
        // the labeled containers stay selected, to unwrap next along with the new ones
        next.selected_element_ids = created.iter().cloned().chain(labeled.iter().map(|e| e.id.clone())).collect();
        mem.last = Some(Last { selected: next.selected_element_ids.clone(), created: Some(created.into_iter().collect()), unwrapped: None });
        return ActionResult::new(Some(scene.into_elements()), Some(next), CaptureUpdateAction::Immediately);
    }

    if labeled.len() == selected.len() {
        let ids: Vec<String> = labeled.iter().map(|e| e.id.clone()).collect();
        return unwrap(elements, a, &ids, last.and_then(|l| l.created).as_ref(), mem, m, hooks);
    }

    let live_els: Vec<Element> = elements.iter().filter(|e| !e.is_deleted).cloned().collect();
    let map = crate::utils::array_to_map(&live_els);
    let refs: Vec<&Element> = selected.iter().collect();
    if let Some(f) = get_frame_to_unwrap(&refs, &map, elements) { return unwrap_frame(elements, a, &f.id.clone()); }

    if !selected.iter().any(|e| e.is_frame_like()) {
        let ids: Vec<String> = selected.iter().map(|e| e.id.clone()).collect();
        return wrap_in_frame(elements, a, &ids);
    }
    ActionResult::none()
}

/// The elements with `ids` selected (`getSelectionStateForElements`, with
/// the line editor of a lone arrow).
fn select(next: Vec<Element>, a: &AppState, ids: &[String]) -> ActionResult {
    let live: Vec<Element> = next.iter().filter(|e| !e.is_deleted).cloned().collect();
    let targets: Vec<&Element> = ids.iter().filter_map(|id| live.iter().find(|e| e.id == *id)).collect();
    let mut out = a.clone();
    get_selection_state_for_elements(&targets, &live, a, false).apply(&mut out);
    ActionResult::new(Some(next), Some(out), CaptureUpdateAction::Immediately)
}

/// Points a binding to `from` at `to`.
fn rebind(b: &Option<FixedPointBinding>, from: &str, to: &str) -> Option<FixedPointBinding> {
    b.as_ref().map(|b| if b.element_id == from { FixedPointBinding { element_id: to.into(), ..b.clone() } } else { b.clone() })
}

/// `AppWrap.unwrap`: frees the containers' texts, keeping the containers
/// selected along with them, except the `created` ones, removed with their
/// arrows moved onto the texts.
fn unwrap(elements: &[Element], a: &AppState, containers: &[String], created: Option<&BTreeSet<String>>, mem: &mut WrapMemory, m: &dyn Measure, hooks: &dyn BindingHooks) -> ActionResult {
    let mut scene = Scene::new(elements.to_vec());
    let mut freed = vec![];
    let mut removed = vec![];
    let mut unwrapped = vec![];
    for cid in containers {
        let Some(c) = live(&scene, cid).cloned() else { continue };
        let Some(t) = get_bound_text_element(&c, &scene).filter(|t| !t.is_deleted).cloned() else { continue };
        let is_removed = created.is_some_and(|s| s.contains(cid));
        let arrows: Vec<Element> = if is_removed {
            c.bound_elements.iter().flatten().filter_map(|b| live(&scene, &b.id)).filter(|e| e.is_arrow()).cloned().collect()
        } else { vec![] };
        let td = t.text().unwrap();
        let (base_font_size, label_position, auto_resize) = (td.base_font_size, td.label_position, td.auto_resize);
        // frees the text, the container going back to the height it had without it
        unbind_text(&mut scene, cid, m);
        let landed = scene.get_element(&t.id).unwrap();
        unwrapped.push(UnwrappedContainer {
            container_id: cid.clone(), text_id: t.id.clone(), is_removed, base_font_size, label_position, auto_resize,
            text: [landed.x, landed.y, landed.text().unwrap().font_size],
            arrows: arrows.iter().map(|e| { let l = e.linear().unwrap(); (e.id.clone(), l.start_binding.clone(), l.end_binding.clone()) }).collect(),
        });
        if is_removed {
            if !arrows.is_empty() {
                for arrow in &arrows {
                    mutate_in(&mut scene, &arrow.id, |e| if let Some(l) = e.linear_mut() {
                        l.start_binding = rebind(&l.start_binding, cid, &t.id);
                        l.end_binding = rebind(&l.end_binding, cid, &t.id);
                    });
                }
                mutate_in(&mut scene, &t.id, |e| e.bound_elements.get_or_insert_with(Vec::new).extend(arrows.iter().map(|x| BoundElement { id: x.id.clone(), kind: BoundType::Arrow })));
            }
            mutate_in(&mut scene, cid, |e| {
                e.is_deleted = true;
                if let Some(b) = &mut e.bound_elements { b.retain(|b| !arrows.iter().any(|x| x.id == b.id)); }
            });
            update_bound_elements(&t.id, &mut scene, &UpdateBoundOpts::default(), hooks);
            removed.push(scene.get_element(cid).unwrap().clone());
        } else {
            freed.push(cid.clone());
        }
        freed.push(t.id.clone());
    }
    fix_bindings_after_deletion(&mut scene, &removed);
    let next = scene.into_elements();
    // also drops the line editor of an unwrapped arrow
    let r = select(next, a, &freed);
    let selected = r.app_state.as_ref().unwrap().selected_element_ids.clone();
    mem.last = Some(Last { selected, created: None, unwrapped: Some(unwrapped) });
    r
}

/// `AppWrap.rewrap`: puts the unwrapped texts back into their containers as
/// they sat in them, bringing back the removed containers along with their
/// arrows. None when any of them is gone.
fn rewrap(elements: &[Element], a: &AppState, unwrapped: &[UnwrappedContainer], mem: &mut WrapMemory, m: &dyn Measure, hooks: &dyn BindingHooks) -> Option<ActionResult> {
    let mut scene = Scene::new(elements.to_vec());
    for u in unwrapped {
        let c = scene.get_element(&u.container_id)?;
        let t = scene.get_element(&u.text_id)?;
        if c.is_deleted != u.is_removed || !c.is_text_bindable_container(true) || c.has_bound_text()
            || t.is_deleted || !t.is_text() || t.container_id().is_some() { return None; }
    }
    for u in unwrapped.iter().filter(|u| u.is_removed) { scene.mutate_element(&u.container_id, true, |e| e.is_deleted = false); }
    let mut containers = vec![];
    for u in unwrapped {
        let (cid, tid) = (u.container_id.as_str(), u.text_id.as_str());
        let t = scene.get_element(tid).unwrap().clone();
        let mut arrow_ids = vec![];
        if u.is_removed {
            // the container comes back wherever its text went in the meantime
            let (dx, dy) = (t.x - u.text[0], t.y - u.text[1]);
            mutate_in(&mut scene, cid, |e| {
                e.frame_id = t.frame_id.clone();
                (e.x, e.y) = (e.x + dx, e.y + dy);
                e.angle = t.angle;
            });
            for (id, start, end) in &u.arrows {
                let Some(arrow) = live(&scene, id).filter(|e| e.is_arrow()) else { continue };
                let l = arrow.linear().unwrap();
                let on_start = l.start_binding.as_ref().is_some_and(|b| b.element_id == tid);
                let on_end = l.end_binding.as_ref().is_some_and(|b| b.element_id == tid);
                if on_start || on_end {
                    mutate_in(&mut scene, id, |e| if let Some(l) = e.linear_mut() {
                        if on_start { l.start_binding = start.clone(); }
                        if on_end { l.end_binding = end.clone(); }
                    });
                    arrow_ids.push(id.clone());
                }
            }
        }
        let c = scene.get_element(cid).unwrap().clone();
        let ink = get_sticky_note_ink(&t, &c);
        mutate_in(&mut scene, cid, |e| {
            let b = e.bound_elements.get_or_insert_with(Vec::new);
            b.push(BoundElement { id: tid.into(), kind: BoundType::Text });
            b.extend(arrow_ids.iter().map(|id| BoundElement { id: id.clone(), kind: BoundType::Arrow }));
            if let Some(ink) = &ink { e.stroke_color = ink.clone(); }
        });
        let font_size = t.text().unwrap().font_size;
        let angle = if c.is_arrow() { 0. } else { c.angle };
        mutate_in(&mut scene, tid, |e| {
            if let Some(d) = e.text_mut() {
                d.container_id = Some(cid.into());
                // a note's label keeps the size picked while it was unwrapped
                d.base_font_size = if u.base_font_size.is_some() && font_size != u.text[2] { Some(normalize_sticky_note_font_size(font_size)) } else { u.base_font_size };
                (d.label_position, d.auto_resize) = (u.label_position, u.auto_resize);
            }
            if let Some(ink) = &ink { e.stroke_color = ink.clone(); }
            // a label carries no arrows of its own
            e.bound_elements = None;
            e.angle = angle;
        });
        // the height to go back to when unbound
        let original_container_height = scene.get_element(cid).unwrap().height;
        let t = scene.get_element(tid).unwrap().clone();
        redraw_text_bounding_box(&mut scene, &t, Some(cid), m);
        update_original_container_cache(cid, original_container_height);
        update_bound_elements(cid, &mut scene, &UpdateBoundOpts::default(), hooks);
        // a removed container joins its text, which may have changed layers
        let mut els = scene.into_elements();
        if u.is_removed { push_container_below_text(&mut els, cid, tid); } else { push_text_above_container(&mut els, cid, tid); }
        scene = Scene::new(els);
        containers.push(cid.to_owned());
    }
    // with the line editor of a restored arrow
    let r = select(scene.into_elements(), a, &containers);
    let selected = r.app_state.as_ref().unwrap().selected_element_ids.clone();
    // removed again by the next toggle
    let created: BTreeSet<String> = unwrapped.iter().filter(|u| u.is_removed).map(|u| u.container_id.clone()).collect();
    mem.last = Some(Last { selected, created: Some(created), unwrapped: None });
    Some(r)
}
