//! The view of an open vault. In M0 it only shows where the vault is; the
//! file tree, tabs, editor and preview arrive in M1 and M2.

use gpui_kit::component::{ActiveTheme as _, IconName, StyledExt as _, v_flex};
use gpui_kit::*;
use mdedit_core::Vault;

pub struct Workspace {
    vault: Vault,
}

impl Workspace {
    pub fn new(vault: Vault) -> Self {
        Self { vault }
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .child(IconName::BookOpen)
            .child(div().text_lg().font_semibold().child(self.vault.name()))
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(self.vault.root().display().to_string()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("vault id {}", self.vault.id())),
            )
    }
}
