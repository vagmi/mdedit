---
tags: [excalidraw, testing]
---

# Node oracle

`tools/excalidraw-oracle/` runs the real upstream Excalidraw, pinned to
`0.18.0-0d9da45`, and writes goldens the Rust tests compare against.
`cargo test` never needs Node.

1. **Algorithm goldens**: rough.js shapes, freedraw outlines, ellipse arcs.
2. **File format**: upstream `restore` + `serializeAsJSON` against ours.
3. **Rendering**: `exportToCanvas` in node-canvas against a tiny-skia
   painter; `exportToSvg` through resvg on both sides.
4. **Text metrics**: node-canvas widths against `FontStack`.
5. **Scenarios**: scripted pointer and key steps replayed in upstream's app
   (jsdom) and through `Editor::handle`; 34 of 35 match.

```sh
cd tools/excalidraw-oracle
npm run gen            # goldens
npm run gen:scenarios  # needs the upstream checkout
```

See [[Hand testing]] for what the oracle can't see. #testing
