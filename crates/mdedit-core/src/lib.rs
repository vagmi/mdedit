//! UI-independent core of mdedit: vaults, vault-relative paths, the file
//! tree, file operations, the watcher and per-vault workspace state.

pub mod fs_ops;
pub mod fuzzy;
pub mod names;
pub mod paths;
pub mod recent;
pub mod search;
pub mod settings;
pub mod tree;
pub mod vault;
pub mod watcher;
pub mod workspace_state;

pub use fs_ops::{DiskCheck, content_hash};
pub use names::NameIndex;
pub use recent::RecentVaults;
pub use settings::UserSettings;
pub use tree::Node;
pub use vault::{OpenTarget, Vault, VaultConfig, VaultError, locate};
pub use watcher::{VaultEvent, VaultWatcher};
pub use workspace_state::WorkspaceState;
