---
tags: [excalidraw, fonts]
---

# Fonts and text

Board text doesn't use gpui's text system.

- Bundled faces (`fontFamily` ids kept): Excalifont 5, Nunito 6, Lilita One 7,
  Comic Shanns 8, Virgil 1, Cascadia 3, Assistant 10, Liberation Sans 9.
- `FontStack` picks a face per character in upstream's fallback order,
  shapes runs with **harfrust**, and draws **read-fonts** outlines as paths, so
  rotated text needs no workaround.
- It implements the model's `Measure`, so wrapping and auto-size use the
  same advances as drawing. Against node-canvas: within 1/1024 px per glyph;
  wrapping identical in all 420 cases.
- **Xiaolai** (CJK) isn't bundled; it's to be downloaded piece by piece from
  mdedit's GitHub release (B7). Until then CJK falls back to a system font.

试一下：中文文本用系统字体。

Part of [[Excalidraw in mdedit]]. #fonts
