---
tags: [gpui-kit]
---

# Components

The gpui-kit components the board's chrome uses ([[Properties panel]],
tool bar, zoom):

| Component | Where |
|-----------|-------|
| `Button` (`.ghost().small().selected(…)`, `.icon(…)`, `.tooltip(…)`) | tool bar, every panel choice |
| `Slider` / `SliderState` | opacity |
| `InputState` + `Input` | the colour picker's hex field |
| `Tooltip::new(…).build(…)` | swatch names |
| `h_flex`, `v_flex`, `ActiveTheme` | layout and colours |

Not used (yet): `Popover` (the board draws its own popups beside the panel),
`PopupMenu` (the context menu is drawn by hand). See [[Popover and menus]].

#gpui-kit
