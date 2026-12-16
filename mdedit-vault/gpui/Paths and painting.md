---
tags: [gpui, rendering]
---

# Paths and painting

What stock gpui 0.3 offers a custom painter, and how [[board-editor]] uses it.

| API | Used for |
|-----|----------|
| `PathBuilder::fill` → `paint_path` | every shape, stroke outline and glyph |
| `paint_image` (`RenderImage`) | pictures in boards |
| `paint_quad` | the canvas background, the grid |
| `with_content_mask` | clipping to the canvas (axis-aligned only) |

## What's missing

- No `Path::transformed`: the board caches contours in scene units and
  replays them under the view each frame.
- No glyph outlines from gpui's text system: board text is shaped with
  `harfrust` and drawn from `read-fonts` outlines instead. See
  [[Fonts and text]].
- Clipping is rectangles only, so frames and arrow-label holes are cut with
  triangle clipping (`geom.rs`).

## Tasks

- [x] Paint the display list with gpui paths
- [x] Cache contours per element and zoom bucket
- [ ] Measure pan and zoom on the 32.5k-element bench scene

#gpui #performance
