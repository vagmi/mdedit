//! File operations on a vault, all addressed by vault-relative path.

use std::fs;
use std::io::Write as _;

use anyhow::{Context as _, bail};
use sha2::{Digest as _, Sha256};

use crate::{Vault, paths};

/// SHA-256 of `bytes`, lowercase hex. Used to tell our own writes from
/// external changes, and later by sync.
pub fn content_hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// What is on disk now compared with the hash we last read or wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiskCheck {
    Unchanged,
    Changed { text: String, hash: String },
    Missing,
}

impl Vault {
    /// Reads a note as UTF-8 (lossily), returning its text and content hash.
    pub fn read_note(&self, rel: &str) -> anyhow::Result<(String, String)> {
        let path = paths::to_abs(self.root(), rel)?;
        let bytes = fs::read(&path).with_context(|| format!("reading {rel}"))?;
        let hash = content_hash(&bytes);
        Ok((String::from_utf8_lossy(&bytes).into_owned(), hash))
    }

    /// A file's content hash, as `read_note` and `check_disk` compute it,
    /// without reading it as text (a picture).
    pub fn file_hash(&self, rel: &str) -> anyhow::Result<String> {
        let path = paths::to_abs(self.root(), rel)?;
        let bytes = fs::read(&path).with_context(|| format!("reading {rel}"))?;
        Ok(content_hash(&bytes))
    }

    /// Writes a note atomically (temp file + rename) and returns its hash.
    pub fn write_note(&self, rel: &str, text: &str) -> anyhow::Result<String> {
        let path = paths::to_abs(self.root(), rel)?;
        let dir = path.parent().context("note has no parent folder")?;
        fs::create_dir_all(dir).with_context(|| format!("creating folder for {rel}"))?;
        let tmp = dir.join(format!(".{}.mdedit-tmp", paths::file_name(rel)));
        {
            let mut file = fs::File::create(&tmp).with_context(|| format!("writing {rel}"))?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
        }
        fs::rename(&tmp, &path).with_context(|| format!("saving {rel}"))?;
        Ok(content_hash(text.as_bytes()))
    }

    /// Compares the file on disk with `known_hash`.
    pub fn check_disk(&self, rel: &str, known_hash: &str) -> DiskCheck {
        match self.read_note(rel) {
            Ok((_, hash)) if hash == known_hash => DiskCheck::Unchanged,
            Ok((text, hash)) => DiskCheck::Changed { text, hash },
            Err(_) => {
                if paths::to_abs(self.root(), rel).is_ok_and(|p| p.exists()) {
                    DiskCheck::Unchanged // transient read failure; try again next event
                } else {
                    DiskCheck::Missing
                }
            }
        }
    }

    /// Creates an empty note in `folder`. `name` defaults to "Untitled";
    /// `.md` is added when missing and a number is appended if the name is
    /// taken. Returns the new note's path.
    pub fn create_note(&self, folder: &str, name: Option<&str>) -> anyhow::Result<String> {
        let stem = name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or("Untitled");
        let stem = stem.strip_suffix(".md").unwrap_or(stem);
        let rel = self.unique_path(folder, stem, ".md")?;
        let path = paths::to_abs(self.root(), &rel)?;
        fs::create_dir_all(path.parent().unwrap())?;
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .with_context(|| format!("creating {rel}"))?;
        Ok(rel)
    }

    /// Creates a file with `contents` in `folder`, named `name` (default
    /// "Untitled") with `ext` added when missing, numbered if the name is
    /// taken. Returns the new file's path.
    pub fn create_file(
        &self,
        folder: &str,
        name: Option<&str>,
        ext: &str,
        contents: &str,
    ) -> anyhow::Result<String> {
        self.create_file_bytes(folder, name, ext, contents.as_bytes())
    }

    /// [`create_file`](Self::create_file) with any bytes (a picture).
    pub fn create_file_bytes(
        &self,
        folder: &str,
        name: Option<&str>,
        ext: &str,
        contents: &[u8],
    ) -> anyhow::Result<String> {
        let stem = name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or("Untitled");
        let stem = stem.strip_suffix(ext).unwrap_or(stem);
        let rel = self.unique_path(folder, stem, ext)?;
        let path = paths::to_abs(self.root(), &rel)?;
        fs::create_dir_all(path.parent().unwrap())?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .with_context(|| format!("creating {rel}"))?;
        file.write_all(contents)
            .with_context(|| format!("writing {rel}"))?;
        Ok(rel)
    }

    /// Creates a folder in `folder`, numbering the name if it is taken.
    pub fn create_folder(&self, folder: &str, name: Option<&str>) -> anyhow::Result<String> {
        let name = name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or("New folder");
        let rel = self.unique_path(folder, name, "")?;
        fs::create_dir_all(paths::to_abs(self.root(), &rel)?)
            .with_context(|| format!("creating {rel}"))?;
        Ok(rel)
    }

    /// Renames or moves `from` to `to` (both vault-relative). Missing parent
    /// folders of `to` are created; an existing `to` is never overwritten.
    pub fn rename(&self, from: &str, to: &str) -> anyhow::Result<String> {
        let from = paths::normalize(from)?;
        let to = paths::normalize(to)?;
        if from.is_empty() || to.is_empty() {
            bail!("cannot rename the vault root");
        }
        if paths::is_hidden(&to) {
            bail!("names starting with '.' are reserved");
        }
        if from == to {
            return Ok(to);
        }
        if paths::is_within(&to, &from) {
            bail!("cannot move {from} into itself");
        }
        let src = paths::to_abs(self.root(), &from)?;
        let dst = paths::to_abs(self.root(), &to)?;
        // A case-only rename on a case-insensitive filesystem reports `dst` as existing.
        let case_only = from.to_lowercase() == to.to_lowercase();
        if dst.exists() && !case_only {
            bail!("{to} already exists");
        }
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(&src, &dst).with_context(|| format!("moving {from} to {to}"))?;
        Ok(to)
    }

    /// Moves a file or folder to the system trash.
    pub fn trash(&self, rel: &str) -> anyhow::Result<()> {
        let rel = paths::normalize(rel)?;
        if rel.is_empty() {
            bail!("cannot delete the vault root");
        }
        let path = paths::to_abs(self.root(), &rel)?;
        trash::delete(&path).with_context(|| format!("moving {rel} to the trash"))
    }

    fn unique_path(&self, folder: &str, stem: &str, ext: &str) -> anyhow::Result<String> {
        let folder = paths::normalize(folder)?;
        if stem.contains('/') || stem.starts_with('.') {
            bail!("invalid name {stem:?}");
        }
        for n in 0..1000 {
            let name = if n == 0 {
                format!("{stem}{ext}")
            } else {
                format!("{stem} {n}{ext}")
            };
            let rel = paths::join(&folder, &name);
            paths::normalize(&rel)?;
            if !paths::to_abs(self.root(), &rel)?.exists() {
                return Ok(rel);
            }
        }
        bail!("too many files named {stem}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        (dir, vault)
    }

    #[test]
    fn create_numbers_duplicates() {
        let (_d, v) = vault();
        assert_eq!(
            v.create_file("b", Some("Plan.excalidraw"), ".excalidraw", "{}")
                .unwrap(),
            "b/Plan.excalidraw"
        );
        assert_eq!(
            v.create_file("b", Some("Plan"), ".excalidraw", "{}")
                .unwrap(),
            "b/Plan 1.excalidraw"
        );
        assert_eq!(v.read_note("b/Plan.excalidraw").unwrap().0, "{}");
        assert_eq!(v.create_note("", None).unwrap(), "Untitled.md");
        assert_eq!(v.create_note("", None).unwrap(), "Untitled 1.md");
        assert_eq!(
            v.create_note("a/b", Some("Idea.md")).unwrap(),
            "a/b/Idea.md"
        );
        assert_eq!(v.create_folder("", None).unwrap(), "New folder");
        assert_eq!(v.create_folder("", None).unwrap(), "New folder 1");
        assert!(v.create_note("", Some("../x")).is_err());
    }

    #[test]
    fn write_read_and_check_disk() {
        let (_d, v) = vault();
        let hash = v.write_note("n/a.md", "hello").unwrap();
        assert_eq!(
            v.read_note("n/a.md").unwrap(),
            ("hello".into(), hash.clone())
        );
        assert_eq!(v.check_disk("n/a.md", &hash), DiskCheck::Unchanged);
        fs::write(v.root().join("n/a.md"), "changed").unwrap();
        assert!(
            matches!(v.check_disk("n/a.md", &hash), DiskCheck::Changed { ref text, .. } if text == "changed")
        );
        fs::remove_file(v.root().join("n/a.md")).unwrap();
        assert_eq!(v.check_disk("n/a.md", &hash), DiskCheck::Missing);
    }

    #[test]
    fn rename_moves_and_refuses_overwrite() {
        let (_d, v) = vault();
        v.write_note("a.md", "a").unwrap();
        v.write_note("b.md", "b").unwrap();
        assert!(v.rename("a.md", "b.md").is_err());
        assert_eq!(v.rename("a.md", "sub/dir/a.md").unwrap(), "sub/dir/a.md");
        assert!(v.root().join("sub/dir/a.md").is_file());
        assert!(v.rename("sub", "sub/inner").is_err());
        assert!(v.rename("b.md", ".hidden.md").is_err());
        assert_eq!(v.rename("b.md", "B.md").unwrap(), "B.md");
    }
}
