# Third-party code and assets in board-model

## Ported source

This crate is a copy of quiet-md's board model
(github.com/s1dashu/quiet-md, MIT, `crates/core/src/board/` and
`crates/core/src/whiteboard.rs` at `ca9a639301b6018afc7a863801966581e3bf6831`),
which ports the projects below to Rust. Each file names its upstream source.

| Project | Version | License | Port |
|---|---|---|---|
| [quiet-md](https://github.com/s1dashu/quiet-md) | `ca9a639` | MIT (s1dashu) | The whole Rust port this crate starts from |
| [Excalidraw](https://github.com/excalidraw/excalidraw) | `3a317b5`, checked against `0d9da45` | MIT (Excalidraw) | Element model, geometry, editing algorithms, undo, clipboard and file formats |
| [rough.js](https://github.com/rough-stuff/rough) | 4.6.4 (= `@excalidraw/sloppy` at the pin) | MIT (Preet Shihn) | `rough/`, plus the Park–Miller RNG in `random.rs` |
| [hachure-fill](https://github.com/pshihn/hachure-fill) | 0.5.2 | MIT (Preet Shihn) | `rough/fillers.rs` |
| [points-on-curve](https://github.com/pshihn/bezier-points) | 0.2.0 / 1.0.1 | MIT (Preet Shihn) | `rough/curve.rs` |
| [points-on-path](https://github.com/pshihn/points-on-path) | 0.2.1 | MIT (Preet Shihn) | `rough/path_data.rs` |
| [path-data-parser](https://github.com/pshihn/path-data-parser) | 0.1.0 | MIT (Preet Shihn) | `rough/path_data.rs` |
| [perfect-freehand](https://github.com/steveruizok/perfect-freehand) | 1.2.0 | MIT (Steve Ruiz) | `freehand.rs` |
| [fractional-indexing](https://github.com/rocicorp/fractional-indexing) | (Excalidraw's copy) | CC0 | `fractional_index.rs` |
| [nanoid](https://github.com/ai/nanoid) | — | MIT (Andrey Sitnik) | The id alphabet in `random.rs` |

All of the MIT projects use the terms in `LICENSE`, with their own copyright
holders as listed.

## Fonts (`assets/fonts/`)

From quiet-md's `assets/fonts/excalidraw/`, which merged Excalidraw's WOFF2
subsets (`packages/excalidraw/fonts/`) into one TrueType file per family with
outlines, advances, kerning and OpenType features unchanged.

| Font | License |
|---|---|
| Excalifont (2024 Excalidraw, Ján Filípek / DizajnDesign), Virgil (2011 Your Own Font Foundry), Nunito Medium (Nunito Project Authors), Lilita One (2011 Juan Montoreano), Cascadia Code (2020 Microsoft), Assistant in four weights (Assistant Project Authors / Source Sans Pro Authors) | SIL Open Font License 1.1, in `assets/fonts/OFL.txt` |
| Comic Shanns Mono 1.3.0 (Shannon Miwa et al.) | MIT, in `assets/fonts/LICENSE-ComicShanns.txt` |

Xiaolai SC (CJK) isn't included: it is fetched on demand
(docs/excalidraw-support.md §5.1). Liberation Sans is left out, as in quiet-md.

`tests/fixtures/fonts/cff-sample.otf` is a few Comic Shanns glyphs with CFF
outlines (MIT, as above), made by `tests/fixtures/fonts/make-cff.py` for the
SVG export test of CFF subsetting.
