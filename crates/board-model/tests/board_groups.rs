//! `groups.rs` against upstream's packages/element/tests/groups.test.ts @
//! 0d9da45 (added in 2c3dcc06e, with the fix it tests: an already-selected
//! group isn't selected again). Upstream's first case also counts property
//! reads to bound the work; that part has no equivalent here, and the result
//! is checked as upstream does.

use board_model::frame::get_elements_in_resizing_frame;
use board_model::groups::{GroupSelection, select_groups_from_given_elements};
use board_model::new_element::{ElementOpts, new_element, new_frame_element};
use board_model::types::{Element, ElementType};
use std::collections::BTreeMap;

fn rectangle(id: &str, groups: &[&str]) -> Element {
    let mut e = new_element(ElementType::Rectangle, ElementOpts { id: Some(id.into()), x: 10., y: 10., width: 10., height: 10., ..Default::default() });
    e.group_ids = groups.iter().map(|g| g.to_string()).collect();
    e
}

fn map(pairs: &[&str]) -> BTreeMap<String, bool> { pairs.iter().map(|g| (g.to_string(), true)).collect() }

#[test]
fn frame_dragging_over_many_grouped_elements_highlights_them_all() {
    let elements: Vec<Element> = (0..400).map(|i| rectangle(&format!("element-{i}"), &[&format!("group-{}", i % 4)])).collect();
    let frame = new_frame_element(ElementOpts { x: 0., y: 0., width: 100., height: 100., ..Default::default() }, None);
    let mut scene = elements.clone();
    scene.push(frame.clone());
    let mut got: Vec<String> = get_elements_in_resizing_frame(&scene, &frame, &GroupSelection::default(), &scene).iter().map(|e| e.id.clone()).collect();
    got.sort();
    let mut want: Vec<String> = elements.iter().map(|e| e.id.clone()).collect();
    want.sort();
    assert_eq!(got, want);
}

#[test]
fn preserves_nested_group_selection_while_editing_a_group() {
    let elements = [rectangle("a", &["inner", "outer"]), rectangle("b", &["inner", "outer"]), rectangle("c", &["other", "outer"]), rectangle("d", &["other", "outer"])];
    let state = GroupSelection::default();
    assert_eq!(select_groups_from_given_elements(&elements, &state), map(&["outer"]));
    let editing = GroupSelection { editing_group_id: Some("outer".into()), ..Default::default() };
    assert_eq!(select_groups_from_given_elements(&elements, &editing), map(&["inner", "other"]));
    assert!(state.selected_element_ids.is_empty() && state.selected_group_ids.is_empty());
}

#[test]
fn does_not_select_singleton_or_ungrouped_candidates() {
    assert_eq!(select_groups_from_given_elements(&[rectangle("a", &["singleton"]), rectangle("b", &[])], &GroupSelection::default()), BTreeMap::new());
}
