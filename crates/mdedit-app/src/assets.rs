//! App assets: gpui-kit's default icons, the few Lucide icons mdedit adds, and
//! the board's icons (`board/…`).

use std::borrow::Cow;

use gpui_kit::{AssetSource, SharedString};

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [Code, Columns2, Eye, Folder, Hash, Link, Search]
);

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = board_editor::view::assets::Icons.load(path)? {
            return Ok(Some(bytes));
        }
        match ExtraIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        let mut all = gpui_kit::assets::Assets.list(path)?;
        all.extend(ExtraIcons.list(path)?);
        all.extend(board_editor::view::assets::Icons.list(path)?);
        all.sort();
        all.dedup();
        Ok(all)
    }
}
