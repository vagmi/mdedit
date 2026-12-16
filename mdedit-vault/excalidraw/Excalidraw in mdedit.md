---
tags: [excalidraw, plan]
pin: "@excalidraw/excalidraw@0.18.0-0d9da45"
---

# Excalidraw in mdedit

`.excalidraw` files open as editable boards; notes embed them with
`![[x.excalidraw]]` and the preview shows a cached picture. The code is a
one-way copy of quiet-md's Rust port of Excalidraw, split into two crates:

- [[board-model]]: the scene and its algorithms, no UI.
- [[board-editor]]: the headless `Editor`, fonts, and the gpui view.

Parity is checked against the real Excalidraw running in Node: the
[[Node oracle]].

![[Board pipeline.excalidraw]]

## Phases

| Phase | What | State |
|-------|------|-------|
| B0 | Oracle scaffold | done |
| B1 / B1.5 | `board-model`, then the 49 upstream commits | done |
| B2 | Fonts, SVG export parity | done |
| B3 | Headless editor | done |
| B4 | gpui view | done |
| B5 | mdedit integration | done |
| B6 | The rest of the chrome | under way: [[Properties panel]], [[Context menu]] |
| B7 | Xiaolai (CJK) on demand | later |

## Why stock gpui

quiet-md patches gpui (glyph outlines, raw pixel painting). mdedit stays on
crates.io's 0.3, so text is drawn from our own outlines: [[Fonts and text]].

## Working rule

Parity is a guide, not a goal: fix behaviour bugs, record small differences
as known and move on.

#excalidraw
