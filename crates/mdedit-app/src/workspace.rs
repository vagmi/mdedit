//! An open vault: file tree on the left, tabs of open notes on the right.
//! Keeps both in step with the disk through the vault watcher.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tree::{TreeEntry, TreeEvent, TreeItem, TreeState, tree};
use gpui_kit::component::{
    ActiveTheme as _, IconName, Sizable as _, WindowExt as _, h_flex, h_resizable, resizable_panel,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use mdedit_core::{
    NameIndex, Node, Vault, VaultEvent, VaultWatcher, WorkspaceState, paths, tree as vault_tree,
    watcher,
};
use mdedit_markdown::LinkTarget;

use crate::dialogs;
use crate::doc::{Doc, DocEvent, ViewMode};
use crate::{CloseTab, CycleView, NewFolder, NewNote, Save, ShowEditor, ShowPreview, ShowSplit};

pub struct Workspace {
    vault: Vault,
    tree: Entity<TreeState>,
    expanded: HashSet<String>,
    /// Paths of folders in the last scan.
    folders: HashSet<String>,
    docs: Vec<Entity<Doc>>,
    doc_subscriptions: HashMap<EntityId, Subscription>,
    active: Option<usize>,
    names: Arc<NameIndex>,
    /// Focused when no note is, so window actions (⌘N, ⌘S…) still reach us.
    focus_handle: FocusHandle,
    _watcher: Option<VaultWatcher>,
    _tasks: Vec<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(vault: Vault, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = WorkspaceState::load(&vault);
        let tree = cx.new(|cx| TreeState::new(cx));

        let mut subscriptions = vec![cx.subscribe(&tree, |this, _, event: &TreeEvent, cx| {
            match event {
                TreeEvent::Expanded(id) => this.expanded.insert(id.to_string()),
                TreeEvent::Collapsed(id) => this.expanded.remove(id.as_ref()),
            };
            this.persist(cx);
        })];
        subscriptions.push(cx.on_app_quit(|this, cx| {
            this.save_all(cx);
            this.persist(cx);
            async {}
        }));

        // Watcher events arrive on notify's thread; hand them to the UI thread.
        let (tx, rx) = async_channel::unbounded::<Vec<VaultEvent>>();
        let watcher = match watcher::watch(vault.root(), move |events| {
            let _ = tx.send_blocking(events);
        }) {
            Ok(w) => Some(w),
            Err(err) => {
                window.push_notification(
                    Notification::warning(format!("Not watching the vault for changes: {err:#}")),
                    cx,
                );
                None
            }
        };
        let events_task = cx.spawn_in(window, async move |this, cx| {
            while let Ok(batch) = rx.recv().await {
                if this
                    .update_in(cx, |this, window, cx| {
                        this.on_vault_events(batch, window, cx)
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        let mut this = Self {
            vault,
            tree,
            expanded: state.expanded.into_iter().collect(),
            folders: HashSet::new(),
            docs: Vec::new(),
            doc_subscriptions: HashMap::new(),
            active: None,
            names: Arc::new(NameIndex::default()),
            focus_handle: cx.focus_handle(),
            _watcher: watcher,
            _tasks: vec![events_task],
            _subscriptions: subscriptions,
        };
        this.refresh_tree(cx);
        for path in &state.open {
            if let Ok(doc) = this.load_doc(path.clone(), window, cx) {
                this.docs.push(doc);
            }
        }
        let active = state
            .active
            .and_then(|p| this.position_of(&p, cx))
            .or(if this.docs.is_empty() { None } else { Some(0) });
        match active {
            Some(ix) => this.activate(ix, window, cx),
            None => this.focus_handle.focus(window, cx),
        }
        this
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    /// Saves every note with unsaved edits. Used when closing the vault or quitting.
    pub fn save_all(&mut self, cx: &mut App) {
        for doc in &self.docs {
            if let Err(err) = doc.update(cx, |doc, cx| doc.save_if_dirty(cx)) {
                eprintln!("mdedit: {err:#}");
            }
        }
    }

    fn persist(&self, cx: &App) {
        let mut expanded: Vec<_> = self
            .expanded
            .iter()
            .filter(|p| self.folders.contains(*p))
            .cloned()
            .collect();
        expanded.sort();
        let state = WorkspaceState {
            open: self
                .docs
                .iter()
                .map(|d| d.read(cx).path().to_string())
                .collect(),
            active: self.active_path(cx),
            expanded,
        };
        if let Err(err) = state.save(&self.vault) {
            eprintln!("mdedit: could not save workspace state: {err:#}");
        }
    }

    fn active_path(&self, cx: &App) -> Option<String> {
        self.active
            .and_then(|ix| self.docs.get(ix))
            .map(|d| d.read(cx).path().to_string())
    }

    fn position_of(&self, path: &str, cx: &App) -> Option<usize> {
        self.docs.iter().position(|d| d.read(cx).path() == path)
    }

    // ---- tree ---------------------------------------------------------------

    fn refresh_tree(&mut self, cx: &mut Context<Self>) {
        let nodes = vault_tree::scan(self.vault.root());
        self.folders.clear();
        let items = self.tree_items(&nodes);
        self.names = Arc::new(NameIndex::from_nodes(&nodes));
        for doc in &self.docs {
            let names = self.names.clone();
            doc.update(cx, |doc, cx| doc.set_names(names, cx));
        }
        let active = self.active_path(cx);
        self.tree.update(cx, |tree, cx| {
            tree.set_items(items, cx);
            if let Some(path) = active
                && let Some(ix) = tree.index_of(&path.into())
            {
                tree.set_selected_index(Some(ix), cx);
            }
        });
    }

    fn tree_items(&mut self, nodes: &[Node]) -> Vec<TreeItem> {
        nodes
            .iter()
            .map(|node| {
                let item = TreeItem::new(node.path.clone(), node.name.clone());
                match &node.children {
                    Some(children) => {
                        self.folders.insert(node.path.clone());
                        let children = self.tree_items(children);
                        item.folder(true)
                            .expanded(self.expanded.contains(&node.path))
                            .children(children)
                    }
                    None => item,
                }
            })
            .collect()
    }

    /// Reveals `path` in the tree, expanding its parent folders.
    fn reveal(&mut self, path: &str, cx: &mut Context<Self>) {
        let mut parent = paths::parent(path);
        while !parent.is_empty() {
            self.expanded.insert(parent.to_string());
            parent = paths::parent(parent);
        }
        self.refresh_tree(cx);
        let id: SharedString = path.to_string().into();
        self.tree.update(cx, |tree, cx| {
            if let Some(ix) = tree.index_of(&id) {
                tree.set_selected_index(Some(ix), cx);
                tree.scroll_to_item(ix, ScrollStrategy::Center);
            }
        });
    }

    /// The folder new notes go in: the selected folder, the selected file's
    /// folder, or the vault root.
    fn target_folder(&self, cx: &App) -> String {
        match self.tree.read(cx).selected_item() {
            Some(item) if self.folders.contains(item.id.as_ref()) => item.id.to_string(),
            Some(item) => paths::parent(&item.id).to_string(),
            None => self
                .active_path(cx)
                .map(|p| paths::parent(&p).to_string())
                .unwrap_or_default(),
        }
    }

    // ---- watcher ------------------------------------------------------------

    fn on_vault_events(
        &mut self,
        events: Vec<VaultEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::env::var_os("MDEDIT_DEBUG").is_some() {
            eprintln!("mdedit: vault events {events:?}");
        }
        let rescan = events.contains(&VaultEvent::Rescan);
        let structural = rescan || events.iter().any(|e| !matches!(e, VaultEvent::Modified(_)));

        for event in &events {
            if let VaultEvent::Renamed { from, to } = event {
                self.docs_moved(from, to, cx);
            }
        }
        for doc in self.docs.clone() {
            let path = doc.read(cx).path().to_string();
            let touched = rescan || events.iter().any(|e| e.paths().contains(&path.as_str()));
            if touched {
                doc.update(cx, |doc, cx| doc.check_disk(window, cx));
            }
        }
        if structural {
            self.refresh_tree(cx);
        }
        cx.notify();
    }

    /// Re-points open notes at or under `from` to their new place under `to`.
    fn docs_moved(&mut self, from: &str, to: &str, cx: &mut Context<Self>) {
        for doc in &self.docs {
            let path = doc.read(cx).path().to_string();
            if paths::is_within(&path, from) {
                let new_path = format!("{to}{}", &path[from.len()..]);
                doc.update(cx, |doc, cx| doc.set_path(new_path, cx));
            }
        }
        if self.expanded.remove(from) {
            self.expanded.insert(to.to_string());
        }
        self.persist(cx);
    }

    // ---- tabs ---------------------------------------------------------------

    fn load_doc(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Entity<Doc>> {
        let (text, hash) = self.vault.read_note(&path)?;
        let vault = self.vault.clone();
        let names = self.names.clone();
        let doc = cx.new(|cx| Doc::new(vault, path, text, hash, names, window, cx));
        let subscription = cx.subscribe_in(
            &doc,
            window,
            |this, doc, event: &DocEvent, window, cx| match event {
                DocEvent::OpenLink(target) => {
                    let from = doc.read(cx).path().to_string();
                    this.open_link(target.clone(), &from, window, cx);
                }
            },
        );
        self.doc_subscriptions.insert(doc.entity_id(), subscription);
        Ok(doc)
    }

    pub fn open_path(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.position_of(path, cx) {
            self.activate(ix, window, cx);
            return;
        }
        match self.load_doc(path.to_string(), window, cx) {
            Ok(doc) => {
                let ix = self.active.map(|i| i + 1).unwrap_or(self.docs.len());
                self.docs.insert(ix, doc);
                self.activate(ix, window, cx);
            }
            Err(err) => window.push_notification(Notification::error(format!("{err:#}")), cx),
        }
    }

    fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(ix).cloned() else {
            return;
        };
        self.active = Some(ix);
        doc.update(cx, |doc, cx| doc.focus(window, cx));
        let path = doc.read(cx).path().to_string();
        self.tree.update(cx, |tree, cx| {
            if let Some(i) = tree.index_of(&path.into()) {
                tree.set_selected_index(Some(i), cx);
            }
        });
        self.persist(cx);
        cx.notify();
    }

    fn close_tab_at(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(ix).cloned() else {
            return;
        };
        if let Err(err) = doc.update(cx, |doc, cx| doc.save_if_dirty(cx)) {
            window.push_notification(Notification::error(format!("Not closed: {err:#}")), cx);
            return;
        }
        self.docs.remove(ix);
        self.doc_subscriptions.remove(&doc.entity_id());
        self.active = match self.active {
            _ if self.docs.is_empty() => None,
            Some(a) if a > ix => Some(a - 1),
            Some(a) => Some(a.min(self.docs.len() - 1)),
            None => None,
        };
        if let Some(a) = self.active {
            self.activate(a, window, cx);
        } else {
            self.focus_handle.focus(window, cx);
            self.persist(cx);
        }
        cx.notify();
    }

    /// Drops the tabs of notes at or under `path` without saving.
    fn discard_docs_within(&mut self, path: &str, cx: &mut Context<Self>) {
        let active = self.active_path(cx);
        self.docs
            .retain(|d| !paths::is_within(d.read(cx).path(), path));
        self.active = active
            .and_then(|p| self.position_of(&p, cx))
            .or(if self.docs.is_empty() { None } else { Some(0) });
        self.persist(cx);
    }

    // ---- links --------------------------------------------------------------

    fn open_link(
        &mut self,
        target: LinkTarget,
        from: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let notify_error = |window: &mut Window, cx: &mut Context<Self>, msg: String| {
            window.push_notification(Notification::error(msg), cx);
        };
        match target {
            LinkTarget::Note { path, heading: _ } => {
                // Headings: scrolling to them comes with scroll sync.
                if self.names.contains(&path) {
                    self.reveal(&path, cx);
                    self.open_path(&path, window, cx);
                } else {
                    notify_error(window, cx, format!("No note at {path}"));
                }
            }
            LinkTarget::NewNote { name } => {
                let folder = paths::parent(from).to_string();
                match self.vault.create_note(&folder, Some(&name)) {
                    Ok(path) => {
                        self.refresh_tree(cx);
                        self.reveal(&path, cx);
                        self.open_path(&path, window, cx);
                    }
                    Err(err) => notify_error(window, cx, format!("{err:#}")),
                }
            }
            LinkTarget::File { path } => match paths::to_abs(self.vault.root(), &path) {
                Ok(abs) if abs.exists() => cx.open_with_system(&abs),
                _ => notify_error(window, cx, format!("No file at {path}")),
            },
            LinkTarget::External(url) => cx.open_url(&url),
        }
    }

    // ---- file operations ----------------------------------------------------

    fn new_note_in(&mut self, folder: String, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let hint = format!(
            "In {}",
            if folder.is_empty() {
                "the vault root"
            } else {
                &folder
            }
        );
        dialogs::prompt_text(
            window,
            cx,
            "New note",
            hint,
            "Untitled",
            "Create",
            move |name, window, cx| {
                let this = this
                    .upgrade()
                    .ok_or_else(|| anyhow::anyhow!("vault closed"))?;
                this.update(cx, |this, cx| {
                    let path = this.vault.create_note(&folder, Some(&name))?;
                    this.reveal(&path, cx);
                    this.open_path(&path, window, cx);
                    Ok(())
                })
            },
        );
    }

    fn new_folder_in(&mut self, folder: String, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let hint = format!(
            "In {}",
            if folder.is_empty() {
                "the vault root"
            } else {
                &folder
            }
        );
        dialogs::prompt_text(
            window,
            cx,
            "New folder",
            hint,
            "New folder",
            "Create",
            move |name, _, cx| {
                let this = this
                    .upgrade()
                    .ok_or_else(|| anyhow::anyhow!("vault closed"))?;
                this.update(cx, |this, cx| {
                    let path = this.vault.create_folder(&folder, Some(&name))?;
                    this.expanded.insert(path.clone());
                    this.reveal(&path, cx);
                    Ok(())
                })
            },
        );
    }

    fn rename_path(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let from = path.clone();
        dialogs::prompt_text(
            window,
            cx,
            "Rename or move",
            "Edit the name, or the folders before it to move it within the vault.",
            path,
            "Rename",
            move |to, _, cx| {
                let this = this
                    .upgrade()
                    .ok_or_else(|| anyhow::anyhow!("vault closed"))?;
                this.update(cx, |this, cx| {
                    let to = this.vault.rename(&from, &to)?;
                    this.docs_moved(&from, &to, cx);
                    this.reveal(&to, cx);
                    cx.notify();
                    Ok(())
                })
            },
        );
    }

    fn trash_path(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let name = paths::file_name(&path).to_string();
        dialogs::confirm_trash(window, cx, name, move |window, cx| {
            let Some(this) = this.upgrade() else { return };
            this.update(cx, |this, cx| {
                match this.vault.trash(&path) {
                    Ok(()) => {
                        this.discard_docs_within(&path, cx);
                        this.refresh_tree(cx);
                        match this.active {
                            Some(ix) => this.activate(ix, window, cx),
                            None => this.focus_handle.focus(window, cx),
                        }
                    }
                    Err(err) => {
                        window.push_notification(Notification::error(format!("{err:#}")), cx)
                    }
                }
                cx.notify();
            });
        });
    }

    // ---- actions ------------------------------------------------------------

    fn on_save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = self.active.and_then(|ix| self.docs.get(ix)).cloned()
            && let Err(err) = doc.update(cx, |doc, cx| doc.save(cx))
        {
            window.push_notification(Notification::error(format!("{err:#}")), cx);
        }
    }

    fn on_new_note(&mut self, _: &NewNote, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.target_folder(cx);
        self.new_note_in(folder, window, cx);
    }

    fn on_new_folder(&mut self, _: &NewFolder, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.target_folder(cx);
        self.new_folder_in(folder, window, cx);
    }

    fn set_view(&mut self, mode: Option<ViewMode>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = self.active.and_then(|ix| self.docs.get(ix)).cloned() {
            doc.update(cx, |doc, cx| {
                let mode = mode.unwrap_or_else(|| doc.mode().next());
                doc.set_mode(mode, window, cx);
            });
        }
    }

    fn on_show_editor(&mut self, _: &ShowEditor, window: &mut Window, cx: &mut Context<Self>) {
        self.set_view(Some(ViewMode::Editor), window, cx);
    }

    fn on_show_split(&mut self, _: &ShowSplit, window: &mut Window, cx: &mut Context<Self>) {
        self.set_view(Some(ViewMode::Split), window, cx);
    }

    fn on_show_preview(&mut self, _: &ShowPreview, window: &mut Window, cx: &mut Context<Self>) {
        self.set_view(Some(ViewMode::Preview), window, cx);
    }

    fn on_cycle_view(&mut self, _: &CycleView, window: &mut Window, cx: &mut Context<Self>) {
        self.set_view(None, window, cx);
    }

    fn on_close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.active {
            self.close_tab_at(ix, window, cx);
        }
    }

    // ---- rendering ----------------------------------------------------------

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let menu_this = this.clone();
        let folders = self.folders.clone();
        let theme = cx.theme();

        let tree = tree(&self.tree, move |ix, entry, _selected, _, cx| {
            let theme = cx.theme();
            let path = entry.item().id.clone();
            let is_folder = entry.is_folder();
            let icon = match (is_folder, entry.is_expanded()) {
                (true, true) => IconName::FolderOpen,
                (true, false) => IconName::Folder,
                (false, _) => IconName::FileText,
            };
            let label = entry.item().label.clone();
            let label = if is_folder {
                label
            } else {
                label.trim_end_matches(".md").to_string().into()
            };
            let this = this.clone();
            ListItem::new(ix)
                .pl(px(8. + 14. * entry.depth() as f32))
                .py_0p5()
                .child(
                    h_flex()
                        .gap_1p5()
                        .text_sm()
                        .child(div().text_color(theme.muted_foreground).child(icon))
                        .child(div().truncate().child(label)),
                )
                .on_click(move |_, window, cx| {
                    if !is_folder {
                        this.update(cx, |this, cx| this.open_path(&path, window, cx))
                            .ok();
                    }
                })
        })
        .context_menu(move |_, entry: &TreeEntry, menu: PopupMenu, _, _| {
            let path = entry.item().id.to_string();
            let is_folder = folders.contains(&path);
            let this = menu_this.clone();
            let act = move |f: fn(&mut Workspace, String, &mut Window, &mut Context<Workspace>)| {
                let this = this.clone();
                let path = path.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    this.update(cx, |ws, cx| f(ws, path.clone(), window, cx))
                        .ok();
                }
            };
            let menu = if is_folder {
                menu.item(
                    PopupMenuItem::new("New note")
                        .icon(IconName::Plus)
                        .on_click(act(Workspace::new_note_in)),
                )
                .item(
                    PopupMenuItem::new("New folder")
                        .icon(IconName::Folder)
                        .on_click(act(Workspace::new_folder_in)),
                )
                .separator()
            } else {
                menu.item(
                    PopupMenuItem::new("Open")
                        .on_click(act(|ws, p, w, cx| ws.open_path(&p, w, cx))),
                )
                .separator()
            };
            menu.item(PopupMenuItem::new("Rename or move…").on_click(act(Workspace::rename_path)))
                .item(
                    PopupMenuItem::new("Reveal in Finder").on_click(act(|ws, p, _, cx| {
                        if let Ok(abs) = paths::to_abs(ws.vault.root(), &p) {
                            cx.reveal_path(&abs);
                        }
                    })),
                )
                .separator()
                .item(
                    PopupMenuItem::new("Move to Trash")
                        .danger()
                        .on_click(act(Workspace::trash_path)),
                )
        });

        v_flex()
            .size_full()
            .bg(theme.sidebar)
            .child(
                h_flex()
                    .px_3()
                    .py_1p5()
                    .gap_1()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.muted_foreground)
                            .truncate()
                            .child(self.vault.name().to_uppercase()),
                    )
                    .child(
                        Button::new("new-note")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Plus)
                            .tooltip("New note (⌘N)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.on_new_note(&NewNote, window, cx)
                            })),
                    )
                    .child(
                        Button::new("new-folder")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Folder)
                            .tooltip("New folder (⌘⇧N)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.on_new_folder(&NewFolder, window, cx)
                            })),
                    ),
            )
            .child(div().flex_1().min_h_0().py_1().child(tree))
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = self.docs.iter().enumerate().map(|(ix, doc)| {
            let doc = doc.read(cx);
            let label = if doc.is_dirty() {
                format!("{} •", doc.title())
            } else {
                doc.title().to_string()
            };
            Tab::new().label(label).suffix(
                Button::new(("close-tab", ix))
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .tooltip("Close (⌘W)")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_tab_at(ix, window, cx);
                    })),
            )
        });
        TabBar::new("tabs")
            .when_some(self.active, |bar, ix| bar.selected_index(ix))
            .children(tabs)
            .suffix(self.render_view_switch(cx))
            .on_click(cx.listener(|this, ix: &usize, window, cx| this.activate(*ix, window, cx)))
    }

    /// Editor / split / preview toggles for the active tab.
    fn render_view_switch(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::assets::IconName as Lucide;
        use gpui_kit::component::Selectable as _;
        let current = self
            .active
            .and_then(|ix| self.docs.get(ix))
            .map(|doc| doc.read(cx).mode());
        let button = |id: &'static str, icon: Lucide, tip: &'static str, mode: ViewMode| {
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .tooltip(tip)
                .selected(current == Some(mode))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.set_view(Some(mode), window, cx)),
                )
        };
        h_flex()
            .h_full()
            .px_2()
            .gap_0p5()
            .items_center()
            .child(button(
                "view-editor",
                Lucide::Code,
                "Editor only (⌘1)",
                ViewMode::Editor,
            ))
            .child(button(
                "view-split",
                Lucide::Columns2,
                "Editor and preview (⌘2)",
                ViewMode::Split,
            ))
            .child(button(
                "view-preview",
                Lucide::Eye,
                "Preview only (⌘3)",
                ViewMode::Preview,
            ))
    }

    fn render_empty(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child("Pick a note in the sidebar, or create one.")
            .child(
                Button::new("empty-new-note")
                    .icon(IconName::Plus)
                    .label("New note")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.on_new_note(&NewNote, window, cx)),
                    ),
            )
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.active.and_then(|ix| self.docs.get(ix)).cloned();
        let main = v_flex()
            .size_full()
            .when(!self.docs.is_empty(), |this| {
                this.child(self.render_tabs(cx))
            })
            .child(div().flex_1().min_h_0().map(|this| match active {
                Some(doc) => this.child(doc),
                None => this.child(self.render_empty(cx)),
            }));

        div()
            .id("workspace")
            .track_focus(&self.focus_handle)
            .size_full()
            .on_action(cx.listener(Self::on_save))
            .on_action(cx.listener(Self::on_new_note))
            .on_action(cx.listener(Self::on_new_folder))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_show_editor))
            .on_action(cx.listener(Self::on_show_split))
            .on_action(cx.listener(Self::on_show_preview))
            .on_action(cx.listener(Self::on_cycle_view))
            .child(
                h_resizable("workspace-split")
                    .child(
                        resizable_panel()
                            .size(px(260.))
                            .size_range(px(160.)..px(520.))
                            .child(self.render_sidebar(cx)),
                    )
                    .child(resizable_panel().child(main)),
            )
    }
}
