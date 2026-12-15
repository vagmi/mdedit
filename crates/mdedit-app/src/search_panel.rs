//! Full-text search in the sidebar (⌘⇧F), backed by ripgrep's engine.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{
    ActiveTheme as _, IconName, Selectable as _, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use mdedit_core::paths;
use mdedit_core::search::{SearchOptions, SearchResults, search};

const DEBOUNCE: Duration = Duration::from_millis(200);

pub enum SearchEvent {
    /// Open `path` at 0-based `line`.
    Open { path: String, line: u32 },
}

pub struct SearchPanel {
    root: PathBuf,
    input: Entity<InputState>,
    match_case: bool,
    regex: bool,
    results: SearchResults,
    /// The query the results are for.
    searched: String,
    error: Option<String>,
    running: bool,
    collapsed: HashSet<String>,
    cancel: Arc<AtomicBool>,
    task: Option<Task<()>>,
    _subscription: Subscription,
}

impl EventEmitter<SearchEvent> for SearchPanel {}

impl SearchPanel {
    pub fn new(root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search the vault"));
        let subscription = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.schedule(DEBOUNCE, cx);
            }
        });
        Self {
            root,
            input,
            match_case: false,
            regex: false,
            results: SearchResults::default(),
            searched: String::new(),
            error: None,
            running: false,
            collapsed: HashSet::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            task: None,
            _subscription: subscription,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Re-runs the current search, e.g. after files changed.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.input.read(cx).value().is_empty() {
            self.schedule(DEBOUNCE, cx);
        }
    }

    fn schedule(&mut self, delay: Duration, cx: &mut Context<Self>) {
        // Stop any search still running for an older query.
        self.cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = cancel.clone();

        let query = self.input.read(cx).value().to_string();
        let opts = SearchOptions {
            regex: self.regex,
            case_sensitive: self.match_case.then_some(true),
            text_of: Some(board_text),
            ..Default::default()
        };
        let root = self.root.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update(cx, |this, cx| {
                this.running = !query.is_empty();
                cx.notify();
            })
            .ok();
            let q = query.clone();
            let flag = cancel.clone();
            let result = cx
                .background_spawn(async move { search(&root, &q, &opts, &flag) })
                .await;
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            this.update(cx, |this, cx| {
                this.running = false;
                this.searched = query;
                match result {
                    Ok(results) => {
                        this.results = results;
                        this.error = None;
                    }
                    Err(err) => {
                        this.results = SearchResults::default();
                        this.error = Some(format!("{err}"));
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn toggle_case(&mut self, cx: &mut Context<Self>) {
        self.match_case = !self.match_case;
        self.schedule(Duration::ZERO, cx);
        cx.notify();
    }

    fn toggle_regex(&mut self, cx: &mut Context<Self>) {
        self.regex = !self.regex;
        self.schedule(Duration::ZERO, cx);
        cx.notify();
    }

    fn summary(&self) -> Option<String> {
        if self.running {
            return Some("Searching…".into());
        }
        if let Some(err) = &self.error {
            return Some(err.clone());
        }
        if self.searched.is_empty() {
            return None;
        }
        let lines: usize = self.results.files.iter().map(|f| f.lines.len()).sum();
        let files = self.results.files.len();
        Some(match (lines, self.results.truncated) {
            (0, _) => "No results".into(),
            (_, true) => format!("First {lines} results in {files} files"),
            _ => format!("{lines} results in {files} files"),
        })
    }
}

impl Render for SearchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let highlight = HighlightStyle {
            background_color: Some(theme.warning.opacity(0.35)),
            font_weight: Some(FontWeight::SEMIBOLD),
            ..Default::default()
        };

        let mut rows: Vec<AnyElement> = Vec::new();
        for (fi, file) in self.results.files.iter().enumerate() {
            let collapsed = self.collapsed.contains(&file.path);
            let path = file.path.clone();
            let name = paths::file_name(&file.path)
                .trim_end_matches(".md")
                .to_string();
            let folder = paths::parent(&file.path).to_string();
            rows.push(
                h_flex()
                    .id(("search-file", fi))
                    .px_2()
                    .py_0p5()
                    .gap_1p5()
                    .text_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.accent))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.collapsed.remove(&path) {
                            this.collapsed.insert(path.clone());
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child(if collapsed {
                                IconName::ChevronRight
                            } else {
                                IconName::ChevronDown
                            }),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(folder),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(file.lines.len().to_string()),
                    )
                    .into_any_element(),
            );
            if collapsed {
                continue;
            }
            for (li, line) in file.lines.iter().enumerate() {
                let path = file.path.clone();
                let line_no = line.line.saturating_sub(1) as u32;
                let highlights: Vec<_> =
                    line.ranges.iter().map(|r| (r.clone(), highlight)).collect();
                rows.push(
                    h_flex()
                        .id(("search-line", fi * 100_000 + li))
                        .pl_7()
                        .pr_2()
                        .py_0p5()
                        .gap_2()
                        .text_xs()
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.accent))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(SearchEvent::Open {
                                path: path.clone(),
                                line: line_no,
                            });
                        }))
                        .child(
                            div()
                                .w_8()
                                .flex_none()
                                .text_color(theme.muted_foreground)
                                .child(line.line.to_string()),
                        )
                        .child(
                            div().min_w_0().truncate().child(
                                StyledText::new(line.text.clone()).with_highlights(highlights),
                            ),
                        )
                        .into_any_element(),
                );
            }
        }

        v_flex()
            .size_full()
            .child(
                h_flex()
                    .p_2()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.input).small().cleanable(true)),
                    )
                    .child(
                        Button::new("match-case")
                            .ghost()
                            .xsmall()
                            .label("Aa")
                            .tooltip("Match case (otherwise: smart case)")
                            .selected(self.match_case)
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_case(cx))),
                    )
                    .child(
                        Button::new("regex")
                            .ghost()
                            .xsmall()
                            .label(".*")
                            .tooltip("Regular expression")
                            .selected(self.regex)
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_regex(cx))),
                    ),
            )
            .when_some(self.summary(), |this, summary| {
                this.child(
                    div()
                        .px_3()
                        .pb_1()
                        .text_xs()
                        .text_color(if self.error.is_some() {
                            theme.danger
                        } else {
                            theme.muted_foreground
                        })
                        .child(summary),
                )
            })
            .child(
                v_flex()
                    .id("search-results")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows),
            )
    }
}

/// A board is searched by the text on it (labels, texts, frame names), not
/// by its JSON.
fn board_text(rel: &str, abs: &std::path::Path) -> Option<String> {
    if !crate::doc::is_board(rel) {
        return None;
    }
    let json = std::fs::read_to_string(abs).ok()?;
    // a file that isn't a board after all is searched as it is
    Some(
        board_model::file::BoardFile::from_file(&json)
            .ok()?
            .plain_text(),
    )
}
