//! One open note: its editor, save state and reaction to changes on disk.

use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Editor, EditorState, InputEvent};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use mdedit_core::{DiskCheck, Vault, paths};

const AUTOSAVE_DELAY: Duration = Duration::from_millis(1000);

/// A change on disk that conflicts with unsaved edits.
enum External {
    Changed { text: String, hash: String },
    Deleted,
}

pub struct Doc {
    vault: Vault,
    path: String,
    editor: Entity<EditorState>,
    /// Hash of what we last read from or wrote to disk.
    disk_hash: String,
    dirty: bool,
    external: Option<External>,
    save_error: Option<String>,
    autosave: Option<Task<()>>,
    _subscription: Subscription,
}

impl Doc {
    /// `text` and `hash` come from [`Vault::read_note`].
    pub fn new(
        vault: Vault,
        path: String,
        text: String,
        hash: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("markdown")
                .line_number(false)
                .soft_wrap(true)
                .default_value(text)
        });
        let subscription =
            cx.subscribe_in(&editor, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.dirty = true;
                    this.schedule_autosave(cx);
                    cx.notify();
                }
            });
        Self {
            vault,
            path,
            editor,
            disk_hash: hash,
            dirty: false,
            external: None,
            save_error: None,
            autosave: None,
            _subscription: subscription,
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn title(&self) -> &str {
        let name = paths::file_name(&self.path);
        name.strip_suffix(".md").unwrap_or(name)
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.focus(window, cx));
    }

    /// The note was renamed or moved (by us or externally).
    pub fn set_path(&mut self, path: String, cx: &mut Context<Self>) {
        self.path = path;
        if matches!(self.external, Some(External::Deleted)) {
            self.external = None;
        }
        cx.notify();
    }

    /// Writes the editor's text to disk. Clears any pending conflict: saving
    /// means "keep mine".
    pub fn save(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        self.autosave = None;
        let text = self.editor.read(cx).value();
        let result = self.vault.write_note(&self.path, &text);
        match &result {
            Ok(hash) => {
                self.disk_hash = hash.clone();
                self.dirty = false;
                self.external = None;
                self.save_error = None;
            }
            Err(err) => self.save_error = Some(format!("{err:#}")),
        }
        cx.notify();
        result.map(|_| ())
    }

    /// Saves if there is something to save and nothing to resolve first.
    pub fn save_if_dirty(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        if self.dirty && self.external.is_none() {
            self.save(cx)
        } else {
            Ok(())
        }
    }

    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        self.autosave = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AUTOSAVE_DELAY).await;
            this.update(cx, |this, cx| {
                // Errors are shown in the banner by `save`.
                let _ = this.save_if_dirty(cx);
            })
            .ok();
        }));
    }

    /// Something happened to this note's file on disk.
    pub fn check_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.vault.check_disk(&self.path, &self.disk_hash) {
            DiskCheck::Unchanged => {
                if matches!(self.external, Some(External::Deleted)) {
                    self.external = None;
                }
            }
            DiskCheck::Changed { text, hash } if !self.dirty => self.load(text, hash, window, cx),
            DiskCheck::Changed { text, hash } => {
                self.external = Some(External::Changed { text, hash })
            }
            DiskCheck::Missing => self.external = Some(External::Deleted),
        }
        cx.notify();
    }

    fn load(&mut self, text: String, hash: String, window: &mut Window, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.set_value(text, window, cx));
        self.disk_hash = hash;
        self.dirty = false;
        self.external = None;
        self.autosave = None;
    }

    fn take_theirs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(External::Changed { text, hash }) = self.external.take() {
            self.load(text, hash, window, cx);
        }
        cx.notify();
    }

    fn keep_mine(&mut self, cx: &mut Context<Self>) {
        // Saving writes the buffer (recreating the file if it was deleted).
        let _ = self.save(cx);
    }

    fn render_banner(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let theme = cx.theme();
        let (message, can_take): (SharedString, bool) = match (&self.external, &self.save_error) {
            (Some(External::Changed { .. }), _) => (
                "This note changed on disk while you were editing it.".into(),
                true,
            ),
            (Some(External::Deleted), _) => {
                ("This note was deleted or moved on disk.".into(), false)
            }
            (None, Some(err)) => (format!("Could not save: {err}").into(), false),
            (None, None) => return None,
        };
        let keep_label = if self.external.is_some() {
            "Keep mine"
        } else {
            "Retry"
        };
        Some(
            h_flex()
                .gap_2()
                .px_3()
                .py_1p5()
                .text_sm()
                .bg(theme.warning.opacity(0.15))
                .border_b_1()
                .border_color(theme.border)
                .child(div().flex_1().child(message))
                .when(can_take, |this| {
                    this.child(
                        Button::new("take-theirs")
                            .small()
                            .label("Take theirs")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.take_theirs(window, cx)),
                            ),
                    )
                })
                .child(
                    Button::new("keep-mine")
                        .small()
                        .primary()
                        .label(keep_label)
                        .on_click(cx.listener(|this, _, _, cx| this.keep_mine(cx))),
                ),
        )
    }
}

impl Render for Doc {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex().size_full().children(self.render_banner(cx)).child(
            div()
                .flex_1()
                .min_h_0()
                .px_4()
                .py_2()
                .child(Editor::new(&self.editor).bordered(false).h_full()),
        )
    }
}
