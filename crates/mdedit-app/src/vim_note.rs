//! Vim mode in the app: the setting (per user, off by default), and the
//! mode line under a note's editor. The keys themselves reach the engine
//! through `Doc::on_vim_key`, which runs before the editor sees them.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::input::EditorState;
use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use mdedit_core::UserSettings;

use crate::vim::{ModeKind, NoteVim};

/// Whether notes are edited with Vim keys. `generation` changes on every
/// toggle, so each note starts afresh when Vim mode comes back on.
#[derive(Debug, Clone, Copy, Default)]
pub struct VimSetting {
    pub enabled: bool,
    pub generation: u64,
}

impl Global for VimSetting {}

/// Reads the setting saved by the last session.
pub fn init(cx: &mut App) {
    let settings = UserSettings::default_path()
        .as_deref()
        .map(UserSettings::load)
        .unwrap_or_default();
    cx.set_global(VimSetting {
        enabled: settings.vim_mode,
        generation: 0,
    });
}

pub fn enabled(cx: &App) -> bool {
    cx.try_global::<VimSetting>().is_some_and(|s| s.enabled)
}

/// Turns Vim mode on or off, in every window, and keeps the choice.
pub fn toggle(cx: &mut App) {
    let setting = cx.default_global::<VimSetting>();
    setting.enabled = !setting.enabled;
    setting.generation += 1;
    let enabled = setting.enabled;
    if let Some(path) = UserSettings::default_path() {
        // another window may have saved other settings since
        let mut settings = UserSettings::load(&path);
        settings.vim_mode = enabled;
        if let Err(err) = settings.save(&path) {
            eprintln!("mdedit: could not save settings: {err:#}");
        }
    }
    cx.refresh_windows();
}

/// The first and last line on screen.
pub fn viewport(editor: &EditorState) -> (usize, usize) {
    let map = editor.display_map();
    match editor.visible_row_range() {
        Some(rows) if !rows.is_empty() => (
            map.display_row_to_buffer_line(rows.start),
            map.display_row_to_buffer_line(rows.end - 1),
        ),
        _ => (0, 0),
    }
}

/// The strip under a note's editor while Vim mode is on: the mode, the
/// command being typed or the last message, and where the cursor is.
pub struct ModeLine {
    editor: Entity<EditorState>,
    vim: Rc<RefCell<NoteVim>>,
    _observe: Subscription,
}

impl ModeLine {
    pub fn new(
        editor: Entity<EditorState>,
        vim: Rc<RefCell<NoteVim>>,
        cx: &mut Context<Self>,
    ) -> Self {
        // the cursor moves with clicks too, not only with Vim keys
        let observe = cx.observe(&editor, |_, _, cx| cx.notify());
        Self {
            editor,
            vim,
            _observe: observe,
        }
    }
}

impl Render for ModeLine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let vim = self.vim.borrow();
        let (badge_bg, badge_fg) = match vim.mode() {
            ModeKind::Normal => (theme.primary, theme.primary_foreground),
            ModeKind::Insert => (theme.success, theme.success_foreground),
            ModeKind::Visual => (theme.warning, theme.warning_foreground),
            ModeKind::Command => (theme.info, theme.info_foreground),
        };
        let editor = self.editor.read(cx);
        let position = editor.cursor_position();
        let lines = editor.display_map().buffer_line_count();
        // what the middle shows: the command line wins, then a message
        let (middle, is_command): (SharedString, bool) = match (vim.command_line(), vim.message())
        {
            (Some(line), _) => (line.into(), true),
            (None, Some(message)) => (message.to_string().into(), false),
            (None, None) => (SharedString::default(), false),
        };
        let pending = vim.pending();

        h_flex()
            .id("vim-mode-line")
            .flex_none()
            .h(px(24.))
            .px_2()
            .gap_3()
            .items_center()
            .text_xs()
            .font_family("monospace")
            .bg(theme.status_bar)
            .border_t_1()
            .border_color(theme.status_bar_border)
            .text_color(theme.muted_foreground)
            .child(
                div()
                    .px_1p5()
                    .rounded_sm()
                    .bg(badge_bg)
                    .text_color(badge_fg)
                    .font_weight(FontWeight::BOLD)
                    .child(vim.mode_label()),
            )
            .when_some(vim.recording(), |this, reg| {
                this.child(
                    div()
                        .text_color(theme.danger)
                        .child(format!("recording @{reg}")),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .when(is_command, |this| this.text_color(theme.foreground))
                    .child(middle),
            )
            .when(!pending.is_empty(), |this| {
                this.child(div().text_color(theme.foreground).child(pending))
            })
            .child(format!(
                "Ln {}, Col {}",
                position.line + 1,
                position.character + 1
            ))
            .child(format!("{lines} lines"))
    }
}
