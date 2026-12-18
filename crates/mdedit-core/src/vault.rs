//! A vault is any directory of notes. Opening it creates `<vault>/.mdedit/`
//! with a `config.toml` that carries the vault's stable id.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Name of the per-vault metadata directory.
pub const META_DIR: &str = ".mdedit";
const CONFIG_FILE: &str = "config.toml";

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("{0} is not a directory")]
    NotADirectory(PathBuf),
    #[error("could not read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid vault config {path}: {source}")]
    Config {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },
}

/// Settings stored in `<vault>/.mdedit/config.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultConfig {
    /// Stable identifier, used by sync to name the vault on the server.
    pub id: Uuid,
    #[serde(default)]
    pub preview: PreviewConfig,
}

/// `[preview]` in `config.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewConfig {
    /// Load `http(s)` images in the preview. Off by default: loading them
    /// tells the image's server that the note was opened.
    #[serde(default)]
    pub remote_images: bool,
}

impl VaultConfig {
    fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            preview: PreviewConfig::default(),
        }
    }
}

/// Where a path given to mdedit (`mdedit <path>`, or a folder or file the
/// system asks it to open) leads: a vault, and a file in it to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenTarget {
    /// The vault folder (canonical).
    pub root: PathBuf,
    /// The file to open, relative to `root` with `/`; `None` for a folder.
    pub file: Option<String>,
}

/// The vault `path` belongs to: the nearest folder at or above it with a
/// `.mdedit/config.toml` that has a vault id. Without one, a folder becomes
/// a vault itself, and a file's folder does.
pub fn locate(path: &Path) -> std::io::Result<OpenTarget> {
    let path = fs::canonicalize(path)?;
    let start = if path.is_dir() { path.as_path() } else { path.parent().unwrap_or(&path) };
    let root = start
        .ancestors()
        .find(|dir| is_vault(dir))
        .unwrap_or(start)
        .to_path_buf();
    let file = (!path.is_dir())
        .then(|| crate::paths::to_rel(&root, &path))
        .flatten();
    Ok(OpenTarget { root, file })
}

/// `dir` has a vault config with an id.
fn is_vault(dir: &Path) -> bool {
    fs::read_to_string(dir.join(META_DIR).join(CONFIG_FILE))
        .ok()
        .and_then(|text| toml::from_str::<VaultConfig>(&text).ok())
        .is_some()
}

#[derive(Debug, Clone)]
pub struct Vault {
    root: PathBuf,
    config: VaultConfig,
}

impl Vault {
    /// Opens `path` as a vault, creating `.mdedit/config.toml` if missing.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, VaultError> {
        let path = path.as_ref();
        let io = |path: &Path| {
            let path = path.to_path_buf();
            move |source| VaultError::Io { path, source }
        };

        let root = fs::canonicalize(path).map_err(io(path))?;
        if !root.is_dir() {
            return Err(VaultError::NotADirectory(root));
        }

        let meta = root.join(META_DIR);
        fs::create_dir_all(&meta).map_err(io(&meta))?;

        let config_path = meta.join(CONFIG_FILE);
        let config = match fs::read_to_string(&config_path) {
            Ok(text) => toml::from_str(&text).map_err(|source| VaultError::Config {
                path: config_path.clone(),
                source,
            })?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let config = VaultConfig::new();
                let text = toml::to_string_pretty(&config).expect("config serializes");
                fs::write(&config_path, text).map_err(io(&config_path))?;
                config
            }
            Err(err) => return Err(io(&config_path)(err)),
        };

        Ok(Self { root, config })
    }

    /// Canonical path of the vault directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn id(&self) -> Uuid {
        self.config.id
    }

    pub fn config(&self) -> &VaultConfig {
        &self.config
    }

    /// Display name: the directory's name.
    pub fn name(&self) -> String {
        self.root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.root.display().to_string())
    }

    /// Path of the vault's `.mdedit` metadata directory.
    pub fn meta_dir(&self) -> PathBuf {
        self.root.join(META_DIR)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_creates_config_and_keeps_id() {
        let dir = tempfile::tempdir().unwrap();
        let first = Vault::open(dir.path()).unwrap();
        assert!(dir.path().join(".mdedit/config.toml").is_file());

        let second = Vault::open(dir.path()).unwrap();
        assert_eq!(first.id(), second.id());
        assert_eq!(first.root(), second.root());
    }

    #[test]
    fn locate_finds_the_enclosing_vault() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let sub = dir.path().join("notes/deep");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("a b.md"), "# hi").unwrap();
        // a file deep inside: the vault, and the file relative to it
        let t = locate(&sub.join("a b.md")).unwrap();
        assert_eq!(t.root, vault.root());
        assert_eq!(t.file.as_deref(), Some("notes/deep/a b.md"));
        // a folder inside: the vault, no file
        let t = locate(&sub).unwrap();
        assert_eq!((t.root.as_path(), t.file), (vault.root(), None));
    }

    #[test]
    fn locate_without_a_vault_uses_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        fs::write(root.join("todo.md"), "").unwrap();
        assert_eq!(locate(&root).unwrap(), OpenTarget { root: root.clone(), file: None });
        assert_eq!(locate(&root.join("todo.md")).unwrap(), OpenTarget { root: root.clone(), file: Some("todo.md".into()) });
        // a `.mdedit` folder without a config (or a broken one) isn't a vault
        let inner = root.join("inner");
        fs::create_dir_all(inner.join(META_DIR)).unwrap();
        fs::write(inner.join(".mdedit/config.toml"), "id = 3").unwrap();
        assert_eq!(locate(&inner).unwrap().root, inner);
        assert!(locate(&root.join("missing.md")).is_err());
    }

    #[test]
    fn open_rejects_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("note.md");
        fs::write(&file, "# hi").unwrap();
        assert!(matches!(
            Vault::open(&file),
            Err(VaultError::NotADirectory(_))
        ));
    }

    #[test]
    fn open_reports_bad_config() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(META_DIR)).unwrap();
        fs::write(dir.path().join(".mdedit/config.toml"), "id = 3").unwrap();
        assert!(matches!(
            Vault::open(dir.path()),
            Err(VaultError::Config { .. })
        ));
    }
}
