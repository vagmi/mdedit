//! Merging two copies of a board element by element, after Excalidraw
//! `packages/excalidraw/data/reconcile.ts` @ 0d9da45 (`reconcileElements`,
//! `shouldDiscardRemoteElement`). Upstream merges a collaborator's scene into
//! the local one; mdedit also uses it for a board changed on disk and in the
//! editor at once, and for sync (docs/excalidraw-support.md §9).
//!
//! Each element id keeps one copy: the higher `version`; on equal versions
//! the lower `versionNonce`, so every side picks the same one. A local
//! element being created or resized keeps the local copy. The result is in
//! fractional-index order with duplicate or invalid indices repaired.
//!
//! Differs: upstream reads the elements being edited from the app state
//! (`resizingElement`, `newElement`); here the caller passes their ids.
//! Upstream's throttled index validation (dev builds only) is left out.

use crate::fractional_index::{order_by_fractional_index, sync_invalid_indices};
use crate::types::Element;
use rustc_hash::{FxHashMap, FxHashSet};

/// `shouldDiscardRemoteElement`: whether the local copy wins.
pub fn should_discard_remote_element(editing: &[&str], local: Option<&Element>, remote: &Element) -> bool {
    let Some(local) = local else { return false };
    editing.contains(&local.id.as_str())
        || local.version > remote.version
        || (local.version == remote.version && local.version_nonce <= remote.version_nonce)
}

/// `reconcileElements`: `local` and `remote` merged, remote elements first
/// (in their order), then the local ones remote doesn't have, then sorted by
/// fractional index. `editing`: ids of local elements being created or
/// resized, which keep their local copy. Not a text in its editor: the editor
/// holds the draft and writes it over whatever the scene has by then, so a
/// newer remote copy is taken (upstream 894589f39).
pub fn reconcile_elements(local: &[Element], remote: &[Element], editing: &[&str]) -> Vec<Element> {
    let local_map: FxHashMap<&str, &Element> = local.iter().map(|e| (e.id.as_str(), e)).collect();
    let mut out: Vec<Element> = Vec::with_capacity(local.len().max(remote.len()));
    let mut added: FxHashSet<&str> = FxHashSet::default();
    for r in remote {
        if added.contains(r.id.as_str()) { continue; }
        match local_map.get(r.id.as_str()).copied() {
            Some(l) if should_discard_remote_element(editing, Some(l), r) => out.push(l.clone()),
            _ => out.push(r.clone()),
        }
        added.insert(r.id.as_str());
    }
    for l in local {
        if added.insert(l.id.as_str()) { out.push(l.clone()); }
    }
    order_by_fractional_index(&mut out);
    sync_invalid_indices(&mut out);
    out
}
