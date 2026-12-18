//! Per-vault UI state (`.mdedit/workspace.json`): open tabs and the active
//! one, the tree's open folders, and whether the sidebar is hidden.

use std::fs;

use serde::{Deserialize, Serialize};

use crate::Vault;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceState {
    pub open: Vec<String>,
    pub active: Option<String>,
    #[serde(default)]
    pub expanded: Vec<String>,
    /// The sidebar is hidden (⌘B).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sidebar_hidden: bool,
}

impl WorkspaceState {
    pub fn load(vault: &Vault) -> Self {
        fs::read(vault.meta_dir().join("workspace.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, vault: &Vault) -> anyhow::Result<()> {
        fs::write(
            vault.meta_dir().join("workspace.json"),
            serde_json::to_vec_pretty(self)?,
        )?;
        Ok(())
    }
}
