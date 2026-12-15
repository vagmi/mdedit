# board-editor

An [Excalidraw](https://excalidraw.com) board editor over
[`board-model`](../board-model). So far, the part that needs no UI:

- `fonts`: the board's text with real fonts. `FontStack` picks each
  character's face as upstream's font strings do (the family, then Xiaolai
  for Excalifont, the generic `sans-serif` / `monospace`, then emoji), shapes
  each run with [harfrust](https://crates.io/crates/harfrust), measures lines
  for the model (`board_model::text_measure::Measure`) and draws glyph
  outlines from [read-fonts](https://crates.io/crates/read-fonts). The
  bundled faces come from `board_model::bundled_fonts`; a host supplies the
  rest (system fonts, a downloaded Xiaolai, custom families) through
  `FontProvider`.

To come: the headless editing controller (tools, gestures, actions, undo) and
a gpui view (docs/excalidraw-support.md, B3 and B4).

It's checked against Excalidraw itself (`tools/excalidraw-oracle`): line
widths against node-canvas with the same fonts, wrapping against upstream's,
and the display list, painted by a test-only tiny-skia backend, against
upstream's canvas and SVG exports. `cargo test` never needs Node.

MIT licensed (`LICENSE`).
