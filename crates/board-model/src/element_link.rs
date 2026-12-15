//! Links to elements, after Excalidraw `element/src/elementLink.ts`,
//! `actions/actionElementLink.ts` (what can be linked) and the link targets of
//! `components/App.viewport.ts` (`getElementsFromId`) @ 3a317b5.
//!
//! Same link form as upstream: the board's own URL with `?element=<id>`
//! (`defaultGetElementLinkFromSelection`). The host chooses that URL (upstream:
//! the page's; mdedit: a link to the board's file) and decides whether a link
//! it is given leads into the board that is open (upstream compares hosts).
//! Differs from quiet-md, whose links were its own app URLs.

use super::app_state::AppState;
use super::groups::{elements_are_in_same_group, is_element_in_group};
use super::types::Element;

/// `ELEMENT_LINK_KEY`: the query parameter naming the element.
pub const ELEMENT_LINK_KEY: &str = "element";

/// What a link to a selection names (`getLinkIdAndTypeFromSelection`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkId { Element(String), Group(String) }

impl LinkId {
    pub fn id(&self) -> &str { match self { LinkId::Element(s) | LinkId::Group(s) => s } }
}

/// `canCreateLinkFromElements`: one element, or several all in one group.
pub fn can_create_link_from_elements(selected: &[&Element]) -> bool {
    selected.len() == 1 || (selected.len() > 1 && elements_are_in_same_group(selected))
}

/// `getLinkIdAndTypeFromSelection`: the one element, else the selected group
/// (upstream takes the first key of `selectedGroupIds`, in insertion order;
/// ours are sorted, so the first one selected), else the first element's
/// innermost group.
pub fn get_link_id_and_type_from_selection(selected: &[&Element], a: &AppState) -> Option<LinkId> {
    if selected.is_empty() || !can_create_link_from_elements(selected) { return None; }
    if let [e] = selected { return Some(LinkId::Element(e.id.clone())); }
    let group = a.selected_group_ids.iter().find(|(_, on)| **on).map(|(g, _)| g.clone()).or_else(|| a.selected_group_ids.keys().next().cloned());
    group.or_else(|| selected[0].group_ids.first().cloned()).map(LinkId::Group)
}

/// `defaultGetElementLinkFromSelection`: the board's own URL (`base`, which
/// the host chooses: upstream uses `window.location.href`, mdedit a link to
/// the board's file) with `?element=<id>` set, replacing any `element` there.
pub fn element_link(base: &str, id: &str) -> String {
    let (head, frag) = base.split_once('#').map_or((base, None), |(h, f)| (h, Some(f)));
    let (path, query) = head.split_once('?').map_or((head, ""), |(p, q)| (p, q));
    let mut params: Vec<&str> = query.split('&').filter(|p| !p.is_empty() && p.split('=').next() != Some(ELEMENT_LINK_KEY)).collect();
    let pair = format!("{ELEMENT_LINK_KEY}={}", encode(id));
    params.push(&pair);
    let mut out = format!("{path}?{}", params.join("&"));
    if let Some(f) = frag { out.push('#'); out.push_str(f); }
    out
}

/// A link to an element, as `parse_element_link` reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElementLink {
    /// The link without its `element` parameter and fragment: which board it
    /// is in, for the host to compare with its own (upstream compares hosts).
    pub base: String,
    /// The element (or group) id.
    pub element: String,
}

/// `parseElementLinkFromURL`: an absolute URL with a non-empty `?element=`.
pub fn parse_element_link(url: &str) -> Option<ElementLink> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://")?;
    if scheme.is_empty() || !scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) { return None; }
    let head = rest.split_once('#').map_or(rest, |(r, _)| r);
    let (path, query) = head.split_once('?')?;
    let element = query.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| *k == ELEMENT_LINK_KEY)
        .and_then(|(_, v)| decode(v)).filter(|v| !v.is_empty() && !v.contains(char::is_whitespace))?;
    let others: Vec<&str> = query.split('&').filter(|p| !p.is_empty() && p.split('=').next() != Some(ELEMENT_LINK_KEY)).collect();
    let base = if others.is_empty() { format!("{scheme}://{path}") } else { format!("{scheme}://{path}?{}", others.join("&")) };
    Some(ElementLink { base, element })
}

/// `isElementLink`: a link to an element of a board whose URL starts with
/// `own_origin` (upstream: the same host as the page).
pub fn is_element_link(url: &str, own_origin: &str) -> bool {
    parse_element_link(url).is_some_and(|l| l.base.starts_with(own_origin))
}

fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { out.push(b as char); } else { out.push_str(&format!("%{b:02X}")); }
    }
    out
}

fn decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => { out.push(u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()?); i += 3; }
            b'+' => { out.push(b' '); i += 1; }
            c => { out.push(c); i += 1; }
        }
    }
    String::from_utf8(out).ok()
}

/// `getElementsFromId`: the element with that id, else the group's elements
/// (non-deleted ones in both cases).
pub fn get_elements_from_id<'a>(elements: &'a [Element], id: &str) -> Vec<&'a Element> {
    if let Some(e) = elements.iter().find(|e| e.id == id && !e.is_deleted) { return vec![e]; }
    elements.iter().filter(|e| !e.is_deleted && is_element_in_group(e, id)).collect()
}
