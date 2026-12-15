//! The command palette (⌘P / ⌘⇧P): every app command, searchable, with its
//! shortcut.

use std::rc::Rc;

use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{WindowExt as _, h_flex};
use gpui_kit::*;

type OnRun = Rc<dyn Fn(Box<dyn Action>, &mut Window, &mut App)>;

pub struct Palette {
    state: Entity<CommandState>,
    commands: Rc<Vec<(SharedString, Box<dyn Action>)>>,
    on_run: OnRun,
}

impl Palette {
    /// Opens the palette as a dialog. `on_run` gets the chosen command's
    /// action once the palette has closed.
    pub fn open(
        commands: Vec<(SharedString, Box<dyn Action>)>,
        window: &mut Window,
        cx: &mut App,
        on_run: impl Fn(Box<dyn Action>, &mut Window, &mut App) + 'static,
    ) {
        let state = cx.new(|cx| CommandState::new(window, cx));
        let view = cx.new(|_| Self {
            state: state.clone(),
            commands: Rc::new(commands),
            on_run: Rc::new(on_run),
        });
        state.update(cx, |state, cx| state.focus(window, cx));
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .w(px(560.))
                .p_0()
                .close_button(false)
                .child(view.clone())
        });
    }
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let items = self.commands.iter().map(|(label, action)| {
            let label = label.clone();
            let action = action.boxed_clone();
            CommandItem::new()
                .label(label.clone())
                .child(move |window, _| {
                    h_flex()
                        .w_full()
                        .justify_between()
                        .child(label.clone())
                        .children(Kbd::global_binding_for_action(action.as_ref(), window))
                })
        });
        let commands = self.commands.clone();
        let on_run = self.on_run.clone();
        Command::new(&self.state)
            .bordered(false)
            .max_h(px(400.))
            .placeholder("Type a command…")
            .items(items)
            .on_confirm(move |ix, window, cx| {
                let Some((_, action)) = commands.get(ix.row) else {
                    return;
                };
                let action = action.boxed_clone();
                window.close_dialog(cx);
                let on_run = on_run.clone();
                window.defer(cx, move |window, cx| on_run(action, window, cx));
            })
            .on_cancel(|window, cx| window.close_dialog(cx))
    }
}
