---
tags: [gpui-kit, decision]
---

# Popover and menus

gpui-kit's `Popover` builds its content inside its own `PopoverState`
context, so clicks there can't use the board's `cx.listener`; they would have
to update the board entity by hand. The board's popups (colour picker, font
list, arrowheads) are plain absolutely-positioned elements instead, owned by
the board view, opened and shut by `panel::set_pop`.

The [[Context menu]] is the same: a `deferred` + `anchored` list, not
`PopupMenu`, because its items come from the headless `Editor`.

Back to [[gpui-kit]]. #decision
