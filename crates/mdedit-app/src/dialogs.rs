//! Small modal helpers: ask for a name, confirm a deletion.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{WindowExt as _, v_flex};
use gpui_kit::*;

type Submit = Rc<dyn Fn(String, &mut Window, &mut App) -> anyhow::Result<()>>;

/// Opens a dialog with one text field. `on_submit` runs on OK or Enter; if it
/// fails the error is shown and the dialog stays open.
pub fn prompt_text(
    window: &mut Window,
    cx: &mut App,
    title: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    initial: impl Into<SharedString>,
    ok_label: impl Into<SharedString>,
    on_submit: impl Fn(String, &mut Window, &mut App) -> anyhow::Result<()> + 'static,
) {
    let title: SharedString = title.into();
    let hint: SharedString = hint.into();
    let ok_label: SharedString = ok_label.into();
    let initial: SharedString = initial.into();
    let input = cx.new(|cx| InputState::new(window, cx).default_value(initial.clone()));

    let on_submit: Submit = Rc::new(on_submit);
    let submit = {
        let input = input.clone();
        Rc::new(move |window: &mut Window, cx: &mut App| {
            let value = input.read(cx).value().to_string();
            match on_submit(value, window, cx) {
                Ok(()) => window.close_dialog(cx),
                Err(err) => window.push_notification(Notification::error(format!("{err:#}")), cx),
            }
        })
    };

    let enter = submit.clone();
    let subscription = window.subscribe(&input, cx, move |_, event: &InputEvent, window, cx| {
        if matches!(event, InputEvent::PressEnter { .. }) {
            enter(window, cx);
        }
    });

    // Select the stem (not the extension) so typing replaces the name.
    input.update(cx, |state, cx| {
        state.focus(window, cx);
        let text = state.value();
        let end = text.rfind('.').filter(|&i| i > 0).unwrap_or(text.len());
        let start = text[..end].rfind('/').map(|i| i + 1).unwrap_or(0);
        state.set_selected_range(start..end, cx);
    });

    let subscription = Rc::new(subscription);
    window.open_dialog(cx, move |dialog, _, _| {
        let _keep_alive = &subscription;
        let ok = submit.clone();
        dialog
            .title(title.clone())
            .w(px(440.))
            .child(
                v_flex()
                    .gap_2()
                    .child(div().text_sm().child(hint.clone()))
                    .child(Input::new(&input)),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("cancel")
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("ok")
                            .primary()
                            .label(ok_label.clone())
                            .on_click(move |_, window, cx| ok(window, cx)),
                    ),
            )
    });
}

/// Asks before moving `what` to the trash.
pub fn confirm_trash(
    window: &mut Window,
    cx: &mut App,
    what: String,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
) {
    let on_confirm = Rc::new(on_confirm);
    window.open_alert_dialog(cx, move |alert, _, _| {
        let on_confirm = on_confirm.clone();
        alert
            .title(format!("Move “{what}” to the trash?"))
            .description("You can restore it from the system trash.")
            .ok_text("Move to Trash")
            .show_cancel(true)
            .on_ok(move |_, window, cx| {
                on_confirm(window, cx);
                true
            })
    });
}
