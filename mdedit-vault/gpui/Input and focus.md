---
tags: [gpui, input]
---

# Input and focus

Notes from building the board's chrome on [[GPUI]].

- Key events bubble from the focused element up the tree. The board's root
  `on_key_down` also sees keys typed into a chrome field (the colour picker's
  hex input), so it first checks `self.focus.is_focused(window)` and lets
  the field have them.
- `on_mouse_down_out` fires on the press, before a button's `on_click` (on
  release). A popup that shuts on "mouse down out" would reopen at once when
  its own trigger is clicked, so the panel tracks whether the pointer is over
  it and leaves the toggling to the trigger.
- Text input on a custom element goes through `EntityInputHandler`
  (`window.handle_input`), which also brings IME.
- `deferred(anchored().position(p).snap_to_window_with_margin(…))` puts a menu
  above everything else and keeps it inside the window: see [[Context menu]].

> [!note]
> Computer use can't type into gpui inputs or right-click in the background;
> see [[Hand testing]].

#gpui #input
