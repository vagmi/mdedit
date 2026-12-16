//! The context menu (`Editor::context_menu`), drawn where the right-click
//! was, kept inside the window: each item's label, the switches' checks, the
//! shortcut at the end, Delete in the theme's danger color. A pick sends its
//! action (which shuts the menu); a press outside it shuts it too.
//!
//! Differs: no keyboard in the menu (upstream's arrows and ↩).

use super::BoardView;
use crate::Input;
use crate::context_menu::MenuEntry;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub fn render(me: &BoardView, cx: &mut Context<BoardView>) -> Option<AnyElement> {
    let (at, items) = me.editor.context_menu()?;
    let theme = cx.theme().clone();
    let o = me.canvas.get().origin;
    let pos = point(o.x + px(at[0] as f32), o.y + px(at[1] as f32));
    let mut menu = div().id("board-context-menu").occlude().w(px(260.)).py_1().rounded_md().border_1()
        .border_color(theme.border).bg(theme.popover).text_color(theme.popover_foreground).shadow_lg().text_sm()
        .on_mouse_down_out(cx.listener(|this, _, _, cx| { this.editor.menu = None; cx.notify(); }));
    for (i, it) in items.into_iter().enumerate() {
        match it {
            MenuEntry::Separator => menu = menu.child(div().h(px(1.)).my_1().bg(theme.border)),
            MenuEntry::Item { label, shortcut, action, checked, danger } => {
                let row = div().id(("board-menu-item", i)).mx_1().px_2().py(px(5.)).rounded_sm().flex().items_center().gap_2().cursor_pointer()
                    .hover(|s| s.bg(theme.accent).text_color(theme.accent_foreground))
                    .when(danger, |d| d.text_color(theme.danger))
                    .child(div().w(px(12.)).flex_none().child(if checked { "✓" } else { "" }))
                    .child(div().flex_1().child(label))
                    .when_some(shortcut, |d, k| d.child(div().text_xs().text_color(theme.muted_foreground).child(k)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.send(Input::Action(action.clone()), window, cx);
                        window.focus(&this.focus, cx);
                    }));
                menu = menu.child(row);
            }
        }
    }
    Some(deferred(anchored().position(pos).snap_to_window_with_margin(px(8.)).child(menu)).with_priority(2).into_any_element())
}
