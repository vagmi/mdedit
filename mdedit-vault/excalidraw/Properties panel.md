---
tags: [excalidraw, chrome, b6]
---

# Properties panel

`view/panel.rs`: upstream's `SelectedShapeActions`, on the left.

- Sections show when upstream shows them, set by `getFormValue`; mixed
  values show nothing pressed.
- Popups beside it: the colour picker (palette at the active shade, shades,
  hex), the font list (hover previews), the arrowhead pickers.

## Still to do

- [ ] Keys inside the popups (upstream's picker hotkeys)
- [ ] Custom colours row, top-pick drag and drop
- [ ] Eye dropper

See also [[Input and focus]], [[Popover and menus]]. #b6
