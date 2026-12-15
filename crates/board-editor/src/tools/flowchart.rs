//! Flowcharts from the keyboard, after Excalidraw `App.flowchart.ts` @
//! 3a317b5: ⌘ (Ctrl elsewhere) + an arrow key adds pending successor nodes
//! to the selected node, linked by elbow arrows; releasing ⌘ inserts them
//! and selects the first. Alt + an arrow key walks to the linked node in
//! that direction. Escape drops the pending nodes.

use crate::canvas::Mods;
use crate::editor::Editor;
use board_model::flowchart::LinkDirection;
use board_model::history::CaptureUpdateAction;
use crate::Hooks;
use std::collections::BTreeSet;

/// ⌘ + arrow: one more pending node.
pub fn create(me: &mut Editor, dir: LinkDirection) {
    let sel = me.selected_elements();
    if sel.len() != 1 || !sel[0].is_flowchart_node() { return; }
    let id = sel[0].id.clone();
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    let head = me.app.current_item_end_arrowhead;
    me.flowchart.create_nodes(&id, head, me.app.zoom, dir, &mut me.scene, &hooks);
    
}

/// Alt + arrow: to the linked node that way.
pub fn navigate(me: &mut Editor, dir: LinkDirection) {
    let sel: Vec<_> = me.selected_elements().into_iter().cloned().collect();
    if sel.len() != 1 { return; }
    if let Some(next) = me.navigator.explore_by_direction(&sel[0], &me.scene, dir) {
        me.app.selected_element_ids = BTreeSet::from([next]);
        me.app.selected_group_ids.clear();
        me.sync_linear();
        
    }
}

/// Escape while creating.
pub fn cancel(me: &mut Editor) -> bool {
    if !me.flowchart.is_creating_chart { return false; }
    me.flowchart.clear();
    
    true
}

fn commit_pending(me: &mut Editor) {
    let nodes = me.flowchart.pending_nodes.take().unwrap_or_default();
    me.flowchart.clear();
    if let Some(first) = nodes.first().map(|n| n.id.clone()) {
        me.insert_new_elements(nodes);
        me.app.selected_element_ids = BTreeSet::from([first]);
        me.app.selected_group_ids.clear();
        me.sync_linear();
    }
    me.commit(Some(CaptureUpdateAction::Immediately));
}

pub fn modifiers_changed(me: &mut Editor, mods: Mods) {
    if !mods.ctrl_or_cmd() && me.flowchart.is_creating_chart { commit_pending(me); }
    if !mods.alt && me.navigator.is_exploring {
        me.navigator.clear();
        me.commit(Some(CaptureUpdateAction::Immediately));
    }
}

pub fn key_up(_: &mut Editor, _: &str, _: Mods) {}
