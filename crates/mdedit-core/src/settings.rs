//! The user's own settings, kept per user (not per vault) next to the
//! recent-vaults list.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserSettings {
    /// Notes are edited with Vim keys (off by default).
    pub vim_mode: bool,
}

impl UserSettings {
    /// `<config dir>/mdedit/settings.json`, e.g.
    /// `~/Library/Application Support/mdedit/settings.json` on macOS.
    pub fn default_path() -> Option<PathBuf> {
        dirs::config_dir().map(|dir| dir.join("mdedit").join("settings.json"))
    }

    /// Loads the settings, treating a missing or unreadable file as the
    /// defaults.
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("settings.json");
        assert_eq!(UserSettings::load(&path), UserSettings::default());
        let settings = UserSettings { vim_mode: true };
        settings.save(&path).unwrap();
        assert_eq!(UserSettings::load(&path), settings);
        // unknown and missing keys don't break loading
        fs::write(&path, r#"{"other": 1}"#).unwrap();
        assert_eq!(UserSettings::load(&path), UserSettings::default());
    }
}
