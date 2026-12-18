//! One open file in a tab: a note (its editor and preview) or an Excalidraw
//! board (`board_editor::view::BoardView`), with the save state and the
//! reaction to changes on disk they share.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use board_editor::view::{BoardEvent, BoardView};
use board_model::file::BoardFile;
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
use std::cell::RefCell;
use std::rc::Rc;

use crate::vim::{NoteVim, Snapshot};
use crate::vim_note::{ModeLine, VimSetting};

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
    /// Vim's `:q`: close this tab.
    Close,
}

/// A change on disk that conflicts with unsaved edits.
enum External {
    Changed { text: String, hash: String },
    Deleted,
}

/// Whether a path opens as a board.
pub fn is_board(path: &str) -> bool {
    path.to_lowercase().ends_with(".excalidraw")
}

/// Whether a path opens as a picture.
pub fn is_picture(path: &str) -> bool {
    crate::attachments::is_image(std::path::Path::new(path))
}

/// Whether a path opens in a tab (else with the system's app).
pub fn opens_in_tab(path: &str) -> bool {
    is_picture(path) || path.to_lowercase().ends_with(".md") || is_board(path)
}

thread_local! {
    /// The board fonts, shared by every board (shaping and width caches).
    static BOARD_FONTS: Rc<board_editor::fonts::FontStack> = Rc::new(board_editor::fonts::FontStack::new());
}

/// What a tab holds.
enum Body {
    Note(Note),
    Board {
        view: Entity<BoardView>,
        _subscription: Subscription,
    },
    /// A picture, shown as it is (never written).
    Picture {
        image: Option<Arc<Image>>,
        focus: FocusHandle,
    },
}

pub struct Doc {
    vault: Vault,
    path: String,
    body: Body,
    /// Hash of what we last read from or wrote to disk.
    disk_hash: String,
    dirty: bool,
    external: Option<External>,
    save_error: Option<String>,
    autosave: Option<Task<()>>,
    /// Note names for resolving wikilinks; replaced when the vault changes.
    names: Arc<NameIndex>,
    /// Pictures of the boards a note embeds.
    pictures: Arc<crate::board_pictures::BoardPictures>,
}

/// A note's editor and preview.
struct Note {
    editor: Entity<EditorState>,
    /// The note's text with wikilinks rewritten, as last rendered.
    preview: SharedString,
    preview_update: Option<Task<()>>,
    mode: ViewMode,
    /// Focus target in preview-only mode, so window actions keep working.
    preview_focus: FocusHandle,
    /// Dims the YAML frontmatter in the editor (text colour and background).
    frontmatter_text: TextDecorationCollection,
    frontmatter_fill: RangeDecorationCollection,
    /// Vim mode: the engine, the strip under the editor, and the marks of
    /// the last search's matches.
    vim: Rc<RefCell<NoteVim>>,
    /// The [`VimSetting::generation`] `vim` last ran under.
    vim_generation: u64,
    mode_line: Entity<ModeLine>,
    search_marks: RangeDecorationCollection,
    /// The block cursor: a fill in the caret's colour over the character
    /// under the cursor (the thin caret blinks unseen inside it), and that
    /// character in the background's colour.
    cursor_fill: RangeDecorationCollection,
    cursor_text: TextDecorationCollection,
    /// The block as last drawn, and whether the editor had the focus.
    cursor_shown: Option<(Range<usize>, bool)>,
    _subscription: Subscription,
    /// Keys reach Vim before the editor sees them.
    _vim_keys: Subscription,
    /// The block follows the caret, the focus and the setting.
    _vim_cursor: [Subscription; 2],
}

impl EventEmitter<DocEvent> for Doc {}

impl Doc {
    /// `text` and `hash` come from [`Vault::read_note`].
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        vault: Vault,
        path: String,
        text: String,
        hash: String,
        names: Arc<NameIndex>,
        pictures: Arc<crate::board_pictures::BoardPictures>,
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
            cx.subscribe_in(&editor, window, |this, _, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::Change => {
                        this.dirty = true;
                        this.schedule_autosave(cx);
                        this.schedule_preview(cx);
                        cx.notify();
                    }
                    InputEvent::Focus | InputEvent::Blur => this.refresh_vim_cursor(window, cx),
                    InputEvent::PressEnter { .. } => {}
                }
            });
        let (frontmatter_text, frontmatter_fill, search_marks, cursor_fill, cursor_text) =
            editor.update(cx, |editor, cx| {
                (
                    editor.create_decorations_collection(Vec::new(), cx),
                    editor.create_range_decorations_collection(Vec::new(), cx),
                    editor.create_range_decorations_collection(Vec::new(), cx),
                    editor.create_range_decorations_collection(Vec::new(), cx),
                    editor.create_decorations_collection(Vec::new(), cx),
                )
            });
        let vim_cursor = [
            cx.observe_in(&editor, window, |this, _, window, cx| {
                this.refresh_vim_cursor(window, cx)
            }),
            cx.observe_global_in::<VimSetting>(window, |this, window, cx| {
                this.refresh_vim_cursor(window, cx)
            }),
        ];
        let vim = Rc::new(RefCell::new(NoteVim::new()));
        let mode_line = cx.new(|cx| ModeLine::new(editor.clone(), vim.clone(), cx));
        let doc = cx.entity().downgrade();
        let vim_keys = cx.intercept_keystrokes(move |event, window, cx| {
            doc.update(cx, |doc, cx| doc.on_vim_key(event, window, cx)).ok();
        });
        let note = Note {
            editor,
            preview,
            preview_update: None,
            mode: ViewMode::Split,
            preview_focus: cx.focus_handle(),
            frontmatter_text,
            frontmatter_fill,
            vim,
            vim_generation: 0,
            mode_line,
            search_marks,
            cursor_fill,
            cursor_text,
            cursor_shown: None,
            _subscription: subscription,
            _vim_keys: vim_keys,
            _vim_cursor: vim_cursor,
        };
        let mut this = Self {
            vault,
            path,
            body: Body::Note(note),
            disk_hash: hash,
            dirty: false,
            external: None,
            save_error: None,
            autosave: None,
            names,
            pictures,
        };
        this.refresh_frontmatter(cx);
        this.refresh_vim_cursor(window, cx);
        this
    }

    /// A board tab over the `.excalidraw` file as read.
    pub fn new_board(
        vault: Vault,
        path: String,
        file: BoardFile,
        hash: String,
        names: Arc<NameIndex>,
        pictures: Arc<crate::board_pictures::BoardPictures>,
        cx: &mut Context<Self>,
    ) -> Self {
        let fonts = BOARD_FONTS.with(Rc::clone);
        let dark = cx.theme().is_dark();
        let view = cx.new(|cx| {
            let mut v = BoardView::new(file, fonts, Rc::new(board_editor::NoHost), cx);
            v.set_dark(dark, cx);
            v
        });
        let subscription = cx.subscribe(&view, |this, _, event: &BoardEvent, cx| match event {
            BoardEvent::Changed => {
                this.dirty = true;
                this.schedule_autosave(cx);
                cx.notify();
            }
            BoardEvent::OpenLink(url) => cx.open_url(url),
            BoardEvent::Exit | BoardEvent::Request(_) => {}
        });
        Self {
            vault,
            path,
            body: Body::Board {
                view,
                _subscription: subscription,
            },
            disk_hash: hash,
            dirty: false,
            external: None,
            save_error: None,
            autosave: None,
            names,
            pictures,
        }
    }

    /// A picture tab: the file at `path`, shown fit to the tab.
    pub fn new_picture(
        vault: Vault,
        path: String,
        hash: String,
        names: Arc<NameIndex>,
        pictures: Arc<crate::board_pictures::BoardPictures>,
        cx: &mut Context<Self>,
    ) -> Self {
        let image = read_picture(&vault, &path);
        Self {
            vault,
            path,
            body: Body::Picture {
                image,
                focus: cx.focus_handle(),
            },
            disk_hash: hash,
            dirty: false,
            external: None,
            save_error: None,
            autosave: None,
            names,
            pictures,
        }
    }

    fn note(&self) -> Option<&Note> {
        match &self.body {
            Body::Note(n) => Some(n),
            _ => None,
        }
    }

    fn note_mut(&mut self) -> Option<&mut Note> {
        match &mut self.body {
            Body::Note(n) => Some(n),
            _ => None,
        }
    }

    /// What a save writes: the note's text, or the board as a file.
    fn contents(&self, cx: &App) -> String {
        match &self.body {
            Body::Note(n) => n.editor.read(cx).value().to_string(),
            Body::Board { view, .. } => view.read(cx).file().file_json(),
            Body::Picture { .. } => unreachable!("pictures are never saved"),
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

    /// Focuses the editor, or the preview when the editor is hidden.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.body {
            Body::Board { view, .. } => {
                let focus = view.read(cx).focus_handle().clone();
                focus.focus(window, cx);
            }
            Body::Picture { focus, .. } => focus.focus(window, cx),
            Body::Note(n) if n.mode == ViewMode::Preview => n.preview_focus.focus(window, cx),
            Body::Note(n) => n.editor.update(cx, |editor, cx| editor.focus(window, cx)),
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
        let Some(n) = self.note_mut() else { return };
        if n.mode == ViewMode::Preview {
            n.mode = ViewMode::Split;
        }
        n.editor.update(cx, |editor, cx| {
            editor.set_cursor_position(gpui_kit::base::input::Position::new(line, 0), window, cx)
        });
        cx.notify();
    }

    /// The note's layout; None for a board (always the canvas).
    pub fn mode(&self) -> Option<ViewMode> {
        self.note().map(|n| n.mode)
    }

    pub fn set_mode(&mut self, mode: ViewMode, window: &mut Window, cx: &mut Context<Self>) {
        let Some(n) = self.note_mut() else { return };
        n.mode = mode;
        self.focus(window, cx);
        cx.notify();
    }

    /// New note names after files were added, removed or renamed.
    pub fn set_names(&mut self, names: Arc<NameIndex>, cx: &mut Context<Self>) {
        self.names = names;
        self.refresh_preview(cx);
    }

    fn schedule_preview(&mut self, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PREVIEW_DELAY).await;
            this.update(cx, |this, cx| this.refresh_preview(cx)).ok();
        });
        if let Some(n) = self.note_mut() {
            n.preview_update = Some(task);
        }
    }

    fn refresh_preview(&mut self, cx: &mut Context<Self>) {
        let (names, path) = (self.names.clone(), self.path.clone());
        let Some(n) = self.note_mut() else { return };
        n.preview_update = None;
        let text = n.editor.read(cx).value();
        n.preview = render_source(&text, &names, &path);
        self.refresh_frontmatter(cx);
        cx.notify();
    }

    /// Re-marks the frontmatter in the editor. Decorations follow edits by
    /// themselves; this picks up a block that was added, removed or resized.
    fn refresh_frontmatter(&mut self, cx: &mut Context<Self>) {
        let Body::Note(n) = &mut self.body else {
            return;
        };
        let range = frontmatter_range(&n.editor.read(cx).value());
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
                n.frontmatter_text.set(vec![text], cx);
                n.frontmatter_fill.set(vec![fill], cx);
            }
            None => {
                n.frontmatter_text.clear(cx);
                n.frontmatter_fill.clear(cx);
            }
        }
    }

    /// Writes the editor's text to disk. Clears any pending conflict: saving
    /// means "keep mine".
    pub fn save(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        self.autosave = None;
        // a picture is only shown: ⌘S must never write it as text
        if matches!(self.body, Body::Picture { .. }) {
            return Ok(());
        }
        let text = self.contents(cx);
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
        match &self.body {
            Body::Note(n) => n
                .editor
                .update(cx, |editor, cx| editor.set_value(text, window, cx)),
            Body::Picture { .. } => {
                let image = read_picture(&self.vault, &self.path);
                if let Body::Picture { image: shown, .. } = &mut self.body {
                    *shown = image;
                }
            }
            Body::Board { view, .. } => match BoardFile::from_file(&text) {
                // the scene comes in as a collaborator's: no undo step, the view kept
                Ok(file) => view.update(cx, |v, cx| v.reload(&file, window, cx)),
                Err(err) => {
                    self.save_error = Some(format!(
                        "The board on disk doesn't read as Excalidraw: {err:#}"
                    ));
                    return;
                }
            },
        }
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

    fn kind(&self) -> &'static str {
        match self.body {
            Body::Note(_) => "note",
            Body::Board { .. } => "board",
            Body::Picture { .. } => "picture",
        }
    }

    fn render_banner(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let theme = cx.theme();
        let (message, can_take): (SharedString, bool) = match (&self.external, &self.save_error) {
            (Some(External::Changed { .. }), _) => (
                format!(
                    "This {} changed on disk while you were editing it.",
                    self.kind()
                )
                .into(),
                true,
            ),
            (Some(External::Deleted), _) => (
                format!("This {} was deleted or moved on disk.", self.kind()).into(),
                false,
            ),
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
    /// A key, before the editor sees it: with Vim mode on and this note's
    /// editor focused, it goes to the engine, and the editor shows what
    /// came of it. Keys the engine doesn't take (⌘ shortcuts) go on.
    fn on_vim_key(&mut self, event: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(setting) = cx.try_global::<VimSetting>().copied() else {
            return;
        };
        if !setting.enabled {
            return;
        }
        let path = self.path.clone();
        let Body::Note(n) = &mut self.body else {
            return;
        };
        let editor = n.editor.clone();
        // an IME composition keeps its keys
        if !editor.focus_handle(cx).is_focused(window) || editor.read(cx).is_composing() {
            return;
        }
        let ks = &event.keystroke;
        let m = ks.modifiers;
        let Some(key) = crate::vim::key_from(
            &ks.key,
            ks.key_char.as_deref(),
            m.control,
            m.alt,
            m.shift,
            m.platform || m.function,
        ) else {
            return;
        };
        if n.vim_generation != setting.generation {
            n.vim.borrow_mut().reset();
            n.vim_generation = setting.generation;
        }

        let (snap, shown) = {
            let e = editor.read(cx);
            let shown = (e.selected_range(), e.is_selection_reversed());
            let snap = Snapshot {
                text: e.value().to_string(),
                selection: shown.0.clone(),
                reversed: shown.1,
                viewport: crate::vim_note::viewport(e),
                name: &path,
            };
            (snap, shown)
        };
        let out = {
            let app: &App = cx;
            let clipboard = || app.read_from_clipboard().and_then(|item| item.text());
            n.vim.borrow_mut().feed(key, snap, &clipboard)
        };
        if out.consumed {
            cx.stop_propagation();
        }

        if out.edit.is_some() || out.selections != [shown] || out.fx.scroll_lines != 0 {
            editor.update(cx, |e, cx| {
                if let Some((range, text)) = out.edit {
                    e.set_selected_range(range, cx);
                    e.replace(text, window, cx);
                }
                e.set_selections(out.selections, cx);
                if out.fx.scroll_lines != 0
                    && let Some(line) = e.line_height()
                {
                    let lines = f64::from(out.fx.scroll_lines);
                    e.scroll_by_y_f64(-lines * f64::from(f32::from(line)), cx);
                }
            });
            n.vim.borrow_mut().editor_shows(editor.read(cx).selected_range());
        }
        if let Some(text) = out.fx.clipboard {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        if let Some((matches, current)) = out.fx.highlights {
            let theme = cx.theme();
            let (all, now) = (theme.warning.opacity(0.25), theme.warning.opacity(0.55));
            let marks = matches
                .into_iter()
                .map(|range| {
                    let color = if Some(&range) == current.as_ref() { now } else { all };
                    RangeDecoration::new(range)
                        .with_style(RangeDecorationStyle::Fill)
                        .with_color(color)
                })
                .collect();
            n.search_marks.set(marks, cx);
        }
        n.mode_line.update(cx, |_, cx| cx.notify());
        if out.fx.save {
            // errors show in the banner
            let _ = self.save(cx);
        }
        if out.fx.close {
            cx.emit(DocEvent::Close);
        }
    }

    /// Draws the block cursor where Vim's cursor is (Normal, Visual and
    /// the command line; Insert keeps the thin caret), solid while the
    /// editor has the focus and hollow when it hasn't.
    fn refresh_vim_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Body::Note(n) = &mut self.body else {
            return;
        };
        let wanted = if crate::vim_note::enabled(cx) {
            let editor = n.editor.read(cx);
            let text = editor.text();
            let char_at = |at: usize| {
                (at < text.len() && text.is_char_boundary(at)).then(|| text.char(at))
            };
            let focused = editor.focus_handle(cx).is_focused(window);
            n.vim
                .borrow()
                .block_cursor(&char_at, editor.cursor())
                .map(|range| (range, focused))
        } else {
            None
        };
        // setting the marks notifies the editor, which calls this again
        if wanted == n.cursor_shown {
            return;
        }
        n.cursor_shown = wanted.clone();
        let theme = cx.theme();
        match wanted {
            Some((range, true)) => {
                let background = theme
                    .highlight_theme
                    .style
                    .editor_background
                    .unwrap_or_else(|| theme.input_background());
                let fill = RangeDecoration::new(range.clone())
                    .with_style(RangeDecorationStyle::Fill)
                    .with_color(theme.caret);
                let text = TextDecoration::new(
                    range,
                    HighlightStyle {
                        color: Some(background),
                        ..Default::default()
                    },
                );
                n.cursor_fill.set(vec![fill], cx);
                n.cursor_text.set(vec![text], cx);
            }
            Some((range, false)) => {
                let frame = RangeDecoration::new(range)
                    .with_style(RangeDecorationStyle::Frame)
                    .with_color(theme.muted_foreground);
                n.cursor_fill.set(vec![frame], cx);
                n.cursor_text.clear(cx);
            }
            None => {
                n.cursor_fill.clear(cx);
                n.cursor_text.clear(cx);
            }
        }
    }

    fn render_editor(n: &Note, cx: &mut Context<Self>) -> impl IntoElement {
        // a pasted picture (or picture file) becomes a file next to the note
        let doc = cx.entity().downgrade();
        let editor =
            Editor::new(&n.editor)
                .bordered(false)
                .h_full()
                .on_paste(move |item, window, cx| {
                    let Some(pasted) = crate::attachments::from_clipboard(item) else {
                        return false;
                    };
                    doc.update(cx, |doc, cx| doc.paste_attachments(pasted, window, cx))
                        .unwrap_or(false)
                });
        v_flex()
            .size_full()
            .child(div().flex_1().min_h_0().px_4().py_2().child(editor))
            .when(crate::vim_note::enabled(cx), |this| {
                this.child(n.mode_line.clone())
            })
    }

    /// Saves pasted pictures next to the note and inserts their embeds.
    fn paste_attachments(
        &mut self,
        pasted: Vec<crate::attachments::Pasted>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(n) = self.note() else { return false };
        let editor = n.editor.clone();
        match crate::attachments::store(
            &self.vault,
            &self.path,
            pasted,
            std::time::SystemTime::now(),
        ) {
            Ok(embeds) => {
                editor.update(cx, |e, cx| e.replace(embeds, window, cx));
                self.dirty = true;
                self.schedule_autosave(cx);
                self.schedule_preview(cx);
                cx.notify();
            }
            Err(err) => {
                use gpui_kit::component::WindowExt as _;
                window.push_notification(
                    gpui_kit::component::notification::Notification::error(format!(
                        "Could not paste the picture: {err:#}"
                    )),
                    cx,
                );
            }
        }
        true
    }

    fn render_preview(&self, n: &Note, cx: &mut Context<Self>) -> impl IntoElement {
        let root: PathBuf = self.vault.root().to_path_buf();
        let remote_images = self.vault.config().preview.remote_images;
        let image_note = self.path.clone();
        let pictures = self.pictures.clone();
        let dark = cx.theme().is_dark();
        let link_note = self.path.clone();
        let this = cx.entity().downgrade();

        let view = TextView::markdown(("preview", cx.entity_id()), n.preview.clone())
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
                    // a board shows as its picture (painted in the background)
                    ImageRef::Vault(rel) if is_board(&rel) => pictures
                        .picture(&rel, dark)
                        .map(ImageSource::from)
                        .unwrap_or_else(blocked),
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
            .track_focus(&n.preview_focus)
            .size_full()
            .px_6()
            .py_4()
            .bg(cx.theme().background)
            .child(view)
    }
}

impl Render for Doc {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match &self.body {
            Body::Board { view, .. } => {
                // the board follows the app's appearance
                let dark = cx.theme().is_dark();
                let view = view.clone();
                view.update(cx, |v, cx| v.set_dark(dark, cx));
                view.into_any_element()
            }
            Body::Picture { image, focus } => div()
                .id(("picture", cx.entity_id()))
                .track_focus(focus)
                .size_full()
                .p_6()
                .flex()
                .items_center()
                .justify_center()
                .bg(cx.theme().muted.opacity(0.4))
                .map(|this| match image {
                    Some(image) => this.child(
                        img(image.clone())
                            .max_w_full()
                            .max_h_full()
                            .object_fit(ObjectFit::ScaleDown),
                    ),
                    None => this
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("This picture can't be read."),
                })
                .into_any_element(),
            Body::Note(n) => match n.mode {
                ViewMode::Editor => Self::render_editor(n, cx).into_any_element(),
                ViewMode::Preview => self.render_preview(n, cx).into_any_element(),
                ViewMode::Split => h_resizable(("doc-split", cx.entity_id()))
                    .child(resizable_panel().child(Self::render_editor(n, cx)))
                    .child(
                        resizable_panel().child(
                            div()
                                .size_full()
                                .border_l_1()
                                .border_color(cx.theme().border)
                                .child(self.render_preview(n, cx)),
                        ),
                    )
                    .into_any_element(),
            },
        };
        v_flex()
            .size_full()
            .children(self.render_banner(cx))
            .child(div().flex_1().min_h_0().child(body))
    }
}

/// A picture file's bytes as a gpui image (a new one each read, so a
/// picture changed on disk shows changed).
fn read_picture(vault: &Vault, path: &str) -> Option<Arc<Image>> {
    let abs = paths::to_abs(vault.root(), path).ok()?;
    let bytes = std::fs::read(abs).ok()?;
    let ext = path.rsplit('.').next()?.to_lowercase();
    let format = match ext.as_str() {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        "svg" => ImageFormat::Svg,
        "bmp" => ImageFormat::Bmp,
        "tif" | "tiff" => ImageFormat::Tiff,
        _ => return None,
    };
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

/// The note's source as the preview renders it.
fn render_source(text: &str, names: &NameIndex, path: &str) -> SharedString {
    rewrite_wikilinks(text, |target| names.resolve(target, path)).into()
}
