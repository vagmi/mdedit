//! The quick switcher (⌘O): fuzzy-find a file by path and open it, or create
//! a note with the typed name.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::component::{ActiveTheme as _, IconName, WindowExt as _, h_flex};
use gpui_kit::*;
use mdedit_core::fuzzy::{FuzzyMatch, fuzzy_match};
use mdedit_core::paths;

const LIMIT: usize = 100;

pub enum Choice {
    Open(String),
    Create(String),
}

type OnChoose = Rc<dyn Fn(Choice, &mut Window, &mut App)>;

pub struct QuickOpen {
    state: Entity<CommandState>,
    files: Arc<Vec<String>>,
    /// Shown first when the query is empty (open tabs, most relevant first).
    recent: Vec<String>,
    query: String,
    matches: Vec<FuzzyMatch>,
    on_choose: OnChoose,
}

impl QuickOpen {
    /// Opens the switcher as a dialog.
    pub fn open(
        files: Arc<Vec<String>>,
        recent: Vec<String>,
        window: &mut Window,
        cx: &mut App,
        on_choose: impl Fn(Choice, &mut Window, &mut App) + 'static,
    ) {
        let state = cx.new(|cx| CommandState::new(window, cx));
        let view = cx.new(|_| {
            let mut this = Self {
                state: state.clone(),
                files,
                recent,
                query: String::new(),
                matches: Vec::new(),
                on_choose: Rc::new(on_choose),
            };
            this.rank();
            this
        });
        state.update(cx, |state, cx| state.focus(window, cx));
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .w(px(620.))
                .p_0()
                .close_button(false)
                .child(view.clone())
        });
    }

    fn set_query(&mut self, query: &str, cx: &mut Context<Self>) {
        self.query = query.trim().to_string();
        self.rank();
        cx.notify();
    }

    fn rank(&mut self) {
        if self.query.is_empty() {
            // Open tabs first, then everything else alphabetically.
            let mut order: Vec<usize> = self
                .recent
                .iter()
                .filter_map(|r| self.files.iter().position(|f| f == r))
                .collect();
            let first: std::collections::HashSet<usize> = order.iter().copied().collect();
            order.extend((0..self.files.len()).filter(|i| !first.contains(i)));
            self.matches = order
                .into_iter()
                .take(LIMIT)
                .map(|index| FuzzyMatch {
                    index,
                    score: 0,
                    positions: Vec::new(),
                })
                .collect();
        } else {
            self.matches = fuzzy_match(&self.query, &self.files, LIMIT);
        }
    }

    /// Offer to create a note unless one with exactly this name exists.
    fn create_name(&self) -> Option<String> {
        if self.query.is_empty() {
            return None;
        }
        let wanted = self.query.trim_end_matches(".md").to_lowercase();
        let exists = self.files.iter().any(|f| {
            let name = paths::file_name(f).to_lowercase();
            name.trim_end_matches(".md") == wanted
                || f.to_lowercase().trim_end_matches(".md") == wanted
        });
        (!exists).then(|| self.query.clone())
    }
}

impl Render for QuickOpen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let mut items: Vec<CommandItem> = self
            .matches
            .iter()
            .map(|m| {
                let path = self.files[m.index].clone();
                let positions = m.positions.clone();
                CommandItem::new()
                    .label(path.clone())
                    .child(move |_, cx| render_path(&path, &positions, cx))
            })
            .collect();
        let create = self.create_name();
        if let Some(name) = &create {
            items.push(
                CommandItem::new()
                    .label(format!("Create note “{name}”"))
                    .icon(IconName::Plus),
            );
        }

        let files = self.files.clone();
        let matches: Vec<usize> = self.matches.iter().map(|m| m.index).collect();
        let on_choose = self.on_choose.clone();
        Command::new(&self.state)
            .filterable(false)
            .bordered(false)
            .max_h(px(420.))
            .placeholder("Open a file by name or path…")
            .items(items)
            .empty(|_, _, _| div().p_4().text_sm().child("No matching files"))
            .on_query(move |query, _, cx| {
                this.update(cx, |this, cx| this.set_query(query, cx)).ok();
            })
            .on_confirm(move |ix, window, cx| {
                let choice = match matches.get(ix.row) {
                    Some(&i) => Choice::Open(files[i].clone()),
                    None => match &create {
                        Some(name) => Choice::Create(name.clone()),
                        None => return,
                    },
                };
                window.close_dialog(cx);
                on_choose(choice, window, cx);
            })
            .on_cancel(|window, cx| window.close_dialog(cx))
    }
}

/// File name first, then its folder, with the fuzzy-matched letters bold.
fn render_path(path: &str, positions: &[u32], cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let name_start = path.rfind('/').map(|i| i + 1).unwrap_or(0);
    let name_char_start = path[..name_start].chars().count() as u32;
    let highlight = HighlightStyle {
        font_weight: Some(FontWeight::BOLD),
        color: Some(theme.primary),
        ..Default::default()
    };
    // Char positions -> byte ranges within a part of the path.
    let ranges = |part: &str, char_offset: u32| -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
        part.char_indices()
            .enumerate()
            .filter(|(ci, _)| positions.contains(&(*ci as u32 + char_offset)))
            .map(|(_, (b, c))| (b..b + c.len_utf8(), highlight))
            .collect()
    };
    let name = path[name_start..].to_string();
    let folder = path[..name_start].trim_end_matches('/').to_string();
    let icon = if name.to_lowercase().ends_with(".md") {
        IconName::FileText
    } else {
        IconName::File
    };
    let name_hl = ranges(&name, name_char_start);
    let folder_hl = ranges(&folder, 0);
    h_flex()
        .gap_2()
        .min_w_0()
        .child(div().text_color(theme.muted_foreground).child(icon))
        .child(StyledText::new(name).with_highlights(name_hl))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(StyledText::new(folder).with_highlights(folder_hl)),
        )
}
