//! An open vault: file tree on the left, tabs of open notes on the right.
//! Keeps both in step with the disk through the vault watcher.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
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
use mdedit_markdown::{LinkTarget, VaultIndex};

use crate::board_pictures::BoardPictures;
use crate::dialogs;
use crate::doc::{Doc, DocEvent, ViewMode};
use crate::palette::Palette;
use crate::quick_open::{Choice, QuickOpen};
use crate::search_panel::{SearchEvent, SearchPanel};
use crate::{
    CloseOtherTabs, CloseTab, CloseTabsToLeft, CloseTabsToRight, CloseVault, CommandPalette, CycleView, NewBoard, NewFolder, NewNote, NextTab,
    OpenFolder, PreviousTab, QuickOpenFile, Quit, Save, SearchVault, ShowEditor, ShowFiles, ToggleSidebar,
    ShowLinks, ShowPreview, ShowSplit, ShowTags,
};
use anyhow::Context as _;

/// What the sidebar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SidebarView {
    Files,
    Search,
    Links,
    Tags,
}

pub struct Workspace {
    vault: Vault,
    tree: Entity<TreeState>,
    expanded: HashSet<String>,
    /// The sidebar is hidden (⌘B); kept in `workspace.json`.
    sidebar_hidden: bool,
    /// Paths of folders in the last scan.
    folders: HashSet<String>,
    docs: Vec<Entity<Doc>>,
    doc_subscriptions: HashMap<EntityId, Subscription>,
    active: Option<usize>,
    names: Arc<NameIndex>,
    /// Pictures of boards embedded in notes.
    pictures: Arc<BoardPictures>,
    /// Every file in the vault, for the quick switcher.
    files: Arc<Vec<String>>,
    /// Links, tags and headings of every note; built in the background.
    index: VaultIndex,
    index_ready: bool,
    sidebar: SidebarView,
    search: Entity<SearchPanel>,
    /// Tag expanded in the Tags panel.
    open_tag: Option<String>,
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

        // a finished board picture repaints the open notes
        let (pictures, painted) = BoardPictures::new(vault.clone());
        let pictures_task = cx.spawn_in(window, async move |this, cx| {
            while painted.recv().await.is_ok() {
                while painted.try_recv().is_ok() {}
                let alive = this.update(cx, |this, cx| {
                    for doc in &this.docs {
                        doc.update(cx, |_, cx| cx.notify());
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        // pictures no note showed for a month go
        let sweep = pictures.clone();
        cx.background_spawn(async move { sweep.sweep(30) }).detach();

        let search = cx.new(|cx| SearchPanel::new(vault.root().to_path_buf(), window, cx));
        subscriptions.push(cx.subscribe_in(
            &search,
            window,
            |this, _, event: &SearchEvent, window, cx| match event {
                SearchEvent::Open { path, line } => this.open_at(path, Some(*line), window, cx),
            },
        ));

        let mut this = Self {
            vault,
            tree,
            expanded: state.expanded.into_iter().collect(),
            sidebar_hidden: state.sidebar_hidden,
            folders: HashSet::new(),
            docs: Vec::new(),
            doc_subscriptions: HashMap::new(),
            active: None,
            names: Arc::new(NameIndex::default()),
            pictures,
            files: Arc::new(Vec::new()),
            index: VaultIndex::default(),
            index_ready: false,
            sidebar: SidebarView::Files,
            search,
            open_tag: None,
            focus_handle: cx.focus_handle(),
            _watcher: watcher,
            _tasks: vec![events_task, pictures_task],
            _subscriptions: subscriptions,
        };
        this.refresh_tree(cx);
        this.rebuild_index(cx);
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
            sidebar_hidden: self.sidebar_hidden,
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
        let mut files = Vec::new();
        collect_files(&nodes, &mut files);
        self.files = Arc::new(files);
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

    // ---- index --------------------------------------------------------------

    /// Re-reads every note on a background thread.
    fn rebuild_index(&mut self, cx: &mut Context<Self>) {
        let vault = self.vault.clone();
        let files = self.files.clone();
        let task = cx.spawn(async move |this, cx| {
            let index = cx
                .background_spawn(async move { VaultIndex::build(&vault, files.iter().cloned()) })
                .await;
            this.update(cx, |this, cx| {
                this.index = index;
                this.index_ready = true;
                cx.notify();
            })
            .ok();
        });
        self._tasks.push(task);
    }

    /// Brings the index up to date with changes on disk.
    fn update_index(&mut self, events: &[VaultEvent], cx: &mut Context<Self>) {
        let reindex = |this: &mut Self, path: &str| match this.vault.read_note(path) {
            Ok((text, _)) => this.index.update(path, &text),
            Err(_) => this.index.remove(path),
        };
        for event in events {
            match event {
                VaultEvent::Rescan => return self.rebuild_index(cx),
                // A folder appeared (e.g. moved in): its notes need reading.
                VaultEvent::Created(p) if self.folders.contains(p) => {
                    return self.rebuild_index(cx);
                }
                VaultEvent::Created(p) | VaultEvent::Modified(p) => reindex(self, p),
                VaultEvent::Removed(p) => self.index.remove(p),
                VaultEvent::Renamed { from, to } => {
                    self.index.rename(from, to);
                    if !self.folders.contains(to) {
                        reindex(self, to);
                    }
                }
            }
        }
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
        self.update_index(&events, cx);
        self.search.update(cx, |search, cx| search.refresh(cx));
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
        if crate::doc::is_picture(&path) {
            let hash = self.vault.file_hash(&path)?;
            let (vault, names, pictures) = (
                self.vault.clone(),
                self.names.clone(),
                self.pictures.clone(),
            );
            let doc = cx.new(|cx| Doc::new_picture(vault, path, hash, names, pictures, cx));
            return Ok(doc);
        }
        let (text, hash) = self.vault.read_note(&path)?;
        let vault = self.vault.clone();
        let names = self.names.clone();
        let pictures = self.pictures.clone();
        let doc = if crate::doc::is_board(&path) {
            let file = board_model::file::BoardFile::from_file(&text)
                .with_context(|| format!("{path} doesn't read as an Excalidraw board"))?;
            cx.new(|cx| Doc::new_board(vault, path, file, hash, names, pictures, cx))
        } else {
            cx.new(|cx| Doc::new(vault, path, text, hash, names, pictures, window, cx))
        };
        let subscription = cx.subscribe_in(
            &doc,
            window,
            |this, doc, event: &DocEvent, window, cx| match event {
                DocEvent::OpenLink(target) => {
                    let from = doc.read(cx).path().to_string();
                    this.open_link(target.clone(), &from, window, cx);
                }
                DocEvent::Close => {
                    if let Some(ix) = this.docs.iter().position(|d| d == doc) {
                        this.close_tab_at(ix, window, cx);
                    }
                }
            },
        );
        self.doc_subscriptions.insert(doc.entity_id(), subscription);
        Ok(doc)
    }

    /// Opens `path` (a note in a tab, other files with the system) and, for
    /// notes, puts the cursor on 0-based `line`.
    fn open_at(
        &mut self,
        path: &str,
        line: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_path(path, window, cx);
        if let Some(line) = line
            && let Some(doc) = self.active.and_then(|ix| self.docs.get(ix)).cloned()
            && doc.read(cx).path() == path
        {
            doc.update(cx, |doc, cx| doc.go_to_line(line, window, cx));
        }
    }

    /// Opens `path` in a tab (notes and boards), else with the system's app.
    pub fn open_path(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !crate::doc::opens_in_tab(path) {
            if let Ok(abs) = paths::to_abs(self.vault.root(), path) {
                cx.open_with_system(&abs);
            }
            return;
        }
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

    /// Closes the tabs `which` picks, relative to the tab at `ix` (which
    /// becomes the active one). Each is saved first; one that won't save
    /// stays open, with a notification.
    fn close_tabs_around(&mut self, ix: usize, which: TabsToClose, window: &mut Window, cx: &mut Context<Self>) {
        let Some(anchor) = self.docs.get(ix).cloned() else {
            return;
        };
        let mut failed = Vec::new();
        let closing: Vec<Entity<Doc>> = self
            .docs
            .iter()
            .enumerate()
            .filter(|(i, _)| which.closes(*i, ix))
            .map(|(_, d)| d.clone())
            .collect();
        let mut closed = HashSet::new();
        for doc in closing {
            match doc.update(cx, |doc, cx| doc.save_if_dirty(cx)) {
                Ok(()) => {
                    closed.insert(doc.entity_id());
                }
                Err(err) => failed.push(format!("{}: {err:#}", doc.read(cx).title())),
            }
        }
        if closed.is_empty() && failed.is_empty() {
            return;
        }
        self.docs.retain(|d| !closed.contains(&d.entity_id()));
        for id in &closed {
            self.doc_subscriptions.remove(id);
        }
        if !failed.is_empty() {
            window.push_notification(Notification::error(format!("Not closed: {}", failed.join("; "))), cx);
        }
        let at = self.docs.iter().position(|d| d.entity_id() == anchor.entity_id()).unwrap_or(0);
        self.activate(at, window, cx);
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
            LinkTarget::Note { path, heading } => {
                if self.names.contains(&path) {
                    let line = heading.and_then(|h| self.index.note(&path)?.heading_line(&h));
                    self.reveal(&path, cx);
                    self.open_at(&path, line, window, cx);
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
                Ok(abs) if abs.exists() => self.open_path(&path, window, cx),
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

    /// Asks for a name and makes an empty `.excalidraw` board in `folder`.
    fn new_board_in(&mut self, folder: String, window: &mut Window, cx: &mut Context<Self>) {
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
            "New board",
            hint,
            "Untitled",
            "Create",
            move |name, window, cx| {
                let this = this
                    .upgrade()
                    .ok_or_else(|| anyhow::anyhow!("vault closed"))?;
                this.update(cx, |this, cx| {
                    let empty = board_model::file::BoardFile::from_file(EMPTY_BOARD)?.file_json();
                    let path =
                        this.vault
                            .create_file(&folder, Some(&name), ".excalidraw", &empty)?;
                    this.refresh_tree(cx);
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

    /// Moves `path` (a file or folder) into `folder` ("" for the vault
    /// root), keeping its name; never over an existing one.
    fn move_into(&mut self, path: &str, folder: &str, window: &mut Window, cx: &mut Context<Self>) {
        let to = paths::join(folder, paths::file_name(path));
        if to == path || paths::is_within(folder, path) {
            return;
        }
        match self.vault.rename(path, &to) {
            Ok(to) => {
                self.docs_moved(path, &to, cx);
                if !folder.is_empty() {
                    self.expanded.insert(folder.to_string());
                }
                self.reveal(&to, cx);
                cx.notify();
            }
            Err(err) => window.push_notification(Notification::error(format!("{err:#}")), cx),
        }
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

    fn on_new_board(&mut self, _: &NewBoard, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.target_folder(cx);
        self.new_board_in(folder, window, cx);
    }

    fn on_new_folder(&mut self, _: &NewFolder, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.target_folder(cx);
        self.new_folder_in(folder, window, cx);
    }

    fn set_view(&mut self, mode: Option<ViewMode>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = self.active.and_then(|ix| self.docs.get(ix)).cloned() {
            doc.update(cx, |doc, cx| {
                let Some(current) = doc.mode() else { return };
                doc.set_mode(mode.unwrap_or_else(|| current.next()), window, cx);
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

    fn on_quick_open(&mut self, _: &QuickOpenFile, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let mut recent: Vec<String> = Vec::new();
        for path in self
            .active_path(cx)
            .into_iter()
            .chain(self.docs.iter().map(|d| d.read(cx).path().to_string()))
        {
            if !recent.contains(&path) {
                recent.push(path);
            }
        }
        QuickOpen::open(
            self.files.clone(),
            recent,
            window,
            cx,
            move |choice, window, cx| {
                this.update(cx, |this, cx| match choice {
                    Choice::Open(path) => {
                        this.reveal(&path, cx);
                        this.open_at(&path, None, window, cx);
                    }
                    Choice::Create(name) => {
                        let folder = this.target_folder(cx);
                        this.open_link(
                            LinkTarget::NewNote { name },
                            &paths::join(&folder, "x"),
                            window,
                            cx,
                        );
                    }
                })
                .ok();
            },
        );
    }

    fn on_command_palette(
        &mut self,
        _: &CommandPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let commands: Vec<(SharedString, Box<dyn Action>)> = vec![
            ("Open file…".into(), Box::new(QuickOpenFile)),
            ("Search in vault".into(), Box::new(SearchVault)),
            ("New note".into(), Box::new(NewNote)),
            ("New board".into(), Box::new(NewBoard)),
            ("New folder".into(), Box::new(NewFolder)),
            ("Save".into(), Box::new(Save)),
            ("Close tab".into(), Box::new(CloseTab)),
            ("Close other tabs".into(), Box::new(CloseOtherTabs)),
            ("Close tabs to the right".into(), Box::new(CloseTabsToRight)),
            ("Close tabs to the left".into(), Box::new(CloseTabsToLeft)),
            ("Next tab".into(), Box::new(NextTab)),
            ("Previous tab".into(), Box::new(PreviousTab)),
            ("Layout: editor only".into(), Box::new(ShowEditor)),
            ("Layout: editor and preview".into(), Box::new(ShowSplit)),
            ("Layout: preview only".into(), Box::new(ShowPreview)),
            ("Layout: cycle".into(), Box::new(CycleView)),
            ("Sidebar: files".into(), Box::new(ShowFiles)),
            ("Sidebar: links and backlinks".into(), Box::new(ShowLinks)),
            ("Sidebar: tags".into(), Box::new(ShowTags)),
            ("Sidebar: show or hide".into(), Box::new(ToggleSidebar)),
            (
                if crate::vim_note::enabled(cx) { "Vim mode: turn off" } else { "Vim mode: turn on" }.into(),
                Box::new(crate::ToggleVimMode),
            ),
            ("Switch vault…".into(), Box::new(crate::SwitchVault)),
            ("Open another vault…".into(), Box::new(OpenFolder)),
            ("Open folder in new window…".into(), Box::new(crate::OpenFolderInNewWindow)),
            ("New window".into(), Box::new(crate::NewWindow)),
            ("Shell command: install 'mdedit' command in PATH".into(), Box::new(crate::InstallCommand)),
            ("Shell command: uninstall 'mdedit' command from PATH".into(), Box::new(crate::UninstallCommand)),
            ("Close vault".into(), Box::new(CloseVault)),
            ("Quit mdedit".into(), Box::new(Quit)),
        ];
        let this = cx.entity().downgrade();
        Palette::open(commands, window, cx, move |action, window, cx| {
            // Dispatch from inside the workspace so its handlers (and the
            // app's, above it) receive the action.
            this.update(cx, |this, cx| this.focus_current(window, cx))
                .ok();
            window.dispatch_action(action, cx);
        });
    }

    /// Focuses the active note, or the workspace itself.
    fn focus_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.active.and_then(|ix| self.docs.get(ix)).cloned() {
            Some(doc) => doc.update(cx, |doc, cx| doc.focus(window, cx)),
            None => self.focus_handle.focus(window, cx),
        }
    }

    /// ⌘B: hides the sidebar, or shows it again. Focus in the sidebar (its
    /// search field) moves to the note when it hides.
    fn on_toggle_sidebar(&mut self, _: &ToggleSidebar, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_hidden = !self.sidebar_hidden;
        if self.sidebar_hidden {
            self.focus_current(window, cx);
        }
        self.persist(cx);
        cx.notify();
    }

    fn show_sidebar(&mut self, view: SidebarView, window: &mut Window, cx: &mut Context<Self>) {
        // picking a sidebar view shows the sidebar (as VS Code does)
        if self.sidebar_hidden {
            self.sidebar_hidden = false;
            self.persist(cx);
        }
        self.sidebar = view;
        if view == SidebarView::Search {
            self.search
                .update(cx, |search, cx| search.focus(window, cx));
        }
        cx.notify();
    }

    fn on_search_vault(&mut self, _: &SearchVault, window: &mut Window, cx: &mut Context<Self>) {
        self.show_sidebar(SidebarView::Search, window, cx);
    }

    fn on_show_files(&mut self, _: &ShowFiles, window: &mut Window, cx: &mut Context<Self>) {
        self.show_sidebar(SidebarView::Files, window, cx);
    }

    fn on_show_links(&mut self, _: &ShowLinks, window: &mut Window, cx: &mut Context<Self>) {
        self.show_sidebar(SidebarView::Links, window, cx);
    }

    fn on_show_tags(&mut self, _: &ShowTags, window: &mut Window, cx: &mut Context<Self>) {
        self.show_sidebar(SidebarView::Tags, window, cx);
    }

    /// The tab `step` places along, wrapping around at the ends.
    fn cycle_tab(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.docs.len() as isize;
        if n == 0 {
            return;
        }
        let at = self.active.map_or(0, |i| i as isize);
        self.activate((at + step).rem_euclid(n) as usize, window, cx);
    }

    fn on_next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        self.cycle_tab(1, window, cx);
    }

    fn on_previous_tab(&mut self, _: &PreviousTab, window: &mut Window, cx: &mut Context<Self>) {
        self.cycle_tab(-1, window, cx);
    }

    fn on_close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.active {
            self.close_tab_at(ix, window, cx);
        }
    }

    fn on_close_other_tabs(&mut self, _: &CloseOtherTabs, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.active {
            self.close_tabs_around(ix, TabsToClose::Others, window, cx);
        }
    }

    fn on_close_tabs_to_right(&mut self, _: &CloseTabsToRight, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.active {
            self.close_tabs_around(ix, TabsToClose::Right, window, cx);
        }
    }

    fn on_close_tabs_to_left(&mut self, _: &CloseTabsToLeft, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.active {
            self.close_tabs_around(ix, TabsToClose::Left, window, cx);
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
            let dragged = DraggedPath {
                path: path.to_string(),
                label: label.clone(),
            };
            let drop_target = is_folder.then(|| (path.to_string(), this.clone()));
            let accent = theme.accent;
            ListItem::new(ix)
                .pl(px(8. + 14. * entry.depth() as f32))
                .py_0p5()
                // drag a row onto a folder (or the vault's name) to move it
                .on_drag(dragged, |d, _, _, cx| {
                    cx.new(|_| DragLabel(d.label.clone()))
                })
                .when_some(drop_target, |row, (folder, ws)| {
                    row.drag_over::<DraggedPath>(move |style, _, _, _| style.bg(accent))
                        .on_drop(move |d: &DraggedPath, window, cx| {
                            ws.update(cx, |ws, cx| ws.move_into(&d.path, &folder, window, cx))
                                .ok();
                        })
                })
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
                    PopupMenuItem::new("New board")
                        .icon(IconName::Plus)
                        .on_click(act(Workspace::new_board_in)),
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
                            .id("vault-root")
                            .flex_1()
                            .rounded_sm()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.muted_foreground)
                            .truncate()
                            .child(self.vault.name().to_uppercase())
                            // a drop on the vault's name moves to the root
                            .drag_over::<DraggedPath>({
                                let accent = theme.accent;
                                move |style, _, _, _| style.bg(accent)
                            })
                            .on_drop(cx.listener(|this, d: &DraggedPath, window, cx| {
                                this.move_into(&d.path, "", window, cx)
                            })),
                    )
                    .child(
                        // the vault menu: switch to a recent vault, open another, a new window
                        Button::new("switch-vault")
                            .ghost()
                            .xsmall()
                            .icon(IconName::ChevronDown)
                            .tooltip("Switch vault (⌥⌘O)")
                            .dropdown_menu({
                                let this = cx.entity().downgrade();
                                let current = self.vault.root().to_path_buf();
                                move |mut menu: PopupMenu, _, _| {
                                    let run = |action: Box<dyn Action>| {
                                        let this = this.clone();
                                        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                                            // dispatched from the workspace, so the window's app view gets it
                                            this.update(cx, |ws, cx| ws.focus_current(window, cx)).ok();
                                            window.dispatch_action(action.boxed_clone(), cx);
                                        }
                                    };
                                    let others: Vec<_> = crate::app::recent_vaults().into_iter().filter(|p| *p != current).collect();
                                    for path in others {
                                        let label = crate::app::vault_name(&path);
                                        menu = menu.item(
                                            PopupMenuItem::new(label)
                                                .icon(IconName::Folder)
                                                .on_click(run(Box::new(crate::app::OpenVault { path, new_window: false }))),
                                        );
                                    }
                                    menu.separator()
                                        .item(PopupMenuItem::new("Open Folder…").on_click(run(Box::new(OpenFolder))))
                                        .item(PopupMenuItem::new("Open Folder in New Window…").on_click(run(Box::new(crate::OpenFolderInNewWindow))))
                                        .item(PopupMenuItem::new("New Window").on_click(run(Box::new(crate::NewWindow))))
                                }
                            }),
                    )
                    .child(
                        // a note or a board, in the folder `target_folder` picks
                        Button::new("new-file")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Plus)
                            .tooltip("New note or board")
                            .dropdown_menu({
                                let this = cx.entity().downgrade();
                                move |menu: PopupMenu, _, _| {
                                    let new = |f: fn(&mut Workspace, &mut Window, &mut Context<Workspace>)| {
                                        let this = this.clone();
                                        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                                            this.update(cx, |ws, cx| f(ws, window, cx)).ok();
                                        }
                                    };
                                    menu.item(
                                        PopupMenuItem::new("New note")
                                            .icon(IconName::Plus)
                                            .on_click(new(|ws, window, cx| ws.on_new_note(&NewNote, window, cx))),
                                    )
                                    .item(
                                        PopupMenuItem::new("New board")
                                            .icon(IconName::Plus)
                                            .on_click(new(|ws, window, cx| ws.on_new_board(&NewBoard, window, cx))),
                                    )
                                }
                            }),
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
            .child(self.render_sidebar_switch(cx))
            .child(div().flex_1().min_h_0().map(|this| match self.sidebar {
                SidebarView::Files => this.py_1().child(tree).into_any_element(),
                SidebarView::Search => this.child(self.search.clone()).into_any_element(),
                SidebarView::Links => this.child(self.render_links(cx)).into_any_element(),
                SidebarView::Tags => this.child(self.render_tags(cx)).into_any_element(),
            }))
    }

    fn render_sidebar_switch(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::assets::IconName as Lucide;
        use gpui_kit::component::Selectable as _;
        let current = self.sidebar;
        let button = |id: &'static str, icon: Lucide, tip: &'static str, view: SidebarView| {
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .tooltip(tip)
                .selected(current == view)
                .on_click(
                    cx.listener(move |this, _, window, cx| this.show_sidebar(view, window, cx)),
                )
        };
        h_flex()
            .px_2()
            .py_1()
            .gap_0p5()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(button(
                "side-files",
                Lucide::Folder,
                "Files",
                SidebarView::Files,
            ))
            .child(button(
                "side-search",
                Lucide::Search,
                "Search (⌘⇧F)",
                SidebarView::Search,
            ))
            .child(button(
                "side-links",
                Lucide::Link,
                "Links and backlinks",
                SidebarView::Links,
            ))
            .child(button("side-tags", Lucide::Hash, "Tags", SidebarView::Tags))
    }

    /// A clickable row naming a note, used by the Links and Tags panels.
    fn note_row(
        &self,
        id: impl Into<ElementId>,
        path: String,
        missing: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let name = paths::file_name(&path).trim_end_matches(".md").to_string();
        let folder = paths::parent(&path).to_string();
        h_flex()
            .id(id.into())
            .px_3()
            .py_0p5()
            .gap_1p5()
            .text_sm()
            .cursor_pointer()
            .hover(|s| s.bg(theme.accent))
            .child(div().text_color(theme.muted_foreground).child(if missing {
                IconName::Plus
            } else {
                IconName::FileText
            }))
            .child(
                div()
                    .truncate()
                    .when(missing, |d| d.italic().text_color(theme.muted_foreground))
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
            .on_click(cx.listener(move |this, _, window, cx| {
                if missing {
                    let from = this.active_path(cx).unwrap_or_default();
                    this.open_link(
                        LinkTarget::NewNote { name: path.clone() },
                        &from,
                        window,
                        cx,
                    );
                } else {
                    this.reveal(&path, cx);
                    this.open_at(&path, None, window, cx);
                }
            }))
            .into_any_element()
    }

    fn section_title(&self, title: String, cx: &App) -> AnyElement {
        div()
            .px_3()
            .pt_3()
            .pb_1()
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(cx.theme().muted_foreground)
            .child(title)
            .into_any_element()
    }

    fn hint(&self, text: &'static str, cx: &App) -> AnyElement {
        div()
            .px_3()
            .py_1()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(text)
            .into_any_element()
    }

    fn render_links(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows = Vec::new();
        match self.active_path(cx) {
            None => rows.push(self.hint("Open a note to see its links.", cx)),
            Some(_) if !self.index_ready => rows.push(self.hint("Indexing…", cx)),
            Some(path) => {
                let backlinks = self.index.backlinks(&path, &self.names);
                let (outgoing, unresolved) = self.index.outgoing(&path, &self.names);
                rows.push(self.section_title(format!("BACKLINKS ({})", backlinks.len()), cx));
                if backlinks.is_empty() {
                    rows.push(self.hint("No notes link here.", cx));
                }
                for (i, b) in backlinks.into_iter().enumerate() {
                    rows.push(self.note_row(("backlink", i), b.from, false, cx));
                }
                rows.push(self.section_title(format!("OUTGOING ({})", outgoing.len()), cx));
                if outgoing.is_empty() {
                    rows.push(self.hint("This note links nowhere.", cx));
                }
                for (i, target) in outgoing.into_iter().enumerate() {
                    rows.push(self.note_row(("outgoing", i), target, false, cx));
                }
                if !unresolved.is_empty() {
                    rows.push(
                        self.section_title(format!("NOT CREATED YET ({})", unresolved.len()), cx),
                    );
                    for (i, name) in unresolved.into_iter().enumerate() {
                        rows.push(self.note_row(("unresolved", i), name, true, cx));
                    }
                }
            }
        }
        v_flex()
            .id("links-panel")
            .size_full()
            .overflow_y_scroll()
            .pb_2()
            .children(rows)
    }

    fn render_tags(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut rows = Vec::new();
        if !self.index_ready {
            rows.push(self.hint("Indexing…", cx));
        }
        let tags = self.index.tags();
        if self.index_ready && tags.is_empty() {
            rows.push(self.hint("No #tags in this vault yet.", cx));
        }
        for (i, (tag, count)) in tags.into_iter().enumerate() {
            let open = self
                .open_tag
                .as_deref()
                .is_some_and(|t| t.eq_ignore_ascii_case(&tag));
            let toggle = tag.clone();
            rows.push(
                h_flex()
                    .id(("tag", i))
                    .px_3()
                    .py_0p5()
                    .gap_1p5()
                    .text_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.accent))
                    .child(div().text_color(theme.muted_foreground).child(if open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    }))
                    .child(div().flex_1().truncate().child(format!("#{tag}")))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(count.to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_tag = if this.open_tag.as_deref() == Some(toggle.as_str()) {
                            None
                        } else {
                            Some(toggle.clone())
                        };
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if open {
                for (j, path) in self.index.notes_with_tag(&tag).into_iter().enumerate() {
                    let row = self.note_row(("tagged", i * 10_000 + j), path, false, cx);
                    rows.push(div().pl_4().child(row).into_any_element());
                }
            }
        }
        v_flex()
            .id("tags-panel")
            .size_full()
            .overflow_y_scroll()
            .py_1()
            .children(rows)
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
            .when(
                self.active
                    .and_then(|ix| self.docs.get(ix))
                    .is_some_and(|d| d.read(cx).mode().is_some()),
                |bar| bar.suffix(self.render_view_switch(cx)),
            )
            .on_click(cx.listener(|this, ix: &usize, window, cx| this.activate(*ix, window, cx)))
            .context_menu({
                let this = cx.entity().downgrade();
                let count = self.docs.len();
                move |ix, menu: PopupMenu, _, _| {
                    let close = |which: Option<TabsToClose>| {
                        let this = this.clone();
                        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                            this.update(cx, |ws, cx| match which {
                                Some(w) => ws.close_tabs_around(ix, w, window, cx),
                                None => ws.close_tab_at(ix, window, cx),
                            })
                            .ok();
                        }
                    };
                    menu.item(PopupMenuItem::new("Close").on_click(close(None)))
                        .item(PopupMenuItem::new("Close Others").disabled(count < 2).on_click(close(Some(TabsToClose::Others))))
                        .item(PopupMenuItem::new("Close Tabs to the Right").disabled(ix + 1 >= count).on_click(close(Some(TabsToClose::Right))))
                        .item(PopupMenuItem::new("Close Tabs to the Left").disabled(ix == 0).on_click(close(Some(TabsToClose::Left))))
                }
            })
    }

    /// Editor / split / preview toggles for the active tab.
    fn render_view_switch(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::assets::IconName as Lucide;
        use gpui_kit::component::Selectable as _;
        let current = self
            .active
            .and_then(|ix| self.docs.get(ix))
            .and_then(|doc| doc.read(cx).mode());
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
            .on_action(cx.listener(Self::on_new_board))
            .on_action(cx.listener(Self::on_new_folder))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_close_other_tabs))
            .on_action(cx.listener(Self::on_close_tabs_to_right))
            .on_action(cx.listener(Self::on_close_tabs_to_left))
            .on_action(cx.listener(Self::on_next_tab))
            .on_action(cx.listener(Self::on_previous_tab))
            .on_action(cx.listener(Self::on_show_editor))
            .on_action(cx.listener(Self::on_show_split))
            .on_action(cx.listener(Self::on_show_preview))
            .on_action(cx.listener(Self::on_cycle_view))
            .on_action(cx.listener(Self::on_quick_open))
            .on_action(cx.listener(Self::on_command_palette))
            .on_action(cx.listener(Self::on_search_vault))
            .on_action(cx.listener(Self::on_show_files))
            .on_action(cx.listener(Self::on_show_links))
            .on_action(cx.listener(Self::on_show_tags))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .map(|this| {
                if self.sidebar_hidden {
                    this.child(main)
                } else {
                    this.child(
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
            })
    }
}

/// What a new board starts as: Excalidraw's empty scene.
const EMPTY_BOARD: &str =
    r#"{"type":"excalidraw","version":2,"elements":[],"appState":{},"files":{}}"#;

fn collect_files(nodes: &[Node], out: &mut Vec<String>) {
    for node in nodes {
        match &node.children {
            Some(children) => collect_files(children, out),
            None => out.push(node.path.clone()),
        }
    }
}

/// A file or folder being dragged in the tree.
struct DraggedPath {
    path: String,
    label: SharedString,
}

/// What follows the pointer while a row is dragged.
struct DragLabel(SharedString);

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_sm()
            .shadow_md()
            .child(self.0.clone())
    }
}

/// Which tabs a bulk close takes, around the tab it was asked from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TabsToClose {
    Others,
    Right,
    Left,
}

impl TabsToClose {
    fn closes(self, tab: usize, from: usize) -> bool {
        match self {
            TabsToClose::Others => tab != from,
            TabsToClose::Right => tab > from,
            TabsToClose::Left => tab < from,
        }
    }
}

#[cfg(test)]
mod tabs_to_close_tests {
    use super::TabsToClose;

    #[test]
    fn picks_around_the_tab() {
        let picked = |w: TabsToClose| (0..5).filter(|&t| w.closes(t, 2)).collect::<Vec<_>>();
        assert_eq!(picked(TabsToClose::Others), [0, 1, 3, 4]);
        assert_eq!(picked(TabsToClose::Right), [3, 4]);
        assert_eq!(picked(TabsToClose::Left), [0, 1]);
    }
}
