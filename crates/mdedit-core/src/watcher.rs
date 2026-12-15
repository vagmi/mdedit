//! Watches a vault directory and reports debounced, vault-relative changes.

use std::path::{Path, PathBuf};
use std::time::Duration;

use notify::EventKind;
use notify::event::{ModifyKind, RenameMode};
use notify_debouncer_full::{DebounceEventResult, new_debouncer};

use crate::paths;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultEvent {
    Created(String),
    Modified(String),
    Removed(String),
    Renamed {
        from: String,
        to: String,
    },
    /// Events were lost; reload everything.
    Rescan,
}

impl VaultEvent {
    /// The paths this event touches.
    pub fn paths(&self) -> Vec<&str> {
        match self {
            Self::Created(p) | Self::Modified(p) | Self::Removed(p) => vec![p],
            Self::Renamed { from, to } => vec![from, to],
            Self::Rescan => vec![],
        }
    }
}

/// Keeps the watch alive; dropping it stops watching.
pub struct VaultWatcher {
    _debouncer: Box<dyn std::any::Any + Send>,
}

/// Starts watching `root`. `on_events` runs on the watcher's thread with each
/// debounced batch (never empty).
pub fn watch(
    root: &Path,
    on_events: impl Fn(Vec<VaultEvent>) + Send + 'static,
) -> anyhow::Result<VaultWatcher> {
    let root_buf = root.to_path_buf();
    let mut debouncer = new_debouncer(
        Duration::from_millis(200),
        None,
        move |result: DebounceEventResult| {
            let events = match result {
                Ok(events) => events
                    .iter()
                    .flat_map(|e| translate(&root_buf, e.kind, &e.paths, e.need_rescan()))
                    .collect::<Vec<_>>(),
                Err(_) => vec![VaultEvent::Rescan],
            };
            let events = dedup(events);
            if !events.is_empty() {
                on_events(events);
            }
        },
    )?;
    debouncer.watch(root, notify::RecursiveMode::Recursive)?;
    Ok(VaultWatcher {
        _debouncer: Box::new(debouncer),
    })
}

fn translate(root: &Path, kind: EventKind, abs_paths: &[PathBuf], rescan: bool) -> Vec<VaultEvent> {
    if rescan {
        return vec![VaultEvent::Rescan];
    }
    let rel =
        |p: &PathBuf| paths::to_rel(root, p).filter(|r| !r.is_empty() && !paths::is_hidden(r));
    let rels: Vec<Option<String>> = abs_paths.iter().map(rel).collect();

    match kind {
        EventKind::Modify(ModifyKind::Name(RenameMode::Both)) if rels.len() == 2 => {
            match (rels[0].clone(), rels[1].clone()) {
                (Some(from), Some(to)) => vec![VaultEvent::Renamed { from, to }],
                // Saved via a hidden temp file, or moved out of view.
                (None, Some(to)) => vec![VaultEvent::Modified(to)],
                (Some(from), None) => vec![VaultEvent::Removed(from)],
                (None, None) => vec![],
            }
        }
        // FSEvents reports each side of a rename separately; decide by existence.
        EventKind::Modify(ModifyKind::Name(_)) => abs_paths
            .iter()
            .zip(rels)
            .filter_map(|(abs, rel)| {
                let rel = rel?;
                Some(if abs.exists() {
                    VaultEvent::Created(rel)
                } else {
                    VaultEvent::Removed(rel)
                })
            })
            .collect(),
        EventKind::Create(_) => rels
            .into_iter()
            .flatten()
            .map(VaultEvent::Created)
            .collect(),
        EventKind::Remove(_) => rels
            .into_iter()
            .flatten()
            .map(VaultEvent::Removed)
            .collect(),
        EventKind::Modify(ModifyKind::Metadata(_)) | EventKind::Access(_) => vec![],
        EventKind::Modify(_) | EventKind::Any | EventKind::Other => rels
            .into_iter()
            .flatten()
            .map(VaultEvent::Modified)
            .collect(),
    }
}

fn dedup(events: Vec<VaultEvent>) -> Vec<VaultEvent> {
    if events.contains(&VaultEvent::Rescan) {
        return vec![VaultEvent::Rescan];
    }
    let mut out: Vec<VaultEvent> = Vec::with_capacity(events.len());
    for e in events {
        if !out.contains(&e) {
            out.push(e);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{CreateKind, DataChange};

    #[test]
    fn translate_filters_hidden_and_maps_renames() {
        let root = Path::new("/v");
        let p = |s: &str| PathBuf::from(format!("/v/{s}"));
        assert_eq!(
            translate(
                root,
                EventKind::Create(CreateKind::File),
                &[p("a.md")],
                false
            ),
            vec![VaultEvent::Created("a.md".into())]
        );
        assert!(
            translate(
                root,
                EventKind::Create(CreateKind::File),
                &[p(".mdedit/x")],
                false
            )
            .is_empty()
        );
        assert_eq!(
            translate(
                root,
                EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
                &[p("a.md"), p("b/a.md")],
                false
            ),
            vec![VaultEvent::Renamed {
                from: "a.md".into(),
                to: "b/a.md".into()
            }]
        );
        assert_eq!(
            translate(
                root,
                EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
                &[p(".a.md.mdedit-tmp"), p("a.md")],
                false
            ),
            vec![VaultEvent::Modified("a.md".into())]
        );
        assert_eq!(
            translate(
                root,
                EventKind::Modify(ModifyKind::Data(DataChange::Content)),
                &[p("a.md")],
                true
            ),
            vec![VaultEvent::Rescan]
        );
    }

    #[test]
    fn watcher_reports_external_writes() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let _w = watch(&root, move |events| {
            let _ = tx.send(events);
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(100));
        std::fs::write(root.join("note.md"), "x").unwrap();

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut seen = Vec::new();
        while std::time::Instant::now() < deadline {
            if let Ok(batch) = rx.recv_timeout(Duration::from_millis(250)) {
                seen.extend(batch);
                if seen.iter().any(|e| e.paths().contains(&"note.md")) {
                    return;
                }
            }
        }
        panic!("no event for note.md, got {seen:?}");
    }
}
