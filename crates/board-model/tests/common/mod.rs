//! Shared by the oracle tests: comparing our JSON with upstream's.
#![allow(dead_code)]

use serde_json::Value;
use std::collections::BTreeSet;

/// Differences between two JSON values as `<path>: …` lines: numbers within
/// 1e-9, object keys in any order, arrays item by item.
pub fn diff(path: &str, ours: &Value, theirs: &Value, out: &mut Vec<String>) {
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

pub fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.chars().count() > 60 { format!("{}…", s.chars().take(60).collect::<String>()) } else { s }
}

