//! UI-independent core of mdedit: vaults, recent vaults and (later) the file
//! tree, watcher, buffers, index and change journal.

pub mod recent;
pub mod vault;

pub use recent::RecentVaults;
pub use vault::{Vault, VaultConfig, VaultError};
