---
tags: [testing]
---

# Hand testing

Open this vault: `cargo run -p mdedit-app -- mdedit-vault`.

## Checklist

- [ ] [[Home]] renders its embed of [[Architecture.excalidraw]]
- [ ] Clicking the embed opens the board in a tab
- [ ] Backlinks of [[board-editor]] list several notes
- [ ] Tag `#b6` lists [[Properties panel]] and [[Context menu]]
- [ ] Full-text search for "harfrust" finds [[Fonts and text]]
- [ ] Full-text search for "FontStack" finds the board [[Board pipeline.excalidraw]]
- [ ] Draw on a board, close the tab, reopen: it was saved
- [ ] Edit a board's file outside the app: a clean tab reloads
- [ ] A link to a missing note: [[Not written yet]]
- [ ] The sidebar's + offers New note and New board
- [ ] Regenerate a board outside the app (same ids and versions): the open tab shows the new shapes

## Computer use

Wrap the debug binary in a small `.app` with its own bundle id so it can be
granted. In the background it can click and drag, but not right-click, type
into gpui inputs, open gpui-component dropdowns (they open on the mouse
press), or send ⌘C / ⌘V.

#testing
