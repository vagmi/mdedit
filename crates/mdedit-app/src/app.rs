//! Top-level window view: the welcome screen until a vault is open, then the
//! vault workspace. Each window holds one vault; `AppWindows` knows them,
//! so opening a vault that's already open brings its window forward instead
//! of opening it twice. `open_paths` is where `mdedit <path>` and the
//! system's "open this folder / file" requests arrive.

use std::path::{Path, PathBuf};

use gpui_kit::component::theme::Theme;
use gpui_kit::component::{ActiveTheme as _, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use mdedit_core::{RecentVaults, Vault};

use crate::palette::Palette;
use crate::welcome::Welcome;
use crate::workspace::Workspace;
use crate::{CloseVault, InstallCommand, NewWindow, OpenFolder, OpenFolderInNewWindow, SwitchVault, UninstallCommand};

/// Open the vault at `path`, here (switching away from this window's vault)
/// or in a new window. A vault open in another window is brought forward.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = mdedit, no_json)]
pub struct OpenVault {
    pub path: PathBuf,
    pub new_window: bool,
}

/// The app's windows and their views.
#[derive(Default)]
struct AppWindows(Vec<(AnyWindowHandle, WeakEntity<MdeditApp>)>);

impl Global for AppWindows {}

/// Forgets the windows that have closed.
pub fn forget_closed_windows(cx: &mut App) {
    let live = cx.windows();
    if let Some(w) = cx.try_global::<AppWindows>().map(|w| w.0.clone()) {
        let kept = w.into_iter().filter(|(h, e)| live.contains(h) && e.upgrade().is_some()).collect();
        cx.set_global(AppWindows(kept));
    }
}

/// The open windows and their views.
fn app_windows(cx: &App) -> Vec<(AnyWindowHandle, Entity<MdeditApp>)> {
    let live = cx.windows();
    cx.try_global::<AppWindows>()
        .map(|w| w.0.iter().filter(|(h, _)| live.contains(h)).filter_map(|(h, e)| Some((*h, e.upgrade()?))).collect())
        .unwrap_or_default()
}

/// The window, other than `except`, that has the vault at `path` open.
fn window_with(path: &Path, except: Option<AnyWindowHandle>, cx: &App) -> Option<AnyWindowHandle> {
    vault_window(path, except, cx).map(|(w, _)| w)
}

fn vault_window(path: &Path, except: Option<AnyWindowHandle>, cx: &App) -> Option<(AnyWindowHandle, Entity<MdeditApp>)> {
    let root = std::fs::canonicalize(path).ok()?;
    app_windows(cx).into_iter().find(|(w, app)| Some(*w) != except && app.read(cx).vault_root(cx).as_deref() == Some(root.as_path()))
}

fn bring_forward(w: AnyWindowHandle, cx: &mut App) {
    w.update(cx, |_, window, _| window.activate_window()).ok();
}

/// Opens each of `paths` as `mdedit_core::locate` finds it: in the window
/// that has its vault open, else in a window still on the welcome screen,
/// else in a new window; a file opens in a tab.
pub fn open_paths(paths: Vec<PathBuf>, cx: &mut App) {
    for path in paths {
        match mdedit_core::locate(&path) {
            Ok(t) => open_target(t, cx),
            Err(err) => eprintln!("mdedit: can't open {}: {err}", path.display()),
        }
    }
}

fn open_target(t: mdedit_core::OpenTarget, cx: &mut App) {
    let welcome = || app_windows(cx).into_iter().find(|(_, app)| app.read(cx).vault_root(cx).is_none());
    if let Some((w, app)) = vault_window(&t.root, None, cx).or_else(welcome) {
        w.update(cx, |_, window, cx| {
            window.activate_window();
            app.update(cx, |app, cx| {
                app.open_vault(&t.root, window, cx);
                if let Some(file) = &t.file {
                    app.open_file(file, window, cx);
                }
            });
        })
        .ok();
        return;
    }
    new_window(Some(t), cx);
}

/// The `file://` URLs the system asks the app to open, as paths.
pub fn paths_of_urls(urls: &[String]) -> Vec<PathBuf> {
    urls.iter()
        .filter_map(|u| u.strip_prefix("file://"))
        .map(|p| PathBuf::from(percent_encoding::percent_decode_str(p.strip_prefix("localhost").unwrap_or(p)).decode_utf8_lossy().into_owned()))
        .collect()
}


/// The recent vaults as saved (another window may have changed them),
/// those gone from disk left out.
pub fn recent_vaults() -> Vec<PathBuf> {
    let mut recent = RecentVaults::default_path().as_deref().map(RecentVaults::load).unwrap_or_default();
    recent.prune_missing();
    recent.paths
}

/// A new window, on the vault at `path` (brought forward if it's open
/// already) or on the welcome screen.
pub fn open_window(path: Option<PathBuf>, cx: &mut App) {
    match path {
        Some(p) => match vault_window(&p, None, cx) {
            Some((w, _)) => bring_forward(w, cx),
            None => new_window(Some(mdedit_core::OpenTarget { root: p, file: None }), cx),
        },
        None => new_window(None, cx),
    }
}

fn new_window(target: Option<mdedit_core::OpenTarget>, cx: &mut App) {
    // each new window a little below and right of the last
    let offset = px(28.) * (cx.windows().len() as f32);
    let mut bounds = Bounds::centered(None, size(px(1200.), px(800.)), cx);
    bounds.origin += point(offset, offset);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(640.), px(420.))),
        ..TitleBar::window_options()
    };
    gpui_kit::open_window(options, cx, move |window, cx| {
        let app = cx.new(|cx| {
            let mut app = MdeditApp::new(window, cx);
            if let Some(t) = &target {
                app.open_vault(&t.root, window, cx);
                if let Some(file) = &t.file {
                    app.open_file(file, window, cx);
                }
            }
            app
        });
        cx.default_global::<AppWindows>().0.push((window.window_handle(), app.downgrade()));
        app
    })
    .detach_and_log_err(cx);
}

enum Screen {
    Welcome(Entity<Welcome>),
    Vault(Entity<Workspace>),
}

pub struct MdeditApp {
    screen: Screen,
    recent: RecentVaults,
    recent_path: Option<PathBuf>,
    error: Option<SharedString>,
    /// This window.
    handle: AnyWindowHandle,
    /// Holds the keys on the welcome screen, so the menus' and shortcuts'
    /// actions reach this view's handlers.
    focus: FocusHandle,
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
            handle: window.window_handle(),
            focus: cx.focus_handle(),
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
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Shows the system folder picker and opens the chosen directory.
    pub fn prompt_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_open_in(false, window, cx);
    }

    /// Shows the folder picker; the folder opens here or in a new window.
    fn prompt_open_in(&mut self, new_window: bool, window: &mut Window, cx: &mut Context<Self>) {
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
                this.update_in(cx, |this, window, cx| {
                    if new_window {
                        open_window(Some(path), cx);
                    } else {
                        this.open_vault(&path, window, cx);
                    }
                })?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    }

    pub fn open_vault(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(w) = window_with(path, Some(self.handle), cx) {
            bring_forward(w, cx);
            return;
        }
        if let Screen::Vault(ws) = &self.screen
            && std::fs::canonicalize(path).is_ok_and(|p| p == ws.read(cx).vault().root())
        {
            return;
        }
        match Vault::open(path) {
            Ok(vault) => {
                self.error = None;
                // another window may have touched the list since this one loaded it
                if let Some(file) = &self.recent_path {
                    self.recent = RecentVaults::load(file);
                }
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

    /// This window's vault, if one is open.
    pub fn vault_root(&self, cx: &App) -> Option<PathBuf> {
        match &self.screen {
            Screen::Vault(ws) => Some(ws.read(cx).vault().root().to_path_buf()),
            Screen::Welcome(_) => None,
        }
    }

    /// Opens `file` (vault-relative) in a tab of this window's vault.
    pub fn open_file(&mut self, file: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Screen::Vault(ws) = &self.screen {
            ws.update(cx, |ws, cx| ws.open_path(file, window, cx));
        }
    }

    fn on_open_vault(&mut self, a: &OpenVault, window: &mut Window, cx: &mut Context<Self>) {
        if a.new_window {
            open_window(Some(a.path.clone()), cx);
        } else {
            self.open_vault(&a.path, window, cx);
        }
    }

    fn new_window(&mut self, _: &NewWindow, _: &mut Window, cx: &mut Context<Self>) {
        open_window(None, cx);
    }

    fn open_folder_in_new_window(&mut self, _: &OpenFolderInNewWindow, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_open_in(true, window, cx);
    }

    /// "Install Command Line Tool…": links `mdedit` into /usr/local/bin
    /// (`cli`), off the main thread (the admin prompt waits for the user).
    fn install_command(&mut self, _: &InstallCommand, window: &mut Window, cx: &mut Context<Self>) {
        let Some(script) = crate::cli::script_in_bundle() else {
            notify(Err(anyhow::anyhow!("The command can only be installed from mdedit.app (this build isn't bundled).")), window, cx);
            return;
        };
        self.run_cli(move || crate::cli::install(&script), window, cx);
    }

    fn uninstall_command(&mut self, _: &UninstallCommand, window: &mut Window, cx: &mut Context<Self>) {
        self.run_cli(crate::cli::uninstall, window, cx);
    }

    fn run_cli(&mut self, job: impl FnOnce() -> anyhow::Result<String> + Send + 'static, window: &mut Window, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async move { job() });
        cx.spawn_in(window, async move |_, cx| {
            let result = task.await;
            cx.update(|window, cx| notify(result, window, cx)).ok();
        })
        .detach();
    }

    /// The vault picker (⌥⌘O): the recent vaults but this one, then the
    /// folder pickers. A vault open in another window shows as such.
    fn switch_vault(&mut self, _: &SwitchVault, window: &mut Window, cx: &mut Context<Self>) {
        let current = match &self.screen {
            Screen::Vault(ws) => Some(ws.read(cx).vault().root().to_path_buf()),
            Screen::Welcome(_) => None,
        };
        let mut commands: Vec<(SharedString, Box<dyn Action>)> = Vec::new();
        for path in recent_vaults() {
            if Some(&path) == current.as_ref() {
                continue;
            }
            let elsewhere = window_with(&path, Some(self.handle), cx).is_some();
            let label = format!("{}{}  —  {}", vault_name(&path), if elsewhere { " (open)" } else { "" }, home_relative(&path));
            commands.push((label.into(), Box::new(OpenVault { path, new_window: false })));
        }
        commands.push(("Open folder…".into(), Box::new(OpenFolder)));
        commands.push(("Open folder in new window…".into(), Box::new(OpenFolderInNewWindow)));
        commands.push(("New window".into(), Box::new(NewWindow)));
        // run here, not dispatched: with the palette shut nothing in this
        // view may have the focus, and a dispatch would miss its handlers
        let app = cx.entity().downgrade();
        Palette::open(commands, window, cx, move |action, window, cx| {
            app.update(cx, |app, cx| app.run_vault_command(action.as_ref(), window, cx)).ok();
        });
    }

    fn run_vault_command(&mut self, action: &dyn Action, window: &mut Window, cx: &mut Context<Self>) {
        let any = action.as_any();
        if let Some(a) = any.downcast_ref::<OpenVault>() {
            self.on_open_vault(a, window, cx);
        } else if any.is::<OpenFolder>() {
            self.prompt_open(window, cx);
        } else if any.is::<OpenFolderInNewWindow>() {
            self.prompt_open_in(true, window, cx);
        } else if any.is::<NewWindow>() {
            open_window(None, cx);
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
            .track_focus(&self.focus)
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(Self::open_folder))
            .on_action(cx.listener(Self::close_vault))
            .on_action(cx.listener(Self::on_open_vault))
            .on_action(cx.listener(Self::new_window))
            .on_action(cx.listener(Self::open_folder_in_new_window))
            .on_action(cx.listener(Self::switch_vault))
            .on_action(cx.listener(Self::install_command))
            .on_action(cx.listener(Self::uninstall_command))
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

/// What a command did, as a notification.
fn notify(result: anyhow::Result<String>, window: &mut Window, cx: &mut App) {
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::component::notification::Notification;
    match result {
        Ok(msg) => window.push_notification(Notification::success(msg), cx),
        Err(err) => window.push_notification(Notification::error(format!("{err:#}")), cx),
    }
}

/// A vault's name: its folder's.
pub fn vault_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// `path` with the home folder written `~`.
pub fn home_relative(path: &Path) -> String {
    match std::env::var_os("HOME").map(PathBuf::from) {
        Some(home) if path.starts_with(&home) => format!("~/{}", path.strip_prefix(&home).unwrap_or(path).display()),
        _ => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{home_relative, vault_name};
    use std::path::{Path, PathBuf};

    #[test]
    fn names_and_home_paths() {
        assert_eq!(vault_name(Path::new("/a/b/notes")), "notes");
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            assert_eq!(home_relative(&home.join("work/vault")), "~/work/vault");
        }
        assert_eq!(home_relative(Path::new("/elsewhere/v")), "/elsewhere/v");
    }
}
