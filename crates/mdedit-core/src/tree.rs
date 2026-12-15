//! Scanning a vault into a sorted tree, honouring `.gitignore`/`.ignore`
//! files and skipping hidden entries.

use std::collections::BTreeMap;
use std::path::Path;

use crate::paths;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// Vault-relative path.
    pub path: String,
    pub name: String,
    /// `Some` for folders (possibly empty), `None` for files.
    pub children: Option<Vec<Node>>,
}

impl Node {
    pub fn is_dir(&self) -> bool {
        self.children.is_some()
    }
}

/// Scans `root` recursively. Folders come before files; names sort
/// case-insensitively.
pub fn scan(root: &Path) -> Vec<Node> {
    // parent rel path -> (rel path, is_dir)
    let mut by_parent: BTreeMap<String, Vec<(String, bool)>> = BTreeMap::new();
    let walker = ignore::WalkBuilder::new(root)
        .hidden(true)
        .git_ignore(true)
        .require_git(false)
        .follow_links(false)
        .build();
    for entry in walker.flatten() {
        let Some(rel) = paths::to_rel(root, entry.path()) else {
            continue;
        };
        if rel.is_empty() || paths::is_hidden(&rel) {
            continue;
        }
        let is_dir = entry.file_type().is_some_and(|t| t.is_dir());
        by_parent
            .entry(paths::parent(&rel).to_string())
            .or_default()
            .push((rel, is_dir));
    }
    build(&mut by_parent, "")
}

fn build(by_parent: &mut BTreeMap<String, Vec<(String, bool)>>, parent: &str) -> Vec<Node> {
    let mut entries = by_parent.remove(parent).unwrap_or_default();
    entries.sort_by(|(a, a_dir), (b, b_dir)| {
        b_dir
            .cmp(a_dir)
            .then_with(|| {
                paths::file_name(a)
                    .to_lowercase()
                    .cmp(&paths::file_name(b).to_lowercase())
            })
            .then_with(|| a.cmp(b))
    });
    entries
        .into_iter()
        .map(|(rel, is_dir)| Node {
            name: paths::file_name(&rel).to_string(),
            children: is_dir.then(|| build(by_parent, &rel)),
            path: rel,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn scan_sorts_and_skips_hidden_and_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("b-folder/nested")).unwrap();
        fs::create_dir_all(root.join(".mdedit")).unwrap();
        fs::create_dir_all(root.join("build")).unwrap();
        fs::write(root.join(".gitignore"), "build/\n").unwrap();
        fs::write(root.join("Zeta.md"), "").unwrap();
        fs::write(root.join("alpha.md"), "").unwrap();
        fs::write(root.join("b-folder/nested/deep.md"), "").unwrap();
        fs::write(root.join(".mdedit/config.toml"), "").unwrap();
        fs::write(root.join("build/out.md"), "").unwrap();

        let tree = scan(root);
        let names: Vec<_> = tree.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["b-folder", "alpha.md", "Zeta.md"]);
        let nested = &tree[0].children.as_ref().unwrap()[0];
        assert_eq!(nested.path, "b-folder/nested");
        assert_eq!(
            nested.children.as_ref().unwrap()[0].path,
            "b-folder/nested/deep.md"
        );
    }
}
