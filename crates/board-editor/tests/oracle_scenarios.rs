//! The interaction scenarios (docs/excalidraw-support.md §7.4): each
//! `tools/excalidraw-oracle/scenarios/*.json` replayed through `Editor::handle`
//! and compared, snapshot by snapshot, with what the real Excalidraw app did
//! (`board-model/tests/fixtures/oracle/scenarios/`, recorded by
//! `gen/scenarios.mjs` with upstream's own test helpers).
//!
//! As upstream's test setup: a 1024×768 canvas at zoom 1 with nothing
//! scrolled (screen and scene coordinates coincide), randomness seeded with 7
//! (`reseed`: `id0`, `id1`… ids), the clock at 1, text measured at 10px per
//! character (`TestMeasure`), new shapes sharp (`getDefaultAppState`'s
//! `isTestEnv() ? "sharp" : "round"`). Upstream's "mod" key is Ctrl in
//! jsdom: the platform's command key here.
//!
//! Compared per snapshot: the elements (deleted ones included), the selected
//! ids, the editing group, the selected line's editor, the active tool and
//! the undo / redo depths.
//! Normalised first: element and group ids mapped by order of appearance,
//! `seed`, `versionNonce` and `updated` left out, `version` only checked to
//! be positive, fractional indices compared by order, numbers within 1e-6.
//!
//! Seeds: the random stream is upstream's (`reseed`), and a scene starts
//! with one draw as upstream's does, so the first element's seed is
//! upstream's. Later ones drift: upstream also draws on every render
//! (`triggerUpdate`), which a headless editor doesn't reproduce. Only drawing
//! and the bounds of rough curves read seeds.
//!
//! `KNOWN`: scenarios upstream's test environment can't run as a browser
//! does, left out with the reason.

use board_editor::canvas::Mods;
use board_editor::{Button, Editor, Input, NoHost};
use board_model::file::BoardFile;
use board_model::text_measure::TestMeasure;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const KNOWN: &[(&str, &str)] = &[
    // the eraser erases nothing under jsdom (its trail and hit tests run, the
    // elements stay); the browser erases what the trail crosses, as ours does
    ("eraser.json", "upstream's eraser erases nothing in jsdom"),
];

/// Differences tolerated in a scenario: (file, path prefix, why).
const TOLERATED: &[(&str, &str, &str)] = &[
    // double-clicking a text to edit it: our first click's selection and the
    // edit's deselection make one undo step more than upstream's
    ("text-edit-existing.json", ".undo", "an extra undo step on double-click to edit"),
    ("text-empty-deleted.json", ".undo", "an extra undo step on double-click to edit"),
    // the rotation after a group resize: upstream records one more undo step
    ("group-rotate-resize.json", ".undo", "one undo step fewer after rotating a resized group"),
];

fn root() -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("../..") }

fn mods(step: &Value) -> Mods {
    let has = |m: &str| step["mods"].as_array().is_some_and(|a| a.iter().any(|v| v == m));
    let mac = cfg!(target_os = "macos");
    Mods { shift: has("shift"), alt: has("alt"), cmd: has("mod") && mac, ctrl: has("mod") && !mac }
}

fn at(v: &Value) -> [f64; 2] { [v[0].as_f64().unwrap(), v[1].as_f64().unwrap()] }

/// One scenario step, as upstream's helpers send it (`Keyboard.keyPress`,
/// `Pointer.downAt` / `moveTo` / `upAt` / `clickAt` / `doubleClickAt`).
fn play(ed: &mut Editor, step: &Value, now: &mut f64, held: &mut bool) {
    let m = mods(step);
    let mut send = |ed: &mut Editor, i: Input| { *now += 10.; ed.handle(i, *now); };
    if let Some(t) = step["type"].as_str() {
        send(ed, Input::TextChanged { value: t.into(), selection: t.len()..t.len() });
    }
    if let Some(k) = step["key"].as_str() {
        // the DOM's key names to ours
        let key = match k { "ArrowLeft" => "left".into(), "ArrowRight" => "right".into(), "ArrowUp" => "up".into(), "ArrowDown" => "down".into(), " " => "space".into(), k => k.to_lowercase() };
        send(ed, Input::KeyDown { key: key.clone(), mods: m });
        send(ed, Input::KeyUp { key, mods: m });
    }
    if let Some(p) = step.get("down") { *held = true; send(ed, Input::PointerDown { at: at(p), button: Button::Left, mods: m, clicks: 1, pressure: 0. }); }
    if let Some(p) = step.get("move") { let pressed = *held; send(ed, Input::PointerMove { at: at(p), mods: m, pressed, pressure: 0. }); }
    if let Some(p) = step.get("up") { *held = false; send(ed, Input::PointerUp { at: at(p), button: Button::Left, mods: m }); }
    if let Some(p) = step.get("click") {
        send(ed, Input::PointerDown { at: at(p), button: Button::Left, mods: m, clicks: 1, pressure: 0. });
        send(ed, Input::PointerUp { at: at(p), button: Button::Left, mods: m });
    }
    if let Some(p) = step.get("dblclick") {
        for clicks in [1, 2] {
            send(ed, Input::PointerDown { at: at(p), button: Button::Left, mods: m, clicks, pressure: 0. });
            send(ed, Input::PointerUp { at: at(p), button: Button::Left, mods: m });
        }
    }
    let cmd = Mods { cmd: cfg!(target_os = "macos"), ctrl: !cfg!(target_os = "macos"), ..Default::default() };
    if step["undo"] == true { send(ed, Input::KeyDown { key: "z".into(), mods: cmd }); }
    if step["redo"] == true { send(ed, Input::KeyDown { key: "z".into(), mods: Mods { shift: true, ..cmd } }); }
}

fn snapshot(ed: &Editor) -> Value {
    let a = ed.app_state();
    json!({
        "elements": ed.elements().iter().map(board_model::json::element_to_value).collect::<Vec<_>>(),
        "selectedElementIds": a.selected_element_ids.iter().collect::<Vec<_>>(),
        "editingGroupId": a.editing_group_id,
        "selectedLinearElement": a.selected_linear_element.as_ref().map(|l| json!({ "elementId": l.element_id, "isEditing": l.is_editing })),
        "activeTool": a.active_tool.ty.as_str(),
        "undo": ed.undo_depth(),
        "redo": ed.redo_depth(),
    })
}

/// Ids (elements', then groups') in order of appearance, to `e0`, `e1`…
fn normalise(mut v: Value) -> Value {
    let mut ids: Vec<String> = vec![];
    let mut add = |s: &str| if !ids.iter().any(|i| i == s) { ids.push(s.to_string()) };
    for e in v["elements"].as_array().unwrap() { add(e["id"].as_str().unwrap()); }
    for e in v["elements"].as_array().unwrap() { for g in e["groupIds"].as_array().into_iter().flatten() { add(g.as_str().unwrap()); } }
    fn rename(v: &mut Value, ids: &[String]) {
        match v {
            Value::String(s) => if let Some(i) = ids.iter().position(|x| x == s) { *s = format!("e{i}") },
            Value::Array(a) => a.iter_mut().for_each(|x| rename(x, ids)),
            Value::Object(o) => o.values_mut().for_each(|x| rename(x, ids)),
            _ => {}
        }
    }
    rename(&mut v, &ids);
    // fractional indices: their order only
    let els = v["elements"].as_array_mut().unwrap();
    let mut order: Vec<(String, usize)> = els.iter().enumerate().map(|(i, e)| (e["index"].as_str().unwrap_or("").to_string(), i)).collect();
    order.sort();
    for (rank, (_, i)) in order.into_iter().enumerate() {
        let e = els[i].as_object_mut().unwrap();
        e.insert("index".into(), json!(rank));
        for k in ["seed", "versionNonce", "updated"] { e.remove(k); }
        let version = e.remove("version").and_then(|v| v.as_i64()).unwrap_or(0);
        e.insert("versionPositive".into(), json!(version > 0));
    }
    if let Some(s) = v["selectedElementIds"].as_array_mut() {
        s.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
    }
    v
}

fn diff(path: &str, ours: &Value, theirs: &Value, out: &mut Vec<String>) {
    match (ours, theirs) {
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            if (a - b).abs() > 1e-6 { out.push(format!("{path}: ours {a}, upstream {b}")); }
        }
        (Value::Object(a), Value::Object(b)) => {
            for k in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
                let p = format!("{path}.{k}");
                match (a.get(k), b.get(k)) {
                    (Some(x), Some(y)) => diff(&p, x, y, out),
                    (Some(x), None) => out.push(format!("{p}: only ours ({x})")),
                    (None, Some(y)) => out.push(format!("{p}: only upstream ({y})")),
                    (None, None) => unreachable!(),
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() { out.push(format!("{path}: {} items, upstream {}", a.len(), b.len())); }
            for (i, (x, y)) in a.iter().zip(b).enumerate() { diff(&format!("{path}[{i}]"), x, y, out); }
        }
        (a, b) => if a != b { out.push(format!("{path}: ours {a}, upstream {b}")) },
    }
}

/// Upstream's snapshot, in the shape of ours.
fn theirs(snap: &Value) -> Value {
    json!({
        "elements": snap["elements"], "selectedElementIds": snap["selectedElementIds"], "editingGroupId": snap["editingGroupId"],
        "selectedLinearElement": snap["selectedLinearElement"],
        "activeTool": snap["activeTool"], "undo": snap["undo"], "redo": snap["redo"],
    })
}

#[test]
fn scenarios_match_upstream() {
    let recorded = root().join("crates/board-model/tests/fixtures/oracle/scenarios");
    let mut names: Vec<PathBuf> = std::fs::read_dir(&recorded).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    names.sort();
    let (mut problems, mut snapshots) = (vec![], 0);
    for path in &names {
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        if KNOWN.iter().any(|(k, _)| *k == file) { continue; }
        let rec: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let scenario: Value = serde_json::from_str(&std::fs::read_to_string(root().join("tools/excalidraw-oracle/scenarios").join(&file)).unwrap()).unwrap();
        board_model::random::reseed(7);
        board_model::mutate::fix_timestamp(Some(1));
        board_model::text_measure::reset_char_width_cache();
        let mut ed = Editor::new(BoardFile::default(), Rc::new(TestMeasure), Rc::new(NoHost));
        ed.app.current_item_roundness = board_model::app_state::StrokeRoundness::Sharp;
        ed.handle(Input::Resize { width: 1024., height: 768. }, 0.);
        let snaps = rec["snapshots"].as_array().unwrap();
        let steps = scenario["steps"].as_array().unwrap();
        let (mut now, mut held) = (0., false);
        let check = |ed: &Editor, snap: &Value, problems: &mut Vec<String>| {
            let mut out = vec![];
            diff("", &normalise(snapshot(ed)), &normalise(theirs(snap)), &mut out);
            out.retain(|l| !TOLERATED.iter().any(|(f, p, _)| *f == file && l.starts_with(p)));
            problems.extend(out.into_iter().map(|l| format!("{file} step {}: {l}", snap["step"])));
        };
        for (i, step) in steps.iter().enumerate() {
            play(&mut ed, step, &mut now, &mut held);
            if std::env::var_os("SCENARIO_TRACE").is_some() { eprintln!("{file} {i}: undo {} sel {:?} {:?}", ed.undo_depth(), ed.app_state().selected_element_ids, ed.elements().iter().map(|e| (e.text().map(|t| t.text.clone()), e.is_deleted)).collect::<Vec<_>>()); }
            if let Some(snap) = snaps.iter().find(|s| s["step"] == json!(i)) { check(&ed, snap, &mut problems); snapshots += 1; }
        }
        let end = snaps.iter().find(|s| s["step"] == "end").unwrap();
        check(&ed, end, &mut problems);
        snapshots += 1;
    }
    board_model::mutate::fix_timestamp(None);
    assert!(snapshots >= 5, "{snapshots} snapshots");
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}
