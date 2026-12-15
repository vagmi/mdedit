//! `.excalidraw` files read and written back, against upstream at the pin
//! (docs/excalidraw-support.md §7.2): each file in `fixtures/corpus/` goes
//! through `Board::from_file` and `file_json`, and must come out as upstream's
//! `restoreElements` / `restoreAppState` / `serializeAsJSON` write it
//! (`fixtures/oracle/format/`, made by tools/excalidraw-oracle `gen/format.mjs`).
//!
//! Compared as JSON values: numbers within 1e-9, elements by id. What
//! restoring makes up differs by design and is left out: `versionNonce`,
//! `updated`, and a `seed` the file didn't have (random on both sides), and
//! the file's `source`.
//!
//! Differences that remain are listed in `fixtures/oracle/format-known.txt`,
//! each with the upstream change that explains it (the 49 commits between the
//! port and the pin, phase B1.5). The test fails on any difference not listed,
//! and on any listed one that has gone, so the list only ever shrinks.

use board_model::whiteboard::Board;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

const MADE_UP: &[&str] = &["versionNonce", "updated"];

fn diff(path: &str, ours: &Value, theirs: &Value, out: &mut Vec<String>) {
    match (ours, theirs) {
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            if (a - b).abs() > 1e-9 { out.push(format!("{path}: ours {a}, upstream {b}")); }
        }
        (Value::Object(a), Value::Object(b)) => {
            for k in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
                let p = format!("{path}.{k}");
                match (a.get(k), b.get(k)) {
                    (Some(x), Some(y)) => diff(&p, x, y, out),
                    (Some(x), None) => out.push(format!("{p}: only ours ({})", short(x))),
                    (None, Some(y)) => out.push(format!("{p}: only upstream ({})", short(y))),
                    (None, None) => unreachable!(),
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() { out.push(format!("{path}: ours {} items, upstream {}", a.len(), b.len())); return; }
            for (i, (x, y)) in a.iter().zip(b).enumerate() { diff(&format!("{path}[{i}]"), x, y, out); }
        }
        (a, b) if a == b => {}
        (a, b) => out.push(format!("{path}: ours {}, upstream {}", short(a), short(b))),
    }
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.chars().count() > 60 { format!("{}…", s.chars().take(60).collect::<String>()) } else { s }
}

/// The differences for one corpus file, as lines `<file> <path>: …`.
fn differences(name: &str, input: &str, golden: &str) -> Vec<String> {
    let original: Value = serde_json::from_str(input).unwrap();
    let mut ours: Value = serde_json::from_str(&Board::from_file(input).unwrap().file_json()).unwrap();
    let mut theirs: Value = serde_json::from_str(golden).unwrap();
    let had_seed: BTreeSet<String> = original["elements"].as_array().into_iter().flatten()
        .filter(|e| e.get("seed").is_some()).filter_map(|e| e["id"].as_str().map(String::from)).collect();
    let mut out = vec![];
    for v in [&mut ours, &mut theirs] {
        v.as_object_mut().unwrap().remove("source");
        for e in v["elements"].as_array_mut().unwrap() {
            let id = e["id"].as_str().unwrap_or_default().to_string();
            let o = e.as_object_mut().unwrap();
            for k in MADE_UP { o.remove(*k); }
            if !had_seed.contains(&id) { o.remove("seed"); }
        }
    }
    // order first, then each element by id
    let ids = |v: &Value| v["elements"].as_array().unwrap().iter().map(|e| e["id"].as_str().unwrap_or_default().to_string()).collect::<Vec<_>>();
    if ids(&ours) != ids(&theirs) { out.push(format!("elements order: ours {:?}, upstream {:?}", ids(&ours), ids(&theirs))); }
    let take = |v: &mut Value| std::mem::take(v["elements"].as_array_mut().unwrap());
    let (oe, te) = (take(&mut ours), take(&mut theirs));
    for t in &te {
        let id = t["id"].as_str().unwrap_or_default();
        match oe.iter().find(|o| o["id"].as_str() == Some(id)) {
            Some(o) => diff(&format!("elements[{id}]"), o, t, &mut out),
            None => out.push(format!("elements[{id}]: only upstream")),
        }
    }
    for o in &oe {
        let id = o["id"].as_str().unwrap_or_default();
        if !te.iter().any(|t| t["id"].as_str() == Some(id)) { out.push(format!("elements[{id}]: only ours")); }
    }
    diff("", &ours, &theirs, &mut out);
    out.into_iter().map(|l| format!("{name} {}", l.trim_start_matches('.'))).collect()
}

#[test]
fn files_read_and_write_as_upstream_does() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut names: Vec<String> = std::fs::read_dir(dir.join("corpus")).unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok()).filter(|n| n.ends_with(".excalidraw")).collect();
    names.sort();
    assert!(!names.is_empty());
    let mut found = BTreeSet::new();
    for name in &names {
        let input = std::fs::read_to_string(dir.join("corpus").join(name)).unwrap();
        let golden = std::fs::read_to_string(dir.join("oracle/format").join(name.replace(".excalidraw", ".json")))
            .unwrap_or_else(|_| panic!("no golden for {name}: run `npm run gen` in tools/excalidraw-oracle"));
        found.extend(differences(name, &input, &golden));
    }
    let known_text = std::fs::read_to_string(dir.join("oracle/format-known.txt")).unwrap_or_default();
    let known: BTreeSet<String> = known_text.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| l.split("  # ").next().unwrap().trim_end().to_string()).collect();
    let new: Vec<&String> = found.difference(&known).collect();
    let gone: Vec<&String> = known.difference(&found).collect();
    assert!(new.is_empty() && gone.is_empty(),
        "\nnew differences from upstream (port them, or list them with their reason in format-known.txt):\n  {}\nlisted but gone (delete them from format-known.txt):\n  {}\n",
        new.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n  "), gone.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n  "));
}
