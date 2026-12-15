//! Vault-relative paths: always `/`-separated, never absolute, never `..`.

use std::path::{Component, Path, PathBuf};

/// Converts an absolute path inside `root` to a vault-relative path.
pub fn to_rel(root: &Path, abs: &Path) -> Option<String> {
    let rel = abs.strip_prefix(root).ok()?;
    let parts: Vec<_> = rel
        .components()
        .map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Option<_>>()?;
    Some(parts.join("/"))
}

/// Joins a vault-relative path onto `root`, rejecting anything that could
/// escape the vault.
pub fn to_abs(root: &Path, rel: &str) -> anyhow::Result<PathBuf> {
    let rel = normalize(rel)?;
    Ok(rel
        .split('/')
        .filter(|s| !s.is_empty())
        .fold(root.to_path_buf(), |p, s| p.join(s)))
}

/// Trims slashes and whitespace and rejects `.`/`..` and empty segments.
pub fn normalize(rel: &str) -> anyhow::Result<String> {
    let trimmed = rel.trim().trim_matches('/');
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let mut parts = Vec::new();
    for part in trimmed.split('/') {
        let part = part.trim();
        if part.is_empty() || part == "." || part == ".." || part.contains('\\') {
            anyhow::bail!("invalid path {rel:?}");
        }
        parts.push(part);
    }
    Ok(parts.join("/"))
}

/// The parent folder of a vault-relative path (`""` for the vault root).
pub fn parent(rel: &str) -> &str {
    rel.rsplit_once('/').map(|(p, _)| p).unwrap_or("")
}

/// The last segment of a vault-relative path.
pub fn file_name(rel: &str) -> &str {
    rel.rsplit_once('/').map(|(_, n)| n).unwrap_or(rel)
}

/// `parent/name`, or just `name` at the root.
pub fn join(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_string()
    } else {
        format!("{parent}/{name}")
    }
}

/// True if `path` is `ancestor` or lies inside it.
pub fn is_within(path: &str, ancestor: &str) -> bool {
    ancestor.is_empty()
        || path == ancestor
        || (path.starts_with(ancestor) && path.as_bytes().get(ancestor.len()) == Some(&b'/'))
}

/// Paths the app never shows or watches: any segment starting with `.`
/// (`.mdedit`, `.git`, editor temp files).
pub fn is_hidden(rel: &str) -> bool {
    rel.split('/').any(|s| s.starts_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_rejects_escapes() {
        assert_eq!(normalize("/a/b/").unwrap(), "a/b");
        assert_eq!(normalize("").unwrap(), "");
        assert!(normalize("a/../b").is_err());
        assert!(normalize("a//b").is_err());
        assert!(normalize("./a").is_err());
    }

    #[test]
    fn rel_and_abs_round_trip() {
        let root = Path::new("/vault");
        let abs = to_abs(root, "notes/a.md").unwrap();
        assert_eq!(abs, Path::new("/vault/notes/a.md"));
        assert_eq!(to_rel(root, &abs).unwrap(), "notes/a.md");
        assert_eq!(to_rel(root, Path::new("/elsewhere")), None);
    }

    #[test]
    fn helpers() {
        assert_eq!(parent("a/b/c.md"), "a/b");
        assert_eq!(parent("c.md"), "");
        assert_eq!(file_name("a/b/c.md"), "c.md");
        assert_eq!(join("", "x"), "x");
        assert!(is_within("a/b", "a"));
        assert!(!is_within("ab", "a"));
        assert!(is_within("anything", ""));
        assert!(is_hidden(".mdedit/config.toml"));
        assert!(!is_hidden("notes/a.md"));
    }
}
