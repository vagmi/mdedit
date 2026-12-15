//! The headless board editor, after Excalidraw's `components/App.tsx` (from
//! quiet-md's `BoardView`, its gpui parts taken out): the live scene, the
//! store and history, and the in-gesture state upstream keeps in
//! `appState`. A host feeds it `Input` (pointer, keys, text, actions) and
//! applies the `Effects` it answers with; `canvas` routes the pointer to the
//! active tool (`tools/*`), `keys` maps keys to actions, `run` runs them.
//!
//! Every change follows upstream's commit cycle: change the scene / app
//! state, then `commit` with the action's `CaptureUpdateAction` (None: an
//! in-gesture step, `Eventually`), which records undo history and, when the
//! elements changed, reports `Effects::changed` so the host saves.
//!
//! Coordinates in `Input` are canvas pixels (from the canvas's top-left).

use crate::action::{BoardAction, Tool};
use crate::canvas::{Gesture, Mods};
use crate::text_editor::TextEditing;
use crate::tools;
use board_model::actions;
use board_model::app_state::{AppState, SelectedLinearElement, ToolType};
use board_model::file::BoardFile;
use board_model::flowchart::{FlowChartCreator, FlowChartNavigator};
use board_model::history::{CaptureUpdateAction, History, Store};
use board_model::linear::{LinearElementEditor, SuggestedBinding};
use board_model::scene::Scene;
use board_model::snapping::SnapLine;
use board_model::text_measure::Measure;
use board_model::types::{Element, FileData};
use board_model::viewport::{self, Canvas, Viewport};
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// What the pointer should look like (`App.cursor.ts`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Arrow,
    Crosshair,
    OpenHand,
    ClosedHand,
    PointingHand,
    IBeam,
    Move,
    ResizeUpDown,
    ResizeLeftRight,
    ResizeUpLeftDownRight,
    ResizeUpRightDownLeft,
    /// The host draws the eraser's ring instead (`Editor::eraser_ring`).
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button { Left, Middle, Right }

/// What the host tells the editor.
#[derive(Clone, Debug)]
pub enum Input {
    /// The canvas's size in px.
    Resize { width: f64, height: f64 },
    /// `clicks`: 2 for the second press of a double click. `pressure` as the
    /// DOM's `PointerEvent.pressure`: 0.5 for a mouse with a button down (the
    /// stroke's pressure is simulated), a pen's own, 0 for none.
    PointerDown { at: [f64; 2], button: Button, mods: Mods, clicks: usize, pressure: f32 },
    /// `pressed`: a button is held (a drag); none: hover.
    PointerMove { at: [f64; 2], mods: Mods, pressed: bool, pressure: f32 },
    PointerUp { at: [f64; 2], button: Button, mods: Mods },
    /// Scroll deltas in px, DOM direction (positive: content moves up / left).
    Wheel { at: [f64; 2], delta: [f64; 2], mods: Mods },
    /// A trackpad pinch: the magnification change.
    Pinch { at: [f64; 2], delta: f64 },
    /// The pressure changed without a move (a trackpad's force reading).
    Pressure(f32),
    /// A key, as the DOM's `KeyboardEvent.key` lower-cased for letters
    /// ("a", "1", "escape", "enter", "arrowleft", "delete", " ", …).
    KeyDown { key: String, mods: Mods },
    KeyUp { key: String, mods: Mods },
    /// The modifiers changed with no key.
    Modifiers(Mods),
    /// The text field's content and selection (bytes) changed.
    TextChanged { value: String, selection: std::ops::Range<usize> },
    /// Tab / ⇧Tab in the text field.
    TextIndent { outdent: bool },
    /// Escape / ⌘Enter in the text field (`via_keyboard`), or the field lost focus.
    TextSubmit { via_keyboard: bool },
    /// A toolbar, menu or palette action.
    Action(BoardAction),
    /// The clipboard, after `HostRequest::ReadClipboard` (or a paste the
    /// host handles itself): `plain` for ⇧⌘V.
    Paste { data: ClipboardData, plain: bool },
    /// Files dropped on the canvas: (name, bytes).
    Drop { at: [f64; 2], files: Vec<(String, Vec<u8>)> },
    /// Pictures picked for the image tool: (name, bytes).
    InsertImages(Vec<(String, Vec<u8>)>),
}

/// What a paste or copy carries.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClipboardData {
    /// `text/plain` (or Excalidraw's clipboard JSON).
    pub text: Option<String>,
    /// `text/html`, read for pasted tables and links.
    pub html: Option<String>,
    /// Picture files: (media type, bytes).
    pub files: Vec<(String, Vec<u8>)>,
    /// A copy as PNG: the SVG for the host to rasterize at 2×, and the scene
    /// JSON to embed in it (`board_model::encode::encode_png_metadata`).
    pub png_svg: Option<(String, String)>,
}

/// What the editor asks of the host beyond drawing.
#[derive(Clone, Debug, PartialEq)]
pub enum HostRequest {
    /// Read the clipboard and send it back as `Input::Paste` (`plain`: ⇧⌘V).
    ReadClipboard { plain: bool },
    /// An action whose dialog or panel is the host's: the link editor, the
    /// library, export, saving and loading, the app's theme.
    Action(BoardAction),
    /// A pasted spreadsheet, for the charts dialog.
    Charts(String),
}

/// What the host does after an input.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Effects {
    /// Something shows differently: paint again.
    pub redraw: bool,
    /// The elements (or what a file keeps) changed: save.
    pub changed: bool,
    /// The text editor opened, moved, changed or closed (`Editor::text`).
    pub text_editor: bool,
    /// Write this to the clipboard.
    pub clipboard: Option<ClipboardData>,
    /// A note for the user (upstream's toast / error message).
    pub toast: Option<String>,
    /// Follow a link out of the board.
    pub open_link: Option<String>,
    /// Ask the user for pictures to insert (the image tool): send them back
    /// as `Input::InsertImages`.
    pub pick_images: bool,
    pub request: Option<HostRequest>,
    /// Esc with nothing left to cancel, or the board closed.
    pub close: bool,
}

/// What an embedding app provides.
pub trait BoardHost {
    /// Last-used styles and tools to start a board with (`prefs`).
    fn load_prefs(&self, _app: &mut AppState) {}
    fn store_prefs(&self, _app: &AppState) {}
}

/// A host with nothing to give (tests, headless use).
pub struct NoHost;
impl BoardHost for NoHost {}

/// Elbow routing (the model's default) plus arrow labels laid out with our
/// measurer: the hooks every model call that moves arrows gets.
pub struct Hooks<'a>(pub &'a dyn Measure);
impl board_model::binding::BindingHooks for Hooks<'_> {
    fn handle_bind_text_resize(&self, arrow_id: &str, store: &mut dyn board_model::binding::BindingStore) {
        board_model::text::handle_bind_text_resize(store, arrow_id, self.0, None, false, false, false)
    }
}

/// What the linear editor reads from the app (with our hooks).
pub(crate) fn lctx<'a>(app: &AppState, hooks: &'a Hooks<'a>, new: bool) -> board_model::linear::LinearCtx<'a> {
    board_model::linear::LinearCtx { hooks, ..board_model::linear::LinearCtx::from_app(app, new) }
}

pub struct Editor {
    /// The live scene, deleted elements included (history needs them).
    pub scene: Scene,
    pub files: BTreeMap<String, FileData>,
    /// Tool, selection, viewport, defaults for new elements.
    pub app: AppState,
    pub(crate) store: Store,
    pub(crate) history: History,
    pub(crate) m: Rc<dyn Measure>,
    pub(crate) host: Rc<dyn BoardHost>,
    /// The canvas's size (px).
    pub(crate) size: [f64; 2],
    pub(crate) gesture: Option<Gesture>,
    /// Space held: dragging pans.
    pub(crate) space: bool,
    /// Arrow keys moved the selection since they last came up.
    pub(crate) nudged: bool,
    /// The selected line's editor (`appState.selectedLinearElement` in full).
    pub(crate) linear: Option<LinearElementEditor>,
    /// `multiElement`: the line or arrow being drawn click by click.
    pub(crate) multi: Option<String>,
    pub(crate) suggested: Option<SuggestedBinding>,
    pub(crate) snap_lines: Vec<SnapLine>,
    /// `originSnapOffset`: where the hover snapped a new element's start to.
    pub(crate) origin_snap_offset: Option<[f64; 2]>,
    pub text: Option<TextEditing>,
    /// What a text-tool click would act on (`appState.textToolHover`).
    pub(crate) text_tool_hover: Option<board_model::text_tool::TextToolHover>,
    /// The elements as they were when the font list opened, and whether a
    /// hovered font is being previewed.
    pub(crate) font_cache: Option<Vec<Element>>,
    pub(crate) font_previewing: bool,
    /// The cursor the pointer position asks for.
    pub(crate) hover_cursor: Cursor,
    /// The last pointer position (canvas px).
    pub(crate) pointer: [f64; 2],
    /// The context menu: where, and whether it's for the selection.
    pub menu: Option<([f64; 2], bool)>,
    pub help: bool,
    /// ⌥⌘C's elements.
    pub(crate) copied_styles: Vec<Element>,
    pub(crate) flowchart: FlowChartCreator,
    pub(crate) navigator: FlowChartNavigator,
    /// Elements drawn faded (about to be erased).
    pub faded: FxHashMap<String, f32>,
    /// What `changed` last reported.
    saved: u64,
    /// A panel slider is being dragged: its steps are captured as one.
    slider: bool,
    /// Bounds cache for hit tests: id → (version, nonce, padded AABB).
    pub(crate) aabbs: RefCell<FxHashMap<String, (i64, i64, [f64; 4])>>,
    pub(crate) hits: RefCell<crate::canvas::HitIndex>,
    /// W's memory of the containers an unwrap removed.
    pub(crate) wrap: actions::WrapMemory,
    /// The laser's trails and their outlines this frame (scene).
    pub(crate) laser: board_model::laser::LaserTrails,
    pub laser_paths: Vec<Vec<[f64; 2]>>,
    /// The pen's last pressure while a stroke is drawn.
    pub(crate) pressure: Option<f32>,
    /// What the current input asks of the host.
    pub(crate) fx: Effects,
    /// The time of the current input (ms).
    pub(crate) now: f64,
    /// The shape-switch popup's cache (`convertElementTypePopupAtom`).
    pub(crate) convert_cache: Option<actions::ConversionCache>,
    /// The paste-as-one-element hint showed (`PLAIN_PASTE_TOAST_SHOWN`).
    pub(crate) plain_paste_hinted: bool,
}

impl Editor {
    pub fn new(file: BoardFile, m: Rc<dyn Measure>, host: Rc<dyn BoardHost>) -> Editor {
        let mut app = AppState::default();
        app.apply_exported(&file.app);
        host.load_prefs(&mut app);
        let mut e = Editor {
            scene: Scene::new(file.elements), files: file.files, app, store: Store::new(), history: History::new(), m, host,
            size: [1024., 768.], gesture: None, space: false, nudged: false, linear: None, multi: None, suggested: None, snap_lines: vec![],
            origin_snap_offset: None, text: None, text_tool_hover: None, font_cache: None, font_previewing: false, hover_cursor: Cursor::Arrow,
            pointer: [0., 0.], menu: None, help: false, copied_styles: vec![], flowchart: FlowChartCreator::default(), navigator: FlowChartNavigator::default(),
            faded: FxHashMap::default(), saved: 0, slider: false, aabbs: RefCell::default(), hits: RefCell::default(), wrap: Default::default(),
            laser: Default::default(), laser_paths: vec![], pressure: None, fx: Effects::default(), now: 0., convert_cache: None, plain_paste_hinted: false,
        };
        // the loaded scene is the baseline, not an undoable step
        e.store.schedule_action(CaptureUpdateAction::Never);
        let _ = e.store.commit(Some(e.scene.elements_including_deleted()), Some(&e.app));
        e.saved = e.scene_version();
        e
    }

    /// One input, at `now_ms`.
    pub fn handle(&mut self, input: Input, now_ms: f64) -> Effects {
        self.now = now_ms;
        self.fx = Effects::default();
        crate::canvas::handle(self, input);
        crate::text_editor::restyle(self);
        // upstream commits the store after every render (`componentDidUpdate`):
        // a capture scheduled on the way (a line's next point on hover) is
        // recorded now, and other changes are folded into the snapshot
        if self.fx.redraw || self.store.has_scheduled() { self.commit(None); }
        std::mem::take(&mut self.fx)
    }

    // ---- what the host reads

    pub fn scene(&self) -> &Scene { &self.scene }
    pub fn app_state(&self) -> &AppState { &self.app }
    pub fn tool(&self) -> Tool { tool_of(self.app.active_tool.ty) }
    pub fn tool_locked(&self) -> bool { self.app.active_tool.locked }
    pub fn cursor(&self) -> Cursor { crate::canvas::cursor(self) }
    /// The scene in z-order, deleted elements included.
    pub fn elements(&self) -> &[Element] { self.scene.elements_including_deleted() }
    pub fn can_undo(&self) -> bool { !self.history.is_undo_stack_empty() }
    pub fn can_redo(&self) -> bool { !self.history.is_redo_stack_empty() }
    pub fn undo_depth(&self) -> usize { self.history.undo_stack.len() }
    pub fn redo_depth(&self) -> usize { self.history.redo_stack.len() }
    pub fn snap_lines(&self) -> &[SnapLine] { &self.snap_lines }
    /// In the middle of something a scene from outside would pull from under it.
    pub fn busy(&self) -> bool { self.gesture.is_some() || self.text.is_some() || self.multi.is_some() || self.slider }

    /// `getSelectedElements` (default options), in scene order.
    pub fn selected_elements(&self) -> Vec<&Element> {
        let all = self.scene.elements_including_deleted();
        let mut idx: Vec<usize> = self.app.selected_element_ids.iter().filter_map(|id| self.scene.get_element_index(id)).filter(|&i| !all[i].is_deleted).collect();
        idx.sort_unstable();
        idx.into_iter().map(|i| &all[i]).collect()
    }

    /// The board as it is now: what a save writes.
    pub fn file(&self) -> BoardFile {
        let elements: Vec<Element> = self.scene.non_deleted_elements().cloned().collect();
        let used: rustc_hash::FxHashSet<&str> = elements.iter().filter_map(|e| e.image().and_then(|i| i.file_id.as_deref())).collect();
        let files = self.files.iter().filter(|(k, _)| used.contains(k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
        BoardFile { elements, files, app: self.app.for_export() }
    }

    /// The file changed outside: its scene comes in as upstream takes a
    /// collaborator's (`updateScene` with `CaptureUpdateAction.NEVER`): not an
    /// undo step, nothing saved, the viewport, tool and what is still selected
    /// left as they were.
    pub fn reload(&mut self, file: &BoardFile) -> Effects {
        self.fx = Effects::default();
        let came: rustc_hash::FxHashSet<&str> = file.elements.iter().map(|e| e.id.as_str()).collect();
        let gone = self.scene.elements_including_deleted().iter().filter(|e| e.is_deleted && !came.contains(e.id.as_str())).cloned();
        let elements: Vec<Element> = file.elements.iter().cloned().chain(gone).collect();
        self.scene.replace_all_elements(elements);
        self.files.extend(file.files.iter().map(|(k, v)| (k.clone(), v.clone())));
        self.app.apply_exported(&file.app);
        let here: rustc_hash::FxHashSet<String> = self.scene.non_deleted_elements().map(|e| e.id.clone()).collect();
        self.app.selected_element_ids.retain(|id| here.contains(id));
        if self.app.selected_element_ids.is_empty() { self.app.selected_group_ids.clear(); self.app.editing_group_id = None; }
        self.sync_linear();
        self.menu = None;
        self.aabbs.borrow_mut().clear();
        *self.hits.borrow_mut() = crate::canvas::HitIndex::default();
        self.store.schedule_action(CaptureUpdateAction::Never);
        let _ = self.store.commit(Some(self.scene.elements_including_deleted()), Some(&self.app));
        self.saved = self.scene_version();
        self.fx.redraw = true;
        std::mem::take(&mut self.fx)
    }

    /// Something animates (the laser's trail): call `frame` each display frame.
    pub fn animating(&self) -> bool { self.laser.is_active() }

    /// A display frame at `now_ms`: the laser's trail outlines.
    pub fn frame(&mut self, now_ms: f64) { crate::tools::laser::tick(self, now_ms) }

    /// The eraser ring's screen radius while the eraser is the pointer.
    pub fn eraser_ring(&self) -> Option<f64> { (self.cursor() == Cursor::None).then(|| (2.25 * self.app.zoom).max(5.)) }

    // ---- state helpers

    pub fn viewport(&self) -> Viewport { self.app.viewport() }

    pub(crate) fn canvas(&self) -> Canvas { Canvas { offset_left: 0., offset_top: 0., width: self.size[0], height: self.size[1] } }

    /// A canvas position in scene coordinates.
    pub(crate) fn scene_point(&self, p: [f64; 2]) -> [f64; 2] { viewport::viewport_coords_to_scene_coords(p, self.viewport(), self.canvas()) }

    pub(crate) fn set_viewport(&mut self, v: Viewport) {
        if v != self.viewport() {
            self.app.set_viewport(v);
            if let Some(t) = &mut self.text { t.restyle = true; }
            self.fx.redraw = true;
        }
    }

    /// The selection's line editor follows `app.selected_linear_element`.
    pub(crate) fn sync_linear(&mut self) {
        match &self.app.selected_linear_element {
            None => self.linear = None,
            Some(s) => {
                if self.linear.as_ref().is_none_or(|l| l.element_id != s.element_id) {
                    self.linear = LinearElementEditor::new(&s.element_id, &mut self.scene, s.is_editing);
                }
                if let Some(l) = &mut self.linear { l.is_editing = s.is_editing; }
                if self.linear.is_none() { self.app.selected_linear_element = None; }
            }
        }
    }

    pub(crate) fn set_linear(&mut self, l: Option<LinearElementEditor>) {
        self.app.selected_linear_element = l.as_ref().map(|l| SelectedLinearElement { element_id: l.element_id.clone(), is_editing: l.is_editing });
        self.linear = l;
    }

    pub(crate) fn clear_selection(&mut self) {
        self.app.selected_element_ids.clear();
        self.app.selected_group_ids.clear();
        self.app.editing_group_id = None;
    }

    /// Applies an action's result and records it (`syncActionResult`).
    pub(crate) fn apply(&mut self, r: actions::ActionResult) {
        if let Some(els) = r.elements { self.scene.replace_all_elements(els); }
        if let Some(a) = r.app_state {
            let vp = self.viewport();
            self.app = a;
            if self.viewport() != vp && let Some(t) = &mut self.text { t.restyle = true; }
        }
        self.sync_linear();
        self.commit(Some(r.capture_update));
    }

    /// Upstream's store commit after a state update: `action` scheduled
    /// (None: `Eventually`), increments recorded, a save asked for when the
    /// elements changed.
    pub(crate) fn commit(&mut self, action: Option<CaptureUpdateAction>) {
        if let Some(a) = action { self.store.schedule_action(a); }
        let incs = self.store.commit(Some(self.scene.elements_including_deleted()), Some(&self.app));
        self.history.record_increments(&incs);
        // another selection: W makes new containers again
        self.wrap.observe(&self.app.selected_element_ids);
        let v = self.scene_version();
        if v != self.saved {
            self.saved = v;
            self.fx.changed = true;
        }
        self.fx.redraw = true;
    }

    /// What a save writes changed: an element, the files, or the canvas
    /// state a file carries.
    fn scene_version(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let els = self.scene.elements_including_deleted();
        let n = els.iter().fold(els.len() as u64 ^ (self.files.len() as u64) << 40, |n, e| n.wrapping_mul(31).wrapping_add(e.version as u64 ^ (e.version_nonce as u64) << 1 ^ e.is_deleted as u64));
        let a = &self.app;
        let mut h = rustc_hash::FxHasher::default();
        (&a.view_background_color, a.grid_size.to_bits(), a.grid_step.to_bits(), a.grid_mode_enabled, &a.locked_multi_selections).hash(&mut h);
        n ^ h.finish().rotate_left(17)
    }

    /// `insertNewElements`: on top, but a frame's children (chunks of
    /// consecutive elements with one `frameId`) just above its highest child,
    /// else just below the frame (`getFrameChildrenInsertionIndex`).
    pub(crate) fn insert_new_elements(&mut self, elements: Vec<Element>) {
        let mut chunks: Vec<Vec<Element>> = vec![];
        for e in elements {
            match chunks.last_mut() {
                Some(c) if c[0].frame_id == e.frame_id => c.push(e),
                _ => chunks.push(vec![e]),
            }
        }
        for chunk in chunks {
            let index = chunk[0].frame_id.as_deref().and_then(|f| {
                let all: Vec<&Element> = self.scene.elements_including_deleted().iter().collect();
                board_model::frame::get_frame_children_insertion_index(&all, f)
            });
            self.scene.insert_elements_at_index(chunk, index);
        }
    }

    /// `insertNewElement`: `insert_new_elements` of one, its frame highlighted.
    pub(crate) fn insert_new_element(&mut self, e: Element) {
        let frame = e.frame_id.clone().filter(|f| self.scene.get_non_deleted_element(f).is_some_and(|f| f.is_frame_like()));
        self.insert_new_elements(vec![e]);
        self.app.frame_to_highlight = frame;
    }

    /// Ends what's pending before another action: text editing, a line
    /// drawn click by click.
    pub(crate) fn finish_pending(&mut self) {
        if self.text.is_some() { crate::text_editor::submit(self, false); }
        if self.multi.is_some() { tools::linear::finalize(self); }
    }

    /// The font list opened: hovering a family previews it (`preview_font`)
    /// against the elements as they are now (upstream's `cachedElements`).
    pub fn font_list_opened(&mut self) { self.font_cache = Some(self.scene.elements_including_deleted().to_vec()); }

    /// The font list's hover: `Some` previews the family on the selection
    /// (uncaptured), `None` goes back to the elements as they were.
    pub fn preview_font(&mut self, family: Option<u32>) -> Effects {
        self.fx = Effects::default();
        crate::run::font_preview(self, family);
        std::mem::take(&mut self.fx)
    }

    /// The font list closed: a preview left goes.
    pub fn font_list_closed(&mut self) -> Effects {
        self.fx = Effects::default();
        crate::run::font_restore(self);
        self.font_cache = None;
        std::mem::take(&mut self.fx)
    }

    /// A slider drag starts: until `end_slider`, its steps aren't undo steps.
    pub fn begin_slider(&mut self) { self.slider = true; }
    pub fn sliding(&self) -> bool { self.slider }
    /// The slider released: the drag's change becomes one undo step.
    pub fn end_slider(&mut self) -> Effects {
        self.fx = Effects::default();
        if std::mem::replace(&mut self.slider, false) {
            self.store.schedule_capture();
            self.commit(None);
        }
        std::mem::take(&mut self.fx)
    }

    /// `setActiveTool`: other tools than selection / lasso clear the
    /// selection; the image tool asks for files and goes back.
    pub(crate) fn set_tool(&mut self, t: Tool) {
        self.finish_pending();
        let ty = tool_type(t);
        let toggle = matches!(ty, ToolType::Hand | ToolType::Eraser);
        let mut next = actions::update_active_tool(&self.app, ty);
        if toggle && self.app.active_tool.ty != ty { next.last_active_tool = Some(self.app.active_tool.ty); }
        if !toggle { next.last_active_tool = None; }
        if !matches!(ty, ToolType::Arrow | ToolType::Line) { self.suggested = None; }
        if !matches!(ty, ToolType::Selection | ToolType::Lasso) { self.set_linear(None); }
        self.snap_lines.clear();
        self.origin_snap_offset = None;
        self.app.frame_to_highlight = None;
        self.app.active_tool = next;
        if !matches!(ty, ToolType::Selection) {
            self.clear_selection();
            self.multi = None;
        }
        if ty == ToolType::FreeDraw { self.store.schedule_capture(); }
        self.commit(None);
        if ty == ToolType::Image { self.fx.pick_images = true; }
    }

    /// The tool bar picks a tool (`setActiveTool`).
    pub fn pick_tool(&mut self, t: Tool) -> Effects {
        self.fx = Effects::default();
        self.set_tool(t);
        std::mem::take(&mut self.fx)
    }

    /// `run`: one user action (toolbar, panel, menu or shortcut).
    pub(crate) fn run(&mut self, a: BoardAction) { crate::run::run(self, a) }

    /// `actionZoomToFit` (⇧1); an empty board goes back to 100% at the origin.
    pub(crate) fn zoom_to_fit(&mut self) {
        let r = actions::action_zoom_to_fit(self.scene.elements_including_deleted(), &self.app, self.canvas(), Some(FIT_OFFSETS), None);
        match r.app_state {
            Some(a) if self.scene.non_deleted_len() > 0 => self.set_viewport(a.viewport()),
            _ => self.set_viewport(Viewport { scroll_x: self.canvas().width / 2., scroll_y: self.canvas().height / 2., zoom: 1. }),
        }
    }
    pub(crate) fn zoom_in(&mut self) { let v = viewport::zoom_in(self.viewport(), self.canvas(), None, None); self.set_viewport(v); }
    pub(crate) fn zoom_out(&mut self) { let v = viewport::zoom_out(self.viewport(), self.canvas(), None, None); self.set_viewport(v); }
    pub(crate) fn reset_zoom(&mut self) { let v = viewport::reset_zoom(self.viewport(), self.canvas(), None, None); self.set_viewport(v); }

    pub(crate) fn close(&mut self) {
        self.finish_pending();
        self.fx.close = true;
    }
}

/// Room the chrome takes from the canvas edges when fitting (screen px).
pub const FIT_OFFSETS: viewport::Offsets = viewport::Offsets { top: 16. + 44. + 24., right: 24., bottom: 24., left: 24. };

pub(crate) fn tool_type(t: Tool) -> ToolType {
    match t {
        Tool::Selection => ToolType::Selection, Tool::Lasso => ToolType::Lasso, Tool::Hand => ToolType::Hand, Tool::Rectangle => ToolType::Rectangle,
        Tool::Diamond => ToolType::Diamond, Tool::Ellipse => ToolType::Ellipse, Tool::Arrow => ToolType::Arrow, Tool::Line => ToolType::Line,
        Tool::FreeDraw => ToolType::FreeDraw, Tool::Text => ToolType::Text, Tool::Image => ToolType::Image, Tool::Eraser => ToolType::Eraser,
        Tool::Frame => ToolType::Frame, Tool::StickyNote => ToolType::StickyNote,
        Tool::Embeddable => ToolType::Embeddable, Tool::Autoshape => ToolType::Autoshape, Tool::Laser => ToolType::Laser, Tool::BucketFill => ToolType::BucketFill,
    }
}

pub(crate) fn tool_of(t: ToolType) -> Tool {
    match t {
        ToolType::Lasso => Tool::Lasso, ToolType::Hand => Tool::Hand, ToolType::Rectangle => Tool::Rectangle, ToolType::Diamond => Tool::Diamond,
        ToolType::Ellipse => Tool::Ellipse, ToolType::Arrow => Tool::Arrow, ToolType::Line => Tool::Line, ToolType::FreeDraw => Tool::FreeDraw,
        ToolType::Text => Tool::Text, ToolType::Image => Tool::Image, ToolType::Eraser => Tool::Eraser, ToolType::Frame | ToolType::MagicFrame => Tool::Frame,
        ToolType::StickyNote => Tool::StickyNote, ToolType::Embeddable => Tool::Embeddable, ToolType::Autoshape => Tool::Autoshape, ToolType::Laser => Tool::Laser, ToolType::BucketFill => Tool::BucketFill, _ => Tool::Selection,
    }
}
