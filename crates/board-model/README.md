# board-model

The model of an [Excalidraw](https://excalidraw.com) board in Rust, with no UI
and no gpui:

- element types and the scene, with fractional indices;
- geometry, hit testing, bounds, binding, elbow-arrow routing and snapping;
- the editing algorithms: drag, resize, rotate, groups, frames, crop, text
  layout and wrapping, align and distribute, duplicate, z-order;
- undo history (Excalidraw's store and deltas);
- a line-by-line port of rough.js, plus perfect-freehand;
- reading and writing `.excalidraw` files, the clipboard format, and scenes
  embedded in PNG and SVG;
- SVG export, and a backend-independent display list for drawing.

It's checked against Excalidraw itself: `tools/excalidraw-oracle` runs the
upstream packages in Node at a pinned snapshot (`0.18.0-0d9da45`) and writes
the goldens in `tests/fixtures/oracle/`. `cargo test` never needs Node.

## Origin

A one-way copy of quiet-md's board model (github.com/s1dashu/quiet-md @
`ca9a639`, MIT), which ports Excalidraw (MIT) module by module. Each source
file names the upstream file it ports. Changes from quiet-md:

- element links use upstream's form (the board's URL plus `?element=<id>`)
  instead of quiet-md's app URLs;
- the local time zone is set by the host (`clock`);
- Mermaid conversion is left out (Mermaid text pastes as text);
- `whiteboard` is now `file` (`BoardFile`), with only the file parts: no
  document blocks, block height or `.assets` store;
- Xiaolai isn't bundled. Its tests run when `BOARD_MODEL_XIAOLAI` names a copy.
- files keep deleted elements (`isDeleted: true`), as upstream's Save does,
  so deletions survive `reconcile`. quiet-md dropped them.
- new: `reconcile` (upstream's `reconcileElements`) and `obsidian`
  (Obsidian Excalidraw `.excalidraw.md` drawings, read and written).

See `THIRD_PARTY.md` for the ported projects and fonts, and
`docs/excalidraw-support.md` in the mdedit repository for the plan.

## License

MIT, see `LICENSE`.
