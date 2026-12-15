//! Freedraw outlines against upstream's `getFreedrawOutlinePoints`
//! (tools/excalidraw-oracle gen/freedraw.mjs): perfect-freehand for
//! variable width, `@excalidraw/laser-pointer` for constant width.

use board_model::restore::{RestoreOpts, restore_elements};
use board_model::shape::get_freedraw_outline_points;
use board_model::types::StrokeVariability;
use serde_json::Value;

#[test]
fn outlines_match_upstream() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/oracle/freedraw.json")).unwrap();
    let mut bad = Vec::new();
    for c in &cases {
        let els = restore_elements(Some(&Value::Array(vec![c["element"].clone()])), None, &RestoreOpts::load());
        let ours = get_freedraw_outline_points(&els[0]);
        let theirs: Vec<[f64; 2]> = serde_json::from_value(c["outline"].clone()).unwrap();
        let label = format!("{} {} sim={} w={} s={}", c["name"], c["variability"], c["simulatePressure"], c["strokeWidth"], c["streamline"]);
        if ours.len() != theirs.len() {
            bad.push(format!("{label}: {} points, upstream {}", ours.len(), theirs.len()));
            continue;
        }
        if let Some((i, (a, b))) = ours.iter().zip(&theirs).enumerate().find(|(_, (a, b))| (a[0] - b[0]).abs() > 1e-9 || (a[1] - b[1]).abs() > 1e-9) {
            bad.push(format!("{label}: point {i} {a:?}, upstream {b:?}"));
        }
    }
    assert!(bad.is_empty(), "{} of {} differ:\n{}", bad.len(), cases.len(), bad.join("\n"));
    // the legacy element: no strokeOptions, restored as upstream does
    let legacy = cases.last().unwrap();
    let els = restore_elements(Some(&Value::Array(vec![legacy["element"].clone()])), None, &RestoreOpts::load());
    let want = if legacy["restored"]["variability"] == "constant" { StrokeVariability::Constant } else { StrokeVariability::Variable };
    assert_eq!(els[0].freedraw().unwrap().stroke_options.variability, want);
}
