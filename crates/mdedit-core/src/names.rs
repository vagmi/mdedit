//! Resolves note names (as written in `[[wikilinks]]`) to vault paths.

use std::collections::HashMap;

use crate::{Node, paths};

#[derive(Debug, Default, Clone)]
pub struct NameIndex {
    /// Lowercased file name, and lowercased stem for `.md` files -> paths.
    by_name: HashMap<String, Vec<String>>,
    /// Lowercased path -> path as on disk.
    by_path: HashMap<String, String>,
}

impl NameIndex {
    pub fn from_nodes(nodes: &[Node]) -> Self {
        let mut index = Self::default();
        index.add(nodes);
        for paths in index.by_name.values_mut() {
            paths.sort_by(|a, b| depth(a).cmp(&depth(b)).then_with(|| a.cmp(b)));
            paths.dedup();
        }
        index
    }

    fn add(&mut self, nodes: &[Node]) {
        for node in nodes {
            match &node.children {
                Some(children) => self.add(children),
                None => {
                    let lower = node.name.to_lowercase();
                    if let Some(stem) = lower.strip_suffix(".md") {
                        self.by_name
                            .entry(stem.to_string())
                            .or_default()
                            .push(node.path.clone());
                    }
                    self.by_name
                        .entry(lower)
                        .or_default()
                        .push(node.path.clone());
                    self.by_path
                        .insert(node.path.to_lowercase(), node.path.clone());
                }
            }
        }
    }

    /// Resolves `target` (a name like `Plan`, `image.png`, or a path like
    /// `projects/Plan`) as linked from the note at `from`. Matching ignores
    /// case. Among notes with the same name, one in `from`'s folder wins,
    /// then the shallowest path.
    pub fn resolve(&self, target: &str, from: &str) -> Option<String> {
        let target = target.trim().trim_start_matches('/');
        if target.is_empty() {
            return None;
        }
        let lower = target.to_lowercase();
        if lower.contains('/') {
            let folder = paths::parent(from).to_lowercase();
            let candidates = [
                lower.clone(),
                format!("{lower}.md"),
                paths::join(&folder, &lower),
                format!("{}.md", paths::join(&folder, &lower)),
            ];
            return candidates.iter().find_map(|c| self.by_path.get(c).cloned());
        }
        let found = self.by_name.get(&lower)?;
        let folder = paths::parent(from);
        found
            .iter()
            .find(|p| paths::parent(p) == folder)
            .or_else(|| found.first())
            .cloned()
    }

    pub fn contains(&self, path: &str) -> bool {
        self.by_path.contains_key(&path.to_lowercase())
    }
}

fn depth(path: &str) -> usize {
    path.matches('/').count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> Node {
        Node {
            path: path.into(),
            name: paths::file_name(path).into(),
            children: None,
        }
    }

    fn dir(path: &str, children: Vec<Node>) -> Node {
        Node {
            path: path.into(),
            name: paths::file_name(path).into(),
            children: Some(children),
        }
    }

    #[test]
    fn resolves_by_name_folder_and_path() {
        let index = NameIndex::from_nodes(&[
            dir("a", vec![file("a/Plan.md"), file("a/pic.png")]),
            dir("b", vec![dir("b/c", vec![file("b/c/Plan.md")])]),
            file("Plan.md"),
            file("Other.md"),
        ]);
        assert_eq!(
            index.resolve("plan", "Other.md").as_deref(),
            Some("Plan.md")
        );
        assert_eq!(
            index.resolve("Plan", "a/x.md").as_deref(),
            Some("a/Plan.md")
        );
        assert_eq!(
            index.resolve("b/c/plan", "Other.md").as_deref(),
            Some("b/c/Plan.md")
        );
        assert_eq!(
            index.resolve("c/Plan.md", "b/x.md").as_deref(),
            Some("b/c/Plan.md")
        );
        assert_eq!(
            index.resolve("pic.png", "Other.md").as_deref(),
            Some("a/pic.png")
        );
        assert_eq!(index.resolve("missing", "Other.md"), None);
        assert!(index.contains("a/plan.md"));
    }
}
