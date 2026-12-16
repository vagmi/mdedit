---
tags: [gpui-kit, ui]
version: "1.0.0"
---

# gpui-kit

A facade over **gpui-component 1.0** (`gpui_kit::component`) plus a test
driver for headless UI tests. Both `mdedit-app` and the board's view use it,
at the same version.

- `gpui_kit::*` re-exports gpui itself.
- `gpui_kit::component::*`: the components. See [[Components]].
- The `Assets` source bundles the icons components draw; the board chains its
  own icons (`board/…`) in front.

Related: [[GPUI]], [[Popover and menus]]. #gpui-kit
