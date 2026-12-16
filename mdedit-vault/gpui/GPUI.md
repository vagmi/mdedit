---
tags: [gpui, rust, ui]
version: "0.3.0"
---

# GPUI

Zed's GPU-accelerated UI framework. mdedit uses the **stock 0.3.0** from
crates.io, not a patched fork: see [[Excalidraw in mdedit#Why stock gpui]].

## Ideas

- **Entities** hold state; `cx.new(|cx| …)` makes one, `entity.update(cx, …)`
  changes it, `cx.notify()` asks for a repaint.
- **Elements** are rebuilt each frame by `Render::render`: `div()`, `svg()`,
  `canvas(prepaint, paint)` and friends, styled Tailwind-like (`.p_2()`,
  `.rounded_lg()`, `.bg(…)`).
- **Events**: `on_mouse_down`, `on_key_down`, `on_mouse_down_out`, actions bound
  to keys in a `key_context`.
- **Focus**: a `FocusHandle` per focusable thing; `track_focus` ties it to an
  element, `window.focus(&handle, cx)` moves it. See [[Input and focus]].

## Painting

See [[Paths and painting]] for what the board renderer uses.

```rust
impl Render for Counter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .p_2()
            .child(format!("Clicked {} times", self.count))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.count += 1;
                cx.notify();
            }))
    }
}
```

Related: [[gpui-kit]], [[board-editor]]. #gpui
