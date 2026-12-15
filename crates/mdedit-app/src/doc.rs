//! One open note: its editor, save state and reaction to changes on disk.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::input::{
    RangeDecoration, RangeDecorationCollection, RangeDecorationStyle, TextDecoration,
    TextDecorationCollection,
};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Editor, EditorState, InputEvent};
use gpui_kit::component::text::{MarkdownExtensions, TextView};
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, h_flex, h_resizable, resizable_panel, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use mdedit_core::{DiskCheck, NameIndex, Vault, paths};
use mdedit_markdown::{
    ImageRef, LinkTarget, classify_image, classify_link, frontmatter_range, rewrite_wikilinks,
};

const AUTOSAVE_DELAY: Duration = Duration::from_millis(1000);
const PREVIEW_DELAY: Duration = Duration::from_millis(120);

/// What a tab shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Editor,
    Split,
    Preview,
}

impl ViewMode {
    pub fn next(self) -> Self {
        match self {
            Self::Split => Self::Editor,
            Self::Editor => Self::Preview,
            Self::Preview => Self::Split,
        }
    }
}

pub enum DocEvent {
    /// A link in the preview was clicked.
    OpenLink(LinkTarget),
}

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
    /// Note names for resolving wikilinks; replaced when the vault changes.
    names: Arc<NameIndex>,
    /// The note's text with wikilinks rewritten, as last rendered.
    preview: SharedString,
    preview_update: Option<Task<()>>,
    mode: ViewMode,
    /// Focus target in preview-only mode, so window actions keep working.
    preview_focus: FocusHandle,
    /// Dims the YAML frontmatter in the editor (text colour and background).
    frontmatter_text: TextDecorationCollection,
    frontmatter_fill: RangeDecorationCollection,
    _subscription: Subscription,
}

impl EventEmitter<DocEvent> for Doc {}

impl Doc {
    /// `text` and `hash` come from [`Vault::read_note`].
    pub fn new(
        vault: Vault,
        path: String,
        text: String,
        hash: String,
        names: Arc<NameIndex>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let preview = render_source(&text, &names, &path);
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
                    this.schedule_preview(cx);
                    cx.notify();
                }
            });
        let (frontmatter_text, frontmatter_fill) = editor.update(cx, |editor, cx| {
            (
                editor.create_decorations_collection(Vec::new(), cx),
                editor.create_range_decorations_collection(Vec::new(), cx),
            )
        });
        let mut this = Self {
            vault,
            path,
            editor,
            disk_hash: hash,
            dirty: false,
            external: None,
            save_error: None,
            autosave: None,
            names,
            preview,
            preview_update: None,
            mode: ViewMode::Split,
            preview_focus: cx.focus_handle(),
            frontmatter_text,
            frontmatter_fill,
            _subscription: subscription,
        };
        this.refresh_frontmatter(cx);
        this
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

    /// Focuses the editor, or the preview when the editor is hidden.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == ViewMode::Preview {
            self.preview_focus.focus(window, cx);
        } else {
            self.editor
                .update(cx, |editor, cx| editor.focus(window, cx));
        }
    }

    /// The note was renamed or moved (by us or externally).
    pub fn set_path(&mut self, path: String, cx: &mut Context<Self>) {
        self.path = path;
        if matches!(self.external, Some(External::Deleted)) {
            self.external = None;
        }
        self.refresh_preview(cx);
    }

    /// Moves the cursor to the start of 0-based `line`, showing the editor
    /// if only the preview was visible.
    pub fn go_to_line(&mut self, line: u32, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == ViewMode::Preview {
            self.mode = ViewMode::Split;
        }
        self.editor.update(cx, |editor, cx| {
            editor.set_cursor_position(gpui_kit::base::input::Position::new(line, 0), window, cx)
        });
        cx.notify();
    }

    pub fn mode(&self) -> ViewMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: ViewMode, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = mode;
        self.focus(window, cx);
        cx.notify();
    }

    /// New note names after files were added, removed or renamed.
    pub fn set_names(&mut self, names: Arc<NameIndex>, cx: &mut Context<Self>) {
        self.names = names;
        self.refresh_preview(cx);
    }

    fn schedule_preview(&mut self, cx: &mut Context<Self>) {
        self.preview_update = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PREVIEW_DELAY).await;
            this.update(cx, |this, cx| this.refresh_preview(cx)).ok();
        }));
    }

    fn refresh_preview(&mut self, cx: &mut Context<Self>) {
        self.preview_update = None;
        let text = self.editor.read(cx).value();
        self.preview = render_source(&text, &self.names, &self.path);
        self.refresh_frontmatter(cx);
        cx.notify();
    }

    /// Re-marks the frontmatter in the editor. Decorations follow edits by
    /// themselves; this picks up a block that was added, removed or resized.
    fn refresh_frontmatter(&mut self, cx: &mut Context<Self>) {
        let range = frontmatter_range(&self.editor.read(cx).value());
        let theme = cx.theme();
        let (muted, fill) = (theme.muted_foreground, theme.muted.opacity(0.6));
        match range {
            Some(range) => {
                let text = TextDecoration::new(
                    range.clone(),
                    HighlightStyle {
                        color: Some(muted),
                        ..Default::default()
                    },
                );
                let fill = RangeDecoration::new(range)
                    .with_style(RangeDecorationStyle::Fill)
                    .with_color(fill);
                self.frontmatter_text.set(vec![text], cx);
                self.frontmatter_fill.set(vec![fill], cx);
            }
            None => {
                self.frontmatter_text.clear(cx);
                self.frontmatter_fill.clear(cx);
            }
        }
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
        // Re-render the preview and re-mark the frontmatter for the new text.
        self.refresh_preview(cx);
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

impl Doc {
    fn render_editor(&self) -> impl IntoElement {
        div()
            .size_full()
            .px_4()
            .py_2()
            .child(Editor::new(&self.editor).bordered(false).h_full())
    }

    fn render_preview(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let root: PathBuf = self.vault.root().to_path_buf();
        let remote_images = self.vault.config().preview.remote_images;
        let image_note = self.path.clone();
        let link_note = self.path.clone();
        let this = cx.entity().downgrade();

        let view = TextView::markdown(("preview", cx.entity_id()), self.preview.clone())
            // YAML frontmatter as a key/value table. A fixed parser revision
            // lets the view keep its parsed document between frames.
            .markdown_extensions(
                MarkdownExtensions::default()
                    .frontmatter()
                    .plugin(crate::properties::PropertiesPlugin)
                    .parser_revision(1),
            )
            .selectable(true)
            .scrollable(true)
            .image_source(move |uri| {
                let blocked = || ImageSource::from(PathBuf::new());
                match classify_image(uri.as_ref(), &image_note) {
                    ImageRef::Vault(rel) => paths::to_abs(&root, &rel)
                        .map(ImageSource::from)
                        .unwrap_or_else(|_| blocked()),
                    ImageRef::Remote(_) if remote_images => ImageSource::from(uri.clone()),
                    ImageRef::Remote(_) | ImageRef::Data | ImageRef::Invalid => blocked(),
                }
            })
            .on_link_click(move |url, _, _, cx| {
                if let Some(target) = classify_link(url, &link_note) {
                    this.update(cx, |_, cx| cx.emit(DocEvent::OpenLink(target)))
                        .ok();
                }
            });

        div()
            .id(("preview-pane", cx.entity_id()))
            .track_focus(&self.preview_focus)
            .size_full()
            .px_6()
            .py_4()
            .bg(cx.theme().background)
            .child(view)
    }
}

impl Render for Doc {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.mode {
            ViewMode::Editor => self.render_editor().into_any_element(),
            ViewMode::Preview => self.render_preview(cx).into_any_element(),
            ViewMode::Split => h_resizable(("doc-split", cx.entity_id()))
                .child(resizable_panel().child(self.render_editor()))
                .child(
                    resizable_panel().child(
                        div()
                            .size_full()
                            .border_l_1()
                            .border_color(cx.theme().border)
                            .child(self.render_preview(cx)),
                    ),
                )
                .into_any_element(),
        };
        v_flex()
            .size_full()
            .children(self.render_banner(cx))
            .child(div().flex_1().min_h_0().child(body))
    }
}

/// The note's source as the preview renders it.
fn render_source(text: &str, names: &NameIndex, path: &str) -> SharedString {
    rewrite_wikilinks(text, |target| names.resolve(target, path)).into()
}
