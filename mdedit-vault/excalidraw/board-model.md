---
tags: [excalidraw, crate]
crate: board-model
---

# board-model

The Excalidraw scene model: types, restore and serialize, geometry, binding,
elbow routing, rough.js port, history, SVG export, `reconcile` and the
Obsidian `.excalidraw.md` reader/writer. No gpui, no filesystem.

```rust
let file = BoardFile::from_file(&json)?;
let svg = board_model::export_svg::export(&file, /* … */);
```

- About 910 tests, plus goldens from the [[Node oracle]].
- `reconcile` merges two copies element by element (higher `version` wins),
  for sync later.

Used by [[board-editor]]. Part of [[Excalidraw in mdedit]]. #crate
