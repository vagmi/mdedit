//! `reconcile::reconcile_elements` against upstream's `reconcileElements` at
//! the pin (`fixtures/oracle/reconcile.json`, made by tools/excalidraw-oracle
//! `gen/reconcile.mjs`). Each case gives local and remote elements as
//! `[id, version, versionNonce, index]`; the result must keep the same
//! copies, in the same order, with the same indices.
//!
//! Where repairing indices touched an element, upstream bumps its version and
//! draws a new random `versionNonce` (`syncInvalidIndices`): the version is
//! compared, the nonce isn't. Every other nonce is.
//!
//! `KNOWN` lists the cases where the port differs on purpose, with the
//! reason; they must still differ (delete the entry once one matches).

use board_model::reconcile::reconcile_elements;
use board_model::restore::{RestoreOpts, restore_elements};
use board_model::types::Element;
use serde_json::{Value, json};

fn build(specs: &Value) -> Vec<Element> {
    specs.as_array().unwrap().iter().enumerate().map(|(i, s)| {
        let raw = json!([{ "id": s[0], "type": "rectangle", "x": i as f64 * 10., "y": 0, "width": 5, "height": 5 }]);
        let mut e = restore_elements(Some(&raw), None, &RestoreOpts::load()).remove(0);
        e.version = s[1].as_i64().unwrap();
        e.version_nonce = s[2].as_i64().unwrap();
        e.index = s[3].as_str().map(String::from);
        e
    }).collect()
}

/// Cases the port gets differently, and why.
const KNOWN: &[(&str, &str)] = &[
    // `orderByFractionalIndex`'s comparator returns 1 whenever an index is
    // missing, which isn't an order: the result is whatever V8's TimSort makes
    // of it. quiet-md leaves the array as it is instead (`fractional_index.rs`).
    // Restoring a file assigns every index first, so only hand-built scenes
    // can get here. Matching it means porting V8's array sort.
    ("missing index repaired", "V8 sort order with a missing index"),
];

#[test]
fn matches_upstream() {
    let golden: Value = serde_json::from_str(include_str!("fixtures/oracle/reconcile.json")).unwrap();
    let cases = golden["cases"].as_array().unwrap();
    assert!(cases.len() >= 12);
    for c in cases {
        let name = c["name"].as_str().unwrap();
        let (local, remote) = (build(&c["local"]), build(&c["remote"]));
        let editing: Vec<&str> = c["editing"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        let got = reconcile_elements(&local, &remote, &editing);
        let want = c["result"].as_array().unwrap();
        if let Some((_, why)) = KNOWN.iter().find(|(n, _)| *n == name) {
            let same = got.iter().map(|e| (e.id.as_str(), e.index.as_deref())).eq(want.iter().map(|w| (w[0].as_str().unwrap(), w[3].as_str())));
            assert!(!same, "{name} now matches upstream: remove it from KNOWN ({why})");
            continue;
        }
        let ids = |v: &[Element]| v.iter().map(|e| e.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&got), want.iter().map(|w| w[0].as_str().unwrap().to_string()).collect::<Vec<_>>(), "{name}: order");
        for (g, w) in got.iter().zip(want) {
            assert_eq!(g.index.as_deref(), w[3].as_str(), "{name}: {} index", g.id);
            assert_eq!(g.version, w[1].as_i64().unwrap(), "{name}: {} version", g.id);
            // the copy kept, unless repairing its index renewed the nonce
            let given = local.iter().chain(&remote).any(|e| e.id == g.id && e.version == g.version);
            if given { assert_eq!(g.version_nonce, w[2].as_i64().unwrap(), "{name}: {} nonce (which copy)", g.id); }
        }
    }
}
