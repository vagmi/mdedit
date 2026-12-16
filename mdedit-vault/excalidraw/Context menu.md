---
tags: [excalidraw, chrome, b6]
---

# Context menu

`context_menu.rs` (headless) builds the items; `view/menu.rs` draws them.

- Canvas menu: Paste, copy as PNG / SVG / text, Select all, Unlock all, and
  the switches (grid, snapping, arrow binding, Zen, View mode).
- Element menu: cut / copy / paste, frames, crop, styles, group, text
  binding, layers, flip, line editor, duplicate, lock, delete.
- Any action shuts it.

## Still to do

- [ ] Check by hand (right-click needs full-screen computer use)
- [ ] Keyboard in the menu
- [ ] Link, Copy link to object, Add to library, stats (need host dialogs)

See [[Input and focus]]. #b6
