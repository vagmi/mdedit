//! Top-level window view: the welcome screen until a vault is open, then the
//! vault workspace.

use std::path::{Path, PathBuf};

use gpui_kit::component::theme::Theme;
use gpui_kit::component::{ActiveTheme as _, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use mdedit_core::{RecentVaults, Vault};

use crate::welcome::Welcome;
use crate::workspace::Workspace;
use crate::{CloseVault, OpenFolder};

enum Screen {
    Welcome(Entity<Welcome>),
    Vault(Entity<Workspace>),
}

pub struct MdeditApp {
    screen: Screen,
    recent: RecentVaults,
    recent_path: Option<PathBuf>,
    error: Option<SharedString>,
    _appearance: Subscription,
}

impl MdeditApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Theme::sync_system_appearance(Some(window), cx);
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            Theme::sync_system_appearance(Some(window), cx);
        });

        let recent_path = RecentVaults::default_path();
        let mut recent = recent_path
            .as_deref()
            .map(RecentVaults::load)
            .unwrap_or_default();
        recent.prune_missing();

        let mut this = Self {
            screen: Screen::Welcome(cx.new(|_| Welcome::new(Vec::new()))),
            recent,
            recent_path,
            error: None,
            _appearance: appearance,
        };
        this.show_welcome(window, cx);
        this
    }

    fn show_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity().downgrade();
        let recent = self.recent.paths.clone();
        self.screen = Screen::Welcome(cx.new(|_| {
            Welcome::new(recent).on_open(move |path, window, cx| {
                let path = path.map(Path::to_path_buf);
                app.update(cx, |app, cx| match path {
                    Some(path) => app.open_vault(&path, window, cx),
                    None => app.prompt_open(window, cx),
                })
                .ok();
            })
        }));
        window.set_window_title("mdedit");
        cx.notify();
    }

    /// Shows the system folder picker and opens the chosen directory.
    pub fn prompt_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open Vault".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = match paths.await {
                Ok(Ok(Some(mut paths))) => paths.pop(),
                Ok(Ok(None)) | Err(_) => None,
                Ok(Err(err)) => {
                    this.update(cx, |this, cx| {
                        this.error =
                            Some(format!("Could not open the folder picker: {err}").into());
                        cx.notify();
                    })?;
                    None
                }
            };
            if let Some(path) = picked {
                this.update_in(cx, |this, window, cx| this.open_vault(&path, window, cx))?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    }

    pub fn open_vault(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        match Vault::open(path) {
            Ok(vault) => {
                self.error = None;
                self.recent.touch(vault.root());
                if let Some(file) = &self.recent_path
                    && let Err(err) = self.recent.save(file)
                {
                    eprintln!("mdedit: could not save recent vaults: {err:#}");
                }
                window.set_window_title(&vault.name());
                self.leave_vault(cx);
                self.screen = Screen::Vault(cx.new(|cx| Workspace::new(vault, window, cx)));
            }
            Err(err) => self.error = Some(err.to_string().into()),
        }
        cx.notify();
    }

    fn close_vault(&mut self, _: &CloseVault, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.screen, Screen::Vault(_)) {
            self.leave_vault(cx);
            self.show_welcome(window, cx);
        }
    }

    /// Saves unsaved notes of the open vault before it is replaced.
    fn leave_vault(&mut self, cx: &mut Context<Self>) {
        if let Screen::Vault(ws) = &self.screen {
            ws.update(cx, |ws, cx| ws.save_all(cx));
        }
    }

    fn open_folder(&mut self, _: &OpenFolder, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_open(window, cx);
    }

    fn title(&self, cx: &App) -> SharedString {
        match &self.screen {
            Screen::Welcome(_) => "mdedit".into(),
            Screen::Vault(ws) => ws.read(cx).vault().name().into(),
        }
    }
}

impl Render for MdeditApp {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body: AnyView = match &self.screen {
            Screen::Welcome(view) => view.clone().into(),
            Screen::Vault(view) => view.clone().into(),
        };

        v_flex()
            .id("mdedit")
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(Self::open_folder))
            .on_action(cx.listener(Self::close_vault))
            .child(
                TitleBar::new().child(
                    h_flex()
                        .flex_1()
                        .justify_center()
                        .text_sm()
                        .child(self.title(cx)),
                ),
            )
            .when_some(self.error.clone(), |this, error| {
                this.child(
                    div()
                        .px_4()
                        .py_2()
                        .text_sm()
                        .bg(cx.theme().danger.opacity(0.12))
                        .text_color(cx.theme().danger)
                        .child(error),
                )
            })
            .child(div().flex_1().min_h_0().child(body))
    }
}
