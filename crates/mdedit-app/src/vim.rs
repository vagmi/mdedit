//! Vim mode for notes: the `vimcore` engine over a copy of a note's text.
//!
//! No gpui here: [`NoteVim::feed`] takes one key and a snapshot of the
//! editor (text, selection, viewport) and answers with what the editor
//! should show afterwards: one text edit (the change the key made, as a
//! single replacement), the selection, and the side effects (clipboard,
//! search matches, `:w`, `:q`). `vim_note.rs` moves those in and out of
//! the note's `EditorState`.
//!
//! The engine keeps its own undo history here, one step per Vim change
//! (`ciw…<Esc>` is one `u`), rather than the editor's, which can't group
//! edits. Changes made around the engine (an IME commit, a paste with ⌘V)
//! become steps of their own when the next key arrives.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use vimcore::host::ScrollAnchor;
use vimcore::{
    Ctx, Key, KeyKind, KeyResult, Mode, Modifiers, VimBuffer, VimBufferMut, VimHost, VimState,
    VisualKind,
};

/// The text the engine reads and edits, with the start of every line.
struct Text {
    s: String,
    line_starts: Vec<usize>,
}

impl Text {
    fn new(s: String) -> Self {
        let mut text = Self {
            s,
            line_starts: Vec::new(),
        };
        text.reindex();
        text
    }

    fn set(&mut self, s: String) {
        self.s = s;
        self.reindex();
    }

    fn reindex(&mut self) {
        self.line_starts.clear();
        self.line_starts.push(0);
        self.line_starts.extend(
            self.s
                .bytes()
                .enumerate()
                .filter(|&(_, b)| b == b'\n')
                .map(|(i, _)| i + 1),
        );
    }

    fn line_of(&self, offset: usize) -> usize {
        let offset = offset.min(self.s.len());
        match self.line_starts.binary_search(&offset) {
            Ok(line) => line,
            Err(next) => next - 1,
        }
    }

    fn line_range(&self, line: usize) -> Range<usize> {
        // past the last line: the empty "phantom" line at the very end
        let Some(&start) = self.line_starts.get(line) else {
            return self.s.len()..self.s.len();
        };
        let end = self.line_starts.get(line + 1).copied().unwrap_or(self.s.len());
        start..end
    }

    /// The line's end before its newline.
    fn line_end(&self, line: usize) -> usize {
        let range = self.line_range(line);
        if self.s[range.clone()].ends_with('\n') {
            range.end - 1
        } else {
            range.end
        }
    }

    /// The offset `col` characters into `line`, or the line's end.
    fn offset_at_col(&self, line: usize, col: usize) -> usize {
        let start = self.line_range(line).start;
        let end = self.line_end(line);
        self.s[start..end]
            .char_indices()
            .nth(col)
            .map_or(end, |(i, _)| start + i)
    }

    fn col_of(&self, offset: usize) -> usize {
        let start = self.line_range(self.line_of(offset)).start;
        self.s.get(start..offset).map_or(0, |s| s.chars().count())
    }

    /// The offset just past the character at `offset`.
    fn after_char(&self, offset: usize) -> usize {
        self.s
            .get(offset..)
            .and_then(|s| s.chars().next())
            .map_or(offset, |c| offset + c.len_utf8())
    }
}

/// [`Text`] as the engine's buffer (shared with the host, whose undo
/// replaces the whole text).
struct Buf(Rc<RefCell<Text>>);

impl VimBuffer for Buf {
    fn len(&self) -> usize {
        self.0.borrow().s.len()
    }
    fn line_count(&self) -> usize {
        self.0.borrow().line_starts.len()
    }
    fn char_at(&self, offset: usize) -> Option<char> {
        self.0.borrow().s.get(offset..)?.chars().next()
    }
    fn prev_char_offset(&self, offset: usize) -> Option<usize> {
        let text = self.0.borrow();
        let (i, _) = text.s.get(..offset)?.char_indices().next_back()?;
        Some(i)
    }
    fn line_range(&self, line: usize) -> Range<usize> {
        self.0.borrow().line_range(line)
    }
    fn offset_to_line(&self, offset: usize) -> usize {
        self.0.borrow().line_of(offset)
    }
    fn slice(&self, range: Range<usize>) -> String {
        let text = self.0.borrow();
        let end = range.end.min(text.s.len());
        text.s.get(range.start.min(end)..end).unwrap_or_default().to_string()
    }
}

impl VimBufferMut for Buf {
    fn insert_text(&mut self, offset: usize, text: &str) -> bool {
        let mut t = self.0.borrow_mut();
        if !t.s.is_char_boundary(offset) {
            return false;
        }
        t.s.insert_str(offset, text);
        t.reindex();
        true
    }

    fn delete_range(&mut self, range: Range<usize>) -> bool {
        self.replace_range(range, "")
    }

    fn replace_range(&mut self, range: Range<usize>, text: &str) -> bool {
        let mut t = self.0.borrow_mut();
        if range.start > range.end
            || !t.s.is_char_boundary(range.start)
            || !t.s.is_char_boundary(range.end)
        {
            return false;
        }
        t.s.replace_range(range, text);
        t.reindex();
        true
    }
}

/// One undo step: the whole text before and after a Vim change.
struct Step {
    before: String,
    before_cursor: usize,
    after: String,
    after_cursor: usize,
}

/// A change in progress (between the engine's begin and end of a group).
struct OpenGroup {
    id: u64,
    before: String,
    cursor: usize,
}

#[derive(Default)]
struct Undo {
    done: Vec<Step>,
    undone: Vec<Step>,
    open: Option<OpenGroup>,
}

const MAX_UNDO: usize = 500;

impl Undo {
    fn push(&mut self, step: Step) {
        self.done.push(step);
        if self.done.len() > MAX_UNDO {
            self.done.remove(0);
        }
    }

    fn close(&mut self, after: &str, after_cursor: usize) {
        if let Some(open) = self.open.take()
            && open.before != after
        {
            self.push(Step {
                before: open.before,
                before_cursor: open.cursor,
                after: after.to_string(),
                after_cursor,
            });
        }
    }
}

/// What a key asks of the app besides the text and the selection.
#[derive(Default, Debug)]
pub struct Effects {
    /// Text for the system clipboard (`"+y`).
    pub clipboard: Option<String>,
    /// New search matches to mark (all of them, and the current one).
    pub highlights: Option<(Vec<Range<usize>>, Option<Range<usize>>)>,
    /// Lines to scroll the view by, without moving the cursor (`C-e`).
    pub scroll_lines: i32,
    /// `:w`.
    pub save: bool,
    /// `:q`, `ZZ` and friends.
    pub close: bool,
}

/// The engine's side of the app: everything a key may ask for, gathered
/// into [`Effects`] for the caller to carry out.
struct Host<'a> {
    text: Rc<RefCell<Text>>,
    undo: &'a mut Undo,
    viewport: (usize, usize),
    clipboard: &'a dyn Fn() -> Option<String>,
    fx: &'a mut Effects,
    message: &'a mut Option<String>,
    name: &'a str,
}

impl VimHost for Host<'_> {
    fn viewport(&self) -> (usize, usize) {
        self.viewport
    }
    // the editor keeps its caret in view by itself
    fn scroll_to_line(&mut self, _line: usize) {}
    fn scroll_to_line_anchored(&mut self, _line: usize, _anchor: ScrollAnchor) {}
    fn scroll_lines(&mut self, lines: i32) {
        self.fx.scroll_lines += lines;
    }
    fn clipboard_write(&mut self, text: &str) {
        self.fx.clipboard = Some(text.to_string());
    }
    fn clipboard_read(&self) -> Option<String> {
        (self.clipboard)()
    }
    fn set_search_highlights(&mut self, matches: &[Range<usize>], current: Option<Range<usize>>) {
        self.fx.highlights = Some((matches.to_vec(), current));
    }
    fn begin_undo_group(&mut self, id: u64, cursor_offset: usize) {
        if self.undo.open.as_ref().is_some_and(|open| open.id == id) {
            return;
        }
        let text = self.text.borrow();
        // a group left open (none should be) is finished first
        self.undo.close(&text.s, cursor_offset);
        self.undo.open = Some(OpenGroup {
            id,
            before: text.s.clone(),
            cursor: cursor_offset,
        });
        // a new change: what was undone can't be redone any more
        self.undo.undone.clear();
    }
    fn end_undo_group(&mut self, id: u64, cursor_offset: usize) {
        if self.undo.open.as_ref().is_some_and(|open| open.id == id) {
            let text = self.text.borrow();
            self.undo.close(&text.s, cursor_offset);
        }
    }
    fn undo(&mut self) -> Option<usize> {
        let step = self.undo.done.pop()?;
        self.text.borrow_mut().set(step.before.clone());
        let cursor = step.before_cursor;
        self.undo.undone.push(step);
        Some(cursor)
    }
    fn redo(&mut self) -> Option<usize> {
        let step = self.undo.undone.pop()?;
        self.text.borrow_mut().set(step.after.clone());
        let cursor = step.after_cursor;
        self.undo.done.push(step);
        Some(cursor)
    }
    fn save(&mut self) {
        self.fx.save = true;
    }
    fn request_close(&mut self) {
        self.fx.close = true;
    }
    fn status_message(&mut self, message: &str) {
        *self.message = Some(message.to_string());
    }
    fn buffer_name(&self) -> &str {
        self.name
    }
}

/// The editor as a key finds it.
pub struct Snapshot<'a> {
    pub text: String,
    /// The active selection (empty: the caret) and whether its caret is at
    /// its start.
    pub selection: Range<usize>,
    pub reversed: bool,
    /// First and last line on screen.
    pub viewport: (usize, usize),
    /// The note's path, for `"%` and messages.
    pub name: &'a str,
}

/// What the editor should show after a key.
#[derive(Debug)]
pub struct Outcome {
    /// The engine took the key; the editor must not see it.
    pub consumed: bool,
    /// The change to the text, as one replacement in the snapshot's text.
    pub edit: Option<(Range<usize>, String)>,
    /// The selections to show, the active one first (empty ranges are
    /// carets).
    pub selections: Vec<(Range<usize>, bool)>,
    pub fx: Effects,
}

/// The editor's state as this engine last left it.
struct Synced {
    text: String,
    selection: Range<usize>,
}

/// Vim for one note: the engine, its undo history and the last message.
pub struct NoteVim {
    state: VimState,
    undo: Undo,
    message: Option<String>,
    synced: Option<Synced>,
}

impl Default for NoteVim {
    fn default() -> Self {
        Self::new()
    }
}

/// How the mode shows in the mode line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeKind {
    Normal,
    Insert,
    Visual,
    Command,
}

impl NoteVim {
    pub fn new() -> Self {
        Self {
            state: VimState::new(),
            undo: Undo::default(),
            message: None,
            synced: None,
        }
    }

    /// Runs one key against the editor as `snap` shows it. `clipboard`
    /// reads the system clipboard, if the key pastes from it.
    pub fn feed(
        &mut self,
        key: Key,
        snap: Snapshot<'_>,
        clipboard: &dyn Fn() -> Option<String>,
    ) -> Outcome {
        let before = snap.text.clone();
        let text = Rc::new(RefCell::new(Text::new(snap.text)));
        let mut buf = Buf(text.clone());
        self.catch_up(&before, &snap.selection, snap.reversed, &buf);

        self.message = None;
        let mut fx = Effects::default();
        let mut host = Host {
            text: text.clone(),
            undo: &mut self.undo,
            viewport: snap.viewport,
            clipboard,
            fx: &mut fx,
            message: &mut self.message,
            name: snap.name,
        };
        let mut ctx = Ctx {
            buf: &mut buf,
            host: &mut host,
        };
        let printable = key.printable_char();
        let plain = key.modifiers.is_plain();
        let mut consumed = self.state.handle_key(&mut ctx, key) == KeyResult::Consumed;
        if !consumed && plain {
            match (self.state.mode(), printable) {
                // typing in Insert mode: the engine leaves text to the host
                (Mode::Insert | Mode::Replace, Some(c)) => {
                    let mut s = [0; 4];
                    let s = c.encode_utf8(&mut s);
                    self.state.record_typed_text(s);
                    self.state.insert_text_at_cursor(&mut ctx, s);
                    consumed = true;
                }
                // a key Normal mode doesn't know must not type into the note
                (_, Some(_)) => consumed = true,
                _ => {}
            }
        }

        let text = text.borrow();
        let edit = diff(&before, &text.s);
        let selections = self.selections(&text);
        self.synced = Some(Synced {
            text: text.s.clone(),
            selection: selections[0].0.clone(),
        });
        Outcome {
            consumed,
            edit,
            selections,
            fx,
        }
    }

    /// Tells the engine where the editor's caret or selection now is (a
    /// click, an IME commit), and records an edit made around the engine
    /// as an undo step of its own.
    fn catch_up(&mut self, text: &str, selection: &Range<usize>, reversed: bool, buf: &Buf) {
        let Some(synced) = &self.synced else {
            self.move_to(selection, reversed, buf);
            return;
        };
        let changed = synced.text != text;
        if changed && self.undo.open.is_none() {
            self.undo.push(Step {
                before: synced.text.clone(),
                before_cursor: synced.selection.start,
                after: text.to_string(),
                after_cursor: selection.end,
            });
            self.undo.undone.clear();
        }
        if changed || synced.selection != *selection {
            self.move_to(selection, reversed, buf);
        }
    }

    /// Puts the engine where the editor's caret is; a selection made with
    /// the mouse becomes a Visual selection.
    fn move_to(&mut self, selection: &Range<usize>, reversed: bool, buf: &Buf) {
        if selection.is_empty() {
            self.state.set_cursor_offset(buf, selection.start);
            return;
        }
        // Visual selections include the character under the cursor
        let last = buf.prev_char_offset(selection.end).unwrap_or(selection.start);
        let (anchor, cursor) = if reversed {
            (last, selection.start)
        } else {
            (selection.start, last)
        };
        self.state.set_visual_range(buf, anchor, cursor);
    }

    /// The editor's selections for the engine's mode.
    fn selections(&self, text: &Text) -> Vec<(Range<usize>, bool)> {
        let cursor = self.state.cursor_offset().min(text.s.len());
        let Some((anchor, head, kind)) = self.state.visual_selection() else {
            return vec![(cursor..cursor, false)];
        };
        let (lo, hi) = (anchor.min(head), anchor.max(head));
        let reversed = head < anchor;
        match kind {
            VisualKind::Char => vec![(lo..text.after_char(hi), reversed)],
            VisualKind::Line => {
                let start = text.line_range(text.line_of(lo)).start;
                let end = text.line_range(text.line_of(hi)).end;
                vec![(start..end, reversed)]
            }
            VisualKind::Block => {
                let (c0, c1) = {
                    let (a, b) = (text.col_of(anchor), text.col_of(head));
                    (a.min(b), a.max(b))
                };
                let head_line = text.line_of(head);
                let mut rows: Vec<(Range<usize>, bool)> = (text.line_of(lo)..=text.line_of(hi))
                    .map(|line| {
                        let start = text.offset_at_col(line, c0);
                        let end = text.after_char(text.offset_at_col(line, c1)).min(text.line_end(line));
                        (start..end.max(start), false)
                    })
                    .collect();
                // the cursor's row is the active selection
                let active = head_line - text.line_of(lo);
                rows.swap(0, active);
                rows
            }
        }
    }

    /// The selection the editor settled on after an outcome was applied
    /// (it may round to a character or token boundary).
    pub fn editor_shows(&mut self, selection: Range<usize>) {
        if let Some(synced) = &mut self.synced {
            synced.selection = selection;
        }
    }

    /// Where the block cursor goes, given the editor's caret: on the
    /// character under the cursor, or nowhere (Insert mode keeps the thin
    /// caret). In Visual mode the editor's caret is at the selection's far
    /// edge, past the cursor's character, so the engine's cursor counts.
    /// `char_at` reads the editor's character at a byte offset.
    pub fn block_cursor(
        &self,
        char_at: &dyn Fn(usize) -> Option<char>,
        editor_caret: usize,
    ) -> Option<Range<usize>> {
        let at = match self.state.mode() {
            Mode::Insert | Mode::Replace => return None,
            Mode::Visual { .. } => self.state.cursor_offset(),
            Mode::Normal | Mode::CommandLine { .. } => editor_caret,
        };
        let c = char_at(at)?;
        Some(at..at + c.len_utf8())
    }

    /// Forget where the editor was: after Vim mode was off for a while.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    pub fn mode(&self) -> ModeKind {
        match self.state.mode() {
            Mode::Normal => ModeKind::Normal,
            Mode::Insert | Mode::Replace => ModeKind::Insert,
            Mode::Visual { .. } => ModeKind::Visual,
            Mode::CommandLine { .. } => ModeKind::Command,
        }
    }

    /// The mode's name, as the mode line shows it.
    pub fn mode_label(&self) -> &'static str {
        match self.state.mode() {
            Mode::Normal => "NORMAL",
            Mode::Insert => "INSERT",
            Mode::Replace => "REPLACE",
            Mode::Visual { kind } => kind.indicator(),
            Mode::CommandLine { prompt: '/' | '?' } => "SEARCH",
            Mode::CommandLine { .. } => "COMMAND",
        }
    }

    /// The command line being typed (`:w`, `/foo`), with its prompt.
    pub fn command_line(&self) -> Option<String> {
        match self.state.mode() {
            Mode::CommandLine { prompt } => Some(format!("{prompt}{}", self.state.cmdline.buffer)),
            _ => None,
        }
    }

    /// Keys typed so far of a command not yet complete (`2d`, `"a`).
    pub fn pending(&self) -> String {
        match self.state.mode() {
            // the mode line names the Visual kind already
            Mode::Visual { kind } => self.state.showcmd().replace(kind.indicator(), ""),
            _ => self.state.showcmd(),
        }
    }

    /// The register a macro is being recorded into (`qa`).
    pub fn recording(&self) -> Option<char> {
        self.state.macro_recording()
    }

    /// The last message (`E486: Pattern not found`, `3 substitutions`).
    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }
}

/// `after` as one replacement in `before`: the span between their common
/// start and end, on character boundaries.
fn diff(before: &str, after: &str) -> Option<(Range<usize>, String)> {
    if before == after {
        return None;
    }
    let mut start = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !before.is_char_boundary(start) || !after.is_char_boundary(start) {
        start -= 1;
    }
    let max_suffix = before.len().min(after.len()) - start;
    let mut suffix = before
        .bytes()
        .rev()
        .zip(after.bytes().rev())
        .take(max_suffix)
        .take_while(|(a, b)| a == b)
        .count();
    while !before.is_char_boundary(before.len() - suffix)
        || !after.is_char_boundary(after.len() - suffix)
    {
        suffix -= 1;
    }
    Some((
        start..before.len() - suffix,
        after[start..after.len() - suffix].to_string(),
    ))
}

/// A gpui keystroke as the engine's key: `key` is gpui's key name, and
/// `key_char` the character it types, if any. `None` for keys Vim mode
/// leaves to the app (⌘ shortcuts, a lone modifier).
pub fn key_from(
    key: &str,
    key_char: Option<&str>,
    control: bool,
    alt: bool,
    shift: bool,
    platform: bool,
) -> Option<Key> {
    if platform {
        return None;
    }
    if !control
        && let Some(typed) = key_char
        && let mut chars = typed.chars()
        && let (Some(c), None) = (chars.next(), chars.next())
        && !c.is_control()
    {
        // the character already says shift (and ⌥'s composed letter)
        return Some(Key::plain(KeyKind::Char(c)));
    }
    let modifiers = Modifiers {
        control,
        alt,
        shift,
        platform: false,
    };
    let mut chars = key.chars();
    let kind = match (chars.next(), chars.next()) {
        (Some(c), None) => KeyKind::Char(c),
        _ => match key {
            "escape" | "enter" | "backspace" | "tab" | "delete" | "left" | "right" | "up"
            | "down" | "home" | "end" | "pageup" | "pagedown" | "insert" => {
                KeyKind::Named(key.to_string())
            }
            "space" => KeyKind::Char(' '),
            // shift, control, f-keys…
            _ => return None,
        },
    };
    Some(Key { modifiers, kind })
}

#[cfg(test)]
mod tests {
    use super::*;
    use vimcore::key::parse_key_sequence;

    /// A note's editor, as far as the engine sees it.
    struct Editor {
        text: String,
        selection: Range<usize>,
        reversed: bool,
        vim: NoteVim,
        clipboard: RefCell<Option<String>>,
        saved: bool,
        closed: bool,
    }

    impl Editor {
        fn new(text: &str) -> Self {
            Self {
                text: text.to_string(),
                selection: 0..0,
                reversed: false,
                vim: NoteVim::new(),
                clipboard: RefCell::new(None),
                saved: false,
                closed: false,
            }
        }

        fn keys(&mut self, seq: &str) -> &mut Self {
            for key in parse_key_sequence(seq) {
                self.key(key);
            }
            self
        }

        fn key(&mut self, key: Key) -> bool {
            let snap = Snapshot {
                text: self.text.clone(),
                selection: self.selection.clone(),
                reversed: self.reversed,
                viewport: (0, 40),
                name: "note.md",
            };
            let clip = self.clipboard.borrow().clone();
            let out = self.vim.feed(key, snap, &move || clip.clone());
            if let Some((range, text)) = out.edit {
                self.text.replace_range(range, &text);
            }
            let (selection, reversed) = out.selections[0].clone();
            self.selection = selection;
            self.reversed = reversed;
            if let Some(text) = out.fx.clipboard {
                *self.clipboard.borrow_mut() = Some(text);
            }
            self.saved |= out.fx.save;
            self.closed |= out.fx.close;
            out.consumed
        }

        fn cursor(&self) -> usize {
            self.selection.start
        }

        fn selected(&self) -> &str {
            &self.text[self.selection.clone()]
        }
    }

    #[test]
    fn deletes_lines_and_words() {
        let mut ed = Editor::new("one two three\nsecond line\nthird");
        ed.keys("dd");
        assert_eq!(ed.text, "second line\nthird");
        ed.keys("dw");
        assert_eq!(ed.text, "line\nthird");
        ed.keys("jx");
        assert_eq!(ed.text, "line\nhird");
    }

    #[test]
    fn counts_and_motions() {
        let mut ed = Editor::new("a b c d e");
        ed.keys("3w");
        assert_eq!(ed.cursor(), 6);
        ed.keys("0");
        assert_eq!(ed.cursor(), 0);
        ed.keys("$");
        assert_eq!(ed.cursor(), 8);
    }

    #[test]
    fn change_inner_word_is_one_undo_step() {
        let mut ed = Editor::new("hello world");
        ed.keys("w");
        ed.keys("ciw");
        assert_eq!(ed.vim.mode(), ModeKind::Insert);
        for c in "there".chars() {
            assert!(ed.key(Key::char(c)), "typed text goes through the engine");
        }
        ed.keys("<Esc>");
        assert_eq!(ed.text, "hello there");
        assert_eq!(ed.vim.mode(), ModeKind::Normal);
        ed.keys("u");
        assert_eq!(ed.text, "hello world");
        ed.keys("<C-r>");
        assert_eq!(ed.text, "hello there");
    }

    #[test]
    fn yank_and_put_lines() {
        let mut ed = Editor::new("first\nsecond");
        ed.keys("yyp");
        assert_eq!(ed.text, "first\nfirst\nsecond");
        ed.keys("u");
        assert_eq!(ed.text, "first\nsecond");
    }

    #[test]
    fn dot_repeats() {
        let mut ed = Editor::new("a1\na2\na3");
        ed.keys("x").keys("j.").keys("j.");
        assert_eq!(ed.text, "1\n2\n3");
    }

    #[test]
    fn visual_selection_shows_in_the_editor() {
        let mut ed = Editor::new("abc def\nghi");
        ed.keys("vl");
        assert_eq!(ed.vim.mode(), ModeKind::Visual);
        assert_eq!(ed.vim.mode_label(), "VISUAL");
        assert_eq!(ed.selected(), "ab");
        ed.keys("<Esc>V");
        assert_eq!(ed.vim.mode_label(), "V-LINE");
        assert_eq!(ed.selected(), "abc def\n");
        ed.keys("d");
        assert_eq!(ed.text, "ghi");
        assert_eq!(ed.vim.mode(), ModeKind::Normal);
        assert!(ed.selection.is_empty());
    }

    #[test]
    fn search_moves_to_the_match() {
        let mut ed = Editor::new("alpha beta\ngamma beta");
        ed.keys("/beta");
        assert_eq!(ed.vim.mode(), ModeKind::Command);
        assert_eq!(ed.vim.command_line().as_deref(), Some("/beta"));
        ed.keys("<CR>");
        assert_eq!(ed.cursor(), 6);
        ed.keys("n");
        assert_eq!(ed.cursor(), 17);
    }

    #[test]
    fn unknown_keys_in_normal_mode_dont_type() {
        let mut ed = Editor::new("abc");
        assert!(ed.key(Key::char('Q')) || ed.text == "abc");
        assert_eq!(ed.text, "abc");
    }

    #[test]
    fn write_and_quit() {
        let mut ed = Editor::new("abc");
        ed.keys(":w<CR>");
        assert!(ed.saved);
        ed.keys(":q<CR>");
        assert!(ed.closed);
    }

    #[test]
    fn pending_keys_show() {
        let mut ed = Editor::new("abc");
        ed.keys("2d");
        assert_eq!(ed.vim.pending(), "2d");
        ed.keys("<Esc>");
        assert_eq!(ed.vim.pending(), "");
    }

    #[test]
    fn follows_clicks_and_outside_edits() {
        let mut ed = Editor::new("one\ntwo");
        ed.keys("x");
        assert_eq!(ed.text, "ne\ntwo");
        // a click on the second line, then a paste the engine didn't make
        ed.selection = 3..3;
        ed.text.insert_str(3, "!");
        ed.selection = 4..4;
        ed.keys("x");
        assert_eq!(ed.text, "ne\n!wo");
        ed.keys("u");
        assert_eq!(ed.text, "ne\n!two");
        ed.keys("u");
        assert_eq!(ed.text, "ne\ntwo");
    }

    #[test]
    fn mouse_selection_becomes_visual() {
        let mut ed = Editor::new("hello world");
        ed.keys("l");
        ed.selection = 0..5;
        ed.keys("d");
        assert_eq!(ed.text, " world");
    }

    #[test]
    fn system_clipboard_register() {
        let mut ed = Editor::new("word");
        ed.keys("\"+yiw");
        assert_eq!(ed.clipboard.borrow().as_deref(), Some("word"));
        *ed.clipboard.borrow_mut() = Some("X".into());
        ed.keys("\"+P");
        assert_eq!(ed.text, "Xword");
    }

    fn block(ed: &Editor, caret: usize) -> Option<Range<usize>> {
        ed.vim.block_cursor(&|at| ed.text.get(at..)?.chars().next(), caret)
    }

    #[test]
    fn block_cursor_by_mode() {
        let mut ed = Editor::new("héllo\n\nend");
        // Normal: on the character at the caret (a whole multi-byte one)
        ed.keys("l");
        assert_eq!(block(&ed, ed.cursor()), Some(1..3));
        // an empty line: the newline is the cell
        ed.keys("j");
        assert_eq!(block(&ed, ed.cursor()), Some(7..8));
        // Insert: the thin caret
        ed.keys("i");
        assert_eq!(block(&ed, ed.cursor()), None);
        // Visual: the engine's cursor, not the selection's far edge
        ed.keys("<Esc>kvl");
        assert_eq!(ed.selection, 0..3);
        assert_eq!(block(&ed, ed.selection.end), Some(1..3));
        // past the end (Normal mode) there's no character to cover
        ed.keys("<Esc>");
        assert_eq!(ed.vim.block_cursor(&|at| "ab".get(at..)?.chars().next(), 2), None);
    }

    #[test]
    fn keystrokes_convert() {
        assert_eq!(key_from("a", Some("a"), false, false, false, false), Some(Key::char('a')));
        assert_eq!(key_from("4", Some("$"), false, false, true, false), Some(Key::char('$')));
        assert_eq!(key_from("r", None, true, false, false, false), Some(Key::ctrl_char('r')));
        assert_eq!(key_from("escape", None, false, false, false, false), Some(Key::escape()));
        assert_eq!(key_from("enter", Some("\n"), false, false, false, false), Some(Key::enter()));
        assert_eq!(key_from("space", Some(" "), false, false, false, false), Some(Key::char(' ')));
        assert_eq!(key_from("s", Some("s"), false, false, false, true), None);
        assert_eq!(key_from("shift", None, false, false, true, false), None);
    }

    #[test]
    fn diffs_are_minimal_and_on_char_boundaries() {
        assert_eq!(diff("abc", "abc"), None);
        assert_eq!(diff("abc", "aXc"), Some((1..2, "X".into())));
        assert_eq!(diff("aaa", "aa"), Some((2..3, String::new())));
        assert_eq!(diff("é", "è"), Some((0..2, "è".into())));
        assert_eq!(diff("", "x"), Some((0..0, "x".into())));
    }

    #[test]
    fn buffer_meets_the_engine_contract() {
        let mut buf = Buf(Rc::new(RefCell::new(Text::new(String::new()))));
        vimcore::tck::buffer_edit_contract(&mut buf).unwrap();
    }
}
