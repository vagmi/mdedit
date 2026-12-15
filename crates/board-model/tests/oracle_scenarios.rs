//! What the interaction scenarios recorded in the real Excalidraw app
//! (`fixtures/oracle/scenarios/`, made by tools/excalidraw-oracle
//! `gen/scenarios.mjs` from `scenarios/*.json`; docs/excalidraw-support.md
//! §7.4).
//!
//! Replaying the steps needs the editor (board-editor, B3), whose tests will
//! compare every snapshot. Until then this checks what the model alone can,
//! for each snapshot: the file excalidraw.com saves from that editor state
//! (`saved`), read and written by the model, comes out as upstream reading
//! and saving it again does (`reloaded`). Upstream's in-memory elements
//! aren't the comparison: its own restore normalises them (`boundElements`
//! null becomes [], for one), as ours does.

mod common;

use board_model::file::BoardFile;
use common::diff;
use serde_json::Value;
use std::path::Path;

#[test]
fn upstream_scenes_survive_the_model() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/oracle/scenarios");
    let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    names.sort();
    assert!(names.len() >= 2, "no scenario recordings: run `npm run gen:scenarios` in tools/excalidraw-oracle");
    let mut problems = vec![];
    let mut snapshots = 0;
    for path in &names {
        let rec: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        for snap in rec["snapshots"].as_array().unwrap() {
            snapshots += 1;
            let mut ours: Value = serde_json::from_str(&BoardFile::from_file(&snap["saved"].to_string()).unwrap().file_json()).unwrap();
            let mut theirs = snap["reloaded"].clone();
            for v in [&mut ours, &mut theirs] { v.as_object_mut().unwrap().remove("source"); }
            let mut out = vec![];
            diff("", &ours, &theirs, &mut out);
            let name = path.file_name().unwrap().to_string_lossy();
            problems.extend(out.into_iter().map(|l| format!("{name} step {}: {l}", snap["step"])));
        }
    }
    assert!(snapshots >= 5);
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}
