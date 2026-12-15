//! Ellipse arcs (pie wedges), against upstream's tests @ 0d9da45 (added by
//! f50332d53): excalidraw/tests/element/ellipseArc.test.ts and "duplicating
//! an ellipse's wedge" of actionDuplicateSelection.test.tsx. The UI tests
//! (tests/ellipseArc.test.tsx: side handles, cursors, the stats panel) wait
//! for the editor (B3). Left out: "is redrawn when its arc changes in place",
//! about upstream's shape cache (callers cache here, by version).

use board_model::actions::action_duplicate_selection;
use board_model::app_state::AppState;
use board_model::binding::NO_BINDING_HOOKS;
use board_model::bounds::{BBoxMode, get_element_line_segments};
use board_model::collision::{HitTestArgs, distance_to_element, hit_element_itself, intersect_element_with_line_segment};
use board_model::ellipse_arc::*;
use board_model::lasso::{BoxSelectionMode, ElementsSegments, LassoQuery, get_lasso_selected_element_ids};
use board_model::new_element::{ElementOpts, new_element};
use board_model::selection::get_elements_within_selection;
use board_model::text_measure::TestMeasure;
use board_model::transform::{TransformOpts, convert_to_excalidraw_elements};
use board_model::types::{Element, ElementType, FillStyle, Kind};
use serde_json::json;
use std::f64::consts::PI;

const QUARTER: f64 = PI / 2.;

/// A 200 × 100 ellipse centred at [100, 50], of which the bottom right
/// quarter (3 o'clock to 6 o'clock) is drawn.
fn wedge(f: impl FnOnce(&mut ElementOpts)) -> Element {
    let mut o = ElementOpts { id: Some("w".into()), width: 200., height: 100., background_color: "#ffc9c9".into(), fill_style: FillStyle::Solid,
        arc: Some(EllipseArc { start: 0., sweep: QUARTER }), ..Default::default() };
    f(&mut o);
    new_element(ElementType::Ellipse, o)
}
fn is_hit(e: &Element, x: f64, y: f64) -> bool { let els = vec![e.clone()]; hit_element_itself(&HitTestArgs::new([x, y], e, 1., &els)) }
fn close(a: f64, b: f64) { assert!((a - b).abs() < 0.005, "{a} not close to {b}"); }

#[test]
fn is_hit_only_on_the_wedge_thats_drawn() {
    let e = wedge(|_| {});
    // inside the wedge, and on its arc and edges
    for (x, y) in [(140., 70.), (200., 50.), (100., 100.), (150., 50.)] { assert!(is_hit(&e, x, y), "{x},{y}"); }
    // inside the ellipse, in the quarters that aren't drawn; on its outline away from the arc
    for (x, y) in [(140., 30.), (60., 30.), (60., 70.), (100., 0.), (0., 50.)] { assert!(!is_hit(&e, x, y), "{x},{y}"); }
}

#[test]
fn is_hit_where_the_wedge_is_once_rotated() {
    // a quarter turn clockwise moves the wedge below the centre, to the left
    let e = wedge(|o| o.angle = QUARTER);
    assert!(is_hit(&e, 90., 90.));
    assert!(!is_hit(&e, 140., 70.));
}

#[test]
fn measures_distance_to_the_wedges_outline_not_the_ellipses() {
    let e = wedge(|_| {});
    let els = vec![e.clone()];
    // straight above the centre: the edge along 3 o'clock is the closest
    close(distance_to_element(&e, &els, [100., 20.]), 30.);
    close(distance_to_element(&e, &els, [220., 50.]), 20.);
}

#[test]
fn is_crossed_by_a_segment_at_its_edges_and_its_arc_only() {
    let e = wedge(|_| {});
    let els = vec![e.clone()];
    let crossings = |a: [f64; 2], b: [f64; 2]| intersect_element_with_line_segment(&e, &els, [a, b], 0., false);
    // down through the edge along 3 o'clock and out through the arc
    let down = crossings([150., 0.], [150., 120.]);
    let mut ys: Vec<i64> = down.iter().map(|p| p[1].round() as i64).collect();
    ys.sort();
    assert_eq!(ys, [50, 93]);
    // towards the centre along the middle of the wedge
    let inwards = crossings([240., 120.], [120., 60.]);
    assert_eq!(inwards.len(), 1);
    close(inwards[0][0], 100. + 100. * std::f64::consts::FRAC_1_SQRT_2);
    // through the part of the ellipse that isn't drawn
    assert!(crossings([50., 0.], [50., 49.]).is_empty());
}

#[test]
fn is_hit_by_whats_left_of_it_once_its_arc_changes() {
    let mut e = wedge(|o| o.arc = None);
    assert!(is_hit(&e, 60., 30.));
    e.kind = Kind::Ellipse { arc: Some(EllipseArc { start: 0., sweep: QUARTER }) };
    e.version += 1;
    assert!(!is_hit(&e, 60., 30.));
}

#[test]
fn is_box_selected_by_whats_drawn_of_it() {
    let e = wedge(|_| {});
    let els = vec![e.clone()];
    let select = |mode: BBoxMode, [x, y, w, h]: [f64; 4]| {
        let sel = new_element(ElementType::Rectangle, ElementOpts { x, y, width: w, height: h, ..Default::default() });
        get_elements_within_selection(&els, &sel, &els, true, mode).len()
    };
    // wrapping the wedge alone, and the rest of its ellipse alone
    assert_eq!(select(BBoxMode::Contain, [95., 45., 110., 60.]), 1);
    assert_eq!(select(BBoxMode::Contain, [-5., -5., 100., 110.]), 0);
    // touching the wedge, and the top of the ellipse where nothing is drawn
    assert_eq!(select(BBoxMode::Overlap, [150., 60., 100., 100.]), 1);
    assert_eq!(select(BBoxMode::Overlap, [50., -20., 100., 40.]), 0);
}

#[test]
fn is_lassoed_by_whats_drawn_of_it() {
    let e = wedge(|_| {});
    let els = vec![e.clone()];
    let mut segments = ElementsSegments::default();
    segments.insert(e.id.clone(), get_element_line_segments(&e, &els));
    let lasso = |path: &[[f64; 2]]| get_lasso_selected_element_ids(&LassoQuery {
        lasso_path: path, elements: &els, scene: &els, map: &els, segments: &segments, simplify_distance: None, mode: BoxSelectionMode::Contain,
    }).len();
    // around the wedge alone, and around the rest of its ellipse alone
    assert_eq!(lasso(&[[95., 45.], [205., 45.], [205., 105.], [95., 105.]]), 1);
    assert_eq!(lasso(&[[-5., -5.], [95., -5.], [95., 105.], [-5., 105.]]), 0);
}

#[test]
fn normalizes_to_no_arc_when_invalid_or_the_default_whole_ellipse() {
    let whole = PI * 2.;
    assert_eq!(normalize_ellipse_arc(1., 0.), None);
    assert_eq!(normalize_ellipse_arc(f64::NAN, 1.), None);
    let a = normalize_ellipse_arc(-QUARTER, 1.).unwrap();
    close(a.start, 3. * QUARTER);
    assert_eq!(a.sweep, 1.);
    // the whole ellipse says nothing from the default start, at 12 o'clock...
    assert_eq!(normalize_ellipse_arc(3. * QUARTER, whole), None);
    assert_eq!(arc_of(&new_element(ElementType::Ellipse, ElementOpts::default())), None);
    // ...and from elsewhere keeps the start
    assert_eq!(normalize_ellipse_arc(1., 7.), Some(EllipseArc { start: 1., sweep: whole }));
}

#[test]
fn is_a_whole_ellipse_when_its_arc_sweeps_all_of_it() {
    let e = wedge(|o| o.arc = Some(EllipseArc { start: 1., sweep: PI * 2. }));
    assert!(!is_ellipse_arc_element(&e));
    assert!(is_hit(&e, 60., 30.));
}

#[test]
fn is_created_with_its_arc_from_a_skeleton() {
    let opts = TransformOpts { regenerate_ids: true, measure: &TestMeasure, hooks: &NO_BINDING_HOOKS };
    let els = convert_to_excalidraw_elements(&json!([{"type": "ellipse", "x": 0, "y": 0, "arc": {"start": 0, "sweep": QUARTER}}]), &opts).unwrap();
    assert_eq!(arc_of(&els[0]), Some(EllipseArc { start: 0., sweep: QUARTER }));
}

#[test]
fn mirrors_the_arc_when_flipped() {
    let arc = EllipseArc { start: 0., sweep: QUARTER };
    // bottom right quarter → bottom left, top right, top left
    close(flip_ellipse_arc(arc, true, false).unwrap().start, QUARTER);
    close(flip_ellipse_arc(arc, false, true).unwrap().start, 3. * QUARTER);
    close(flip_ellipse_arc(arc, true, true).unwrap().start, PI);
}

/// actionDuplicateSelection.test.tsx: the duplicate of an ellipse with `arc`.
fn duplicate(els: Vec<Element>, select: &str) -> Vec<Element> {
    let mut a = AppState::default();
    a.selected_element_ids = [select.to_string()].into();
    action_duplicate_selection(&els, &a, &NO_BINDING_HOOKS).elements.unwrap()
}

#[test]
fn duplicating_a_wedge_stacks_the_copy_as_the_pies_next_slice() {
    let e = new_element(ElementType::Ellipse, ElementOpts { id: Some("e".into()), x: 10., y: 20., width: 100., height: 100., arc: Some(EllipseArc { start: 5., sweep: 2. }), ..Default::default() });
    let els = duplicate(vec![e], "e");
    let copy = &els[1];
    assert_eq!((copy.x, copy.y), (10., 20.));
    let a = arc_of(copy).unwrap();
    close(a.start, 7. - PI * 2.);
    assert_eq!(a.sweep, 2.);
}

#[test]
fn duplicating_a_wedge_moves_the_copys_label_on_with_its_arc() {
    // the bottom right quarter, whose copy is the bottom left one
    let opts = TransformOpts { regenerate_ids: false, measure: &TestMeasure, hooks: &NO_BINDING_HOOKS };
    let els = convert_to_excalidraw_elements(&json!([{"type": "ellipse", "id": "w", "x": 0, "y": 0, "width": 200, "height": 200,
        "arc": {"start": 0, "sweep": QUARTER}, "label": {"text": "A label"}}]), &opts).unwrap();
    let label = els.iter().find(|e| e.is_text()).unwrap().clone();
    let out = duplicate(els, "w");
    let copy = &out[3];
    assert!(copy.is_text());
    // mirrored to the other side of the pie
    close(copy.x + copy.width / 2., 200. - (label.x + label.width / 2.));
    close(copy.y, label.y);
}

#[test]
fn duplicating_a_whole_ellipse_offsets_the_copy_whatever_its_start() {
    let e = new_element(ElementType::Ellipse, ElementOpts { id: Some("e".into()), x: 10., y: 20., width: 100., height: 100., arc: Some(EllipseArc { start: 5., sweep: PI * 2. }), ..Default::default() });
    let els = duplicate(vec![e], "e");
    assert!(els[1].x > 10.);
    assert_eq!(arc_of(&els[1]), Some(EllipseArc { start: 5., sweep: PI * 2. }));
}

/// Where a wedge's label goes, against upstream's `computeBoundTextPosition`
/// (`fixtures/oracle/wedge-labels.json`, made by tools/excalidraw-oracle
/// `gen/wedge-labels.mjs`): outside the ellipse, on the wedge's centre line.
#[test]
fn wedge_labels_sit_where_upstream_puts_them() {
    use board_model::new_element::{TextOpts, new_text_element};
    use board_model::text::compute_bound_text_position;
    let golden: serde_json::Value = serde_json::from_str(include_str!("fixtures/oracle/wedge-labels.json")).unwrap();
    let cases = golden["cases"].as_array().unwrap();
    assert!(cases.len() >= 100);
    for c in cases {
        let k = &c["container"];
        let n = |v: &serde_json::Value| v.as_f64().unwrap();
        let container = new_element(ElementType::Ellipse, ElementOpts {
            id: Some("c".into()), x: n(&k["x"]), y: n(&k["y"]), width: n(&k["width"]), height: n(&k["height"]), angle: n(&k["angle"]),
            arc: Some(EllipseArc { start: n(&k["start"]), sweep: n(&k["sweep"]) }), ..Default::default()
        });
        let mut text = new_text_element(TextOpts { text: "x".into(), container_id: Some("c".into()), ..Default::default() }, ElementOpts { id: Some("t".into()), ..Default::default() }, &TestMeasure);
        (text.width, text.height) = (n(&c["label"][0]), n(&c["label"][1]));
        let els = vec![container.clone(), text.clone()];
        let [x, y] = compute_bound_text_position(&container, &text, &els);
        let want = [n(&c["position"][0]), n(&c["position"][1])];
        assert!((x - want[0]).abs() < 1e-6 && (y - want[1]).abs() < 1e-6, "{k} label {}: ours {:?}, upstream {:?}", c["label"], [x, y], want);
    }
}

fn flip_h(els: Vec<Element>, select: &str) -> Vec<Element> {
    let mut a = AppState::default();
    a.selected_element_ids = [select.to_string()].into();
    board_model::actions::action_flip_horizontal(&els, &a, &TestMeasure, &NO_BINDING_HOOKS).elements.unwrap()
}

/// ellipseArc.test.tsx: "keeps an arrow on a wedge that's flipped".
#[test]
fn an_arrow_stays_on_a_flipped_wedge() {
    use board_model::types::{BindMode, BoundElement, BoundType, FixedPointBinding};
    let w = new_element(ElementType::Ellipse, ElementOpts { id: Some("w".into()), width: 200., height: 200., arc: Some(EllipseArc { start: 0., sweep: QUARTER }),
        bound_elements: Some(vec![BoundElement { id: "arrow".into(), kind: BoundType::Arrow }]), ..Default::default() });
    // ends in the wedge, the bottom right quarter
    let mut arrow = board_model::new_element::new_arrow_element(ElementOpts { id: Some("arrow".into()), x: 300., y: 150., width: 140., ..Default::default() },
        vec![[0., 0.], [-140., 0.]], None, Some(board_model::types::Arrowhead::Arrow), false, None);
    arrow.linear_mut().unwrap().end_binding = Some(FixedPointBinding { element_id: "w".into(), fixed_point: [0.8, 0.75], mode: BindMode::Inside });
    let out = flip_h(vec![w, arrow], "w");
    // the wedge is the bottom left quarter now, and the arrow ends in it
    close(arc_of(&out[0]).unwrap().start, QUARTER);
    close(out[1].linear().unwrap().end_binding.as_ref().unwrap().fixed_point[0], 0.2);
}

/// ellipseArc.test.tsx: "flips a labeled wedge in place".
#[test]
fn a_labeled_wedge_flips_in_place() {
    let opts = TransformOpts { regenerate_ids: false, measure: &TestMeasure, hooks: &NO_BINDING_HOOKS };
    let els = convert_to_excalidraw_elements(&json!([{"type": "ellipse", "id": "w", "x": 0, "y": 0, "width": 200, "height": 200,
        "arc": {"start": 0, "sweep": QUARTER}, "label": {"text": "Apples"}}]), &opts).unwrap();
    let out = flip_h(els, "w");
    // its label, outside the ellipse, is no part of what it's flipped in
    assert_eq!((out[0].x, out[0].y, out[0].width, out[0].height), (0., 0., 200., 200.));
    // (and is on the left of the ellipse now)
    assert!(out[1].x + out[1].width < 100., "{} {}", out[1].x, out[1].width);
}
