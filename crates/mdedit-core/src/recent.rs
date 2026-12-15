//! The list of recently opened vaults, kept in the app's config directory.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use serde::{Deserialize, Serialize};

const MAX_RECENT: usize = 10;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentVaults {
    /// Most recent first.
    pub paths: Vec<PathBuf>,
}

impl RecentVaults {
    /// `<config dir>/mdedit/recent.json`, e.g.
    /// `~/Library/Application Support/mdedit/recent.json` on macOS.
    pub fn default_path() -> Option<PathBuf> {
        dirs::config_dir().map(|dir| dir.join("mdedit").join("recent.json"))
    }

    /// Loads the list, treating a missing or unreadable file as empty.
    pub fn load(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        }
        let json = serde_json::to_vec_pretty(self)?;
        fs::write(path, json).with_context(|| format!("writing {}", path.display()))
    }

    /// Moves `path` to the front, de-duplicating and capping the list.
    pub fn touch(&mut self, path: &Path) {
        self.paths.retain(|p| p != path);
        self.paths.insert(0, path.to_path_buf());
        self.paths.truncate(MAX_RECENT);
    }

    /// Drops entries whose directory no longer exists.
    pub fn prune_missing(&mut self) {
        self.paths.retain(|p| p.is_dir());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_moves_to_front_and_caps() {
        let mut recent = RecentVaults::default();
        for i in 0..12 {
            recent.touch(Path::new(&format!("/v{i}")));
        }
        recent.touch(Path::new("/v5"));
        assert_eq!(recent.paths.len(), MAX_RECENT);
        assert_eq!(recent.paths[0], Path::new("/v5"));
        assert_eq!(
            recent
                .paths
                .iter()
                .filter(|p| *p == Path::new("/v5"))
                .count(),
            1
        );
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("nested/recent.json");
        let mut recent = RecentVaults::default();
        recent.touch(dir.path());
        recent.save(&file).unwrap();
        assert_eq!(RecentVaults::load(&file), recent);
        assert_eq!(
            RecentVaults::load(&dir.path().join("missing.json")),
            RecentVaults::default()
        );
    }
}
