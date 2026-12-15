//! A board in a window: `cargo run -p board-editor --example board [file.excalidraw]`.
//! With a file, every change is saved to it (a second after the last one);
//! without, the board starts empty and isn't saved. `--dark` starts dark.

use board_editor::NoHost;
use board_editor::Input;
use board_editor::action::BoardAction;
use board_editor::fonts::FontStack;
use board_editor::view::{BoardEvent, BoardView, assets::Icons};
use board_model::file::BoardFile;
use gpui_kit::*;
use std::borrow::Cow;
use std::path::PathBuf;
use std::rc::Rc;

struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        match Icons.load(path)? { Some(b) => Ok(Some(b)), None => gpui_kit::assets::Assets.load(path) }
    }
    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        let mut all = gpui_kit::assets::Assets.list(path)?;
        all.extend(Icons.list(path)?);
        Ok(all)
    }
}

struct Demo {
    board: Entity<BoardView>,
    path: Option<PathBuf>,
    save: Option<Task<()>>,
    _sub: Subscription,
}

impl Demo {
    fn save_soon(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else { return };
        self.save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(1000)).await;
            let _ = this.update(cx, |this, cx| {
                let json = this.board.read(cx).file().file_json();
                if let Err(e) = std::fs::write(&path, json) { eprintln!("saving {}: {e}", path.display()); }
            });
        }));
    }
}

impl Render for Demo {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // the Edit menu runs the board's own actions (the keys go to the board directly)
        let run = |a: BoardAction| move |this: &mut Demo, window: &mut Window, cx: &mut Context<Demo>| {
            this.board.update(cx, |b, cx| b.send(Input::Action(a.clone()), window, cx));
        };
        let (copy, cut, paste, all) = (run(BoardAction::Copy), run(BoardAction::Cut), run(BoardAction::Paste), run(BoardAction::SelectAll));
        div().size_full()
            .on_action(cx.listener(move |this, _: &Copy, window, cx| copy(this, window, cx)))
            .on_action(cx.listener(move |this, _: &Cut, window, cx| cut(this, window, cx)))
            .on_action(cx.listener(move |this, _: &Paste, window, cx| paste(this, window, cx)))
            .on_action(cx.listener(move |this, _: &SelectAll, window, cx| all(this, window, cx)))
            .child(self.board.clone())
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dark = args.iter().any(|a| a == "--dark");
    let path = args.iter().find(|a| !a.starts_with("--")).map(PathBuf::from);
    let file = match &path {
        Some(p) if p.exists() => {
            let text = std::fs::read_to_string(p).expect("read the board");
            BoardFile::from_file(&text).expect("a .excalidraw file")
        }
        _ => BoardFile::from_file(r#"{"type":"excalidraw","version":2,"elements":[],"appState":{},"files":{}}"#).expect("empty board"),
    };
    gpui_kit::application().with_assets(Assets).run(move |cx| {
        gpui_kit::init(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.set_menus(vec![
            Menu::new("Board").items([MenuItem::action("Quit", Quit)]),
            Menu::new("Edit").items([MenuItem::action("Cut", Cut), MenuItem::action("Copy", Copy), MenuItem::action("Paste", Paste), MenuItem::action("Select All", SelectAll)]),
        ]);
        let opts = WindowOptions { window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1280.), px(820.)), cx))), ..Default::default() };
        gpui_kit::open_window(opts, cx, move |window, cx| {
            let fonts = Rc::new(FontStack::new());
            let board = cx.new(|cx| {
                let mut b = BoardView::new(file, fonts, Rc::new(NoHost), cx);
                b.set_dark(dark, cx);
                b
            });
            let fh = board.read(cx).focus_handle().clone();
            window.focus(&fh, cx);
            cx.new(|cx| {
                let sub = cx.subscribe(&board, |this: &mut Demo, _, ev: &BoardEvent, cx| match ev {
                    BoardEvent::Changed => this.save_soon(cx),
                    BoardEvent::OpenLink(l) => cx.open_url(l),
                    BoardEvent::Exit | BoardEvent::Request(_) => {}
                });
                Demo { board, path, save: None, _sub: sub }
            })
        }).detach_and_log_err(cx);
        cx.activate(true);
    });
}

gpui_kit::actions!(board_demo, [Quit, Copy, Cut, Paste, SelectAll]);
