---
tags: [excalidraw, crate]
crate: board-editor
---

# board-editor

The editing controller and the view.

- **`Editor`** (headless): `handle(Input) -> Effects`. Tools, gestures, keys,
  actions, undo, clipboard, the text editor's state. Builds with
  `--no-default-features`, so the scenario oracle replays against it.
- **`fonts::FontStack`**: harfrust shaping and read-fonts outlines; see
  [[Fonts and text]].
- **`picture`**: the display list as cached fill contours.
- **`context_menu`**: the right-click menu's items, headless; see
  [[Context menu]].
- **`view/`** (feature `gpui`): `BoardView`, painting, the in-place text field,
  the chrome ([[Properties panel]]).

Try it alone: `cargo run -p board-editor --example board my.excalidraw`.

Built on [[GPUI]] and [[gpui-kit]]. #crate
