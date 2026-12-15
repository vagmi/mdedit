//! Shown when no vault is open: recent vaults and an "Open folder…" button.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, IconName, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// `None` means "ask with the folder picker".
type OnOpen = Rc<dyn Fn(Option<&Path>, &mut Window, &mut App)>;

pub struct Welcome {
    recent: Vec<PathBuf>,
    on_open: Option<OnOpen>,
}

impl Welcome {
    pub fn new(recent: Vec<PathBuf>) -> Self {
        Self {
            recent,
            on_open: None,
        }
    }

    pub fn on_open(mut self, f: impl Fn(Option<&Path>, &mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(f));
        self
    }
}

impl Render for Welcome {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let open = self.on_open.clone();

        let recent = self.recent.iter().enumerate().map(|(ix, path)| {
            let on_open = self.on_open.clone();
            let target = path.clone();
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            let parent = path
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default();

            h_flex()
                .id(("recent", ix))
                .w_full()
                .gap_3()
                .px_3()
                .py_2()
                .rounded(theme.radius)
                .cursor_pointer()
                .hover(|s| s.bg(theme.accent))
                .on_click(move |_, window, cx| {
                    if let Some(f) = &on_open {
                        f(Some(&target), window, cx);
                    }
                })
                .child(IconName::Folder)
                .child(
                    v_flex().min_w_0().child(div().text_sm().child(name)).child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .truncate()
                            .child(parent),
                    ),
                )
        });

        v_flex().size_full().items_center().justify_center().child(
            v_flex()
                .w(px(420.))
                .gap_6()
                .child(
                    v_flex()
                        .gap_1()
                        .child(div().text_2xl().font_semibold().child("mdedit"))
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child("Open any folder of markdown notes as a vault."),
                        ),
                )
                .child(
                    Button::new("open-folder")
                        .primary()
                        .icon(IconName::FolderOpen)
                        .label("Open folder…")
                        .on_click(move |_, window, cx| {
                            if let Some(f) = &open {
                                f(None, window, cx);
                            }
                        }),
                )
                .when(!self.recent.is_empty(), |this| {
                    this.child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child("Recent vaults"),
                            )
                            .children(recent),
                    )
                }),
        )
    }
}
