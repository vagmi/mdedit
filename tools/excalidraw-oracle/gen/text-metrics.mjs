// Goldens for crates/board-editor/tests/oracle_text_metrics.rs: line widths
// from node-canvas's measureText (Pango + HarfBuzz, as a browser shapes with
// HarfBuzz) with the bundled fonts registered, and upstream's wrapText and
// measureText run on those widths (setCustomTextMetricsProvider).
//
// Only the bundled faces are registered, so a character a family lacks would
// come from whatever system font Pango picks: the Rust side compares only
// cases its face covers and counts the rest.
// usage: node gen/text-metrics.mjs <out.json>
import "../lib/dom.mjs";
import { writeFileSync } from "node:fs";
import { FACES, createCanvas } from "../lib/canvas.mjs";

const x = await import("../out/excalidraw.bundle.mjs");
const ctx = createCanvas(16, 16).getContext("2d");
const width = (text, font) => { ctx.font = font; return ctx.measureText(text).width; };
x.setCustomTextMetricsProvider({ getLineWidth: (text, font) => width(text, font) });

const TEXTS = [
  "a", " ", "Hello world", "AV To Wa Yo Te LT", "The quick brown fox jumps over the lazy dog",
  "THE QUICK BROWN FOX", "0123456789", "fi fl ffi ffl", "-> => != === <= >= :: <!-- -->",
  "!@#$%^&*()_+-=[]{};':\",./<>?`~\\|", "  leading and trailing  ", "Ünïcödé àéîõü ß Ææ Øø",
  "Привет, мир", "Ελληνικά", "שלום עולם", "mixed 123 ünï", "iiiiiiiiii", "WWWWWWWWWW",
  "é combining", "naïve café résumé",
];
const SIZES = [13.7, 16, 20, 28, 36];
const widths = [];
for (const [family] of FACES) for (const size of SIZES) for (const text of TEXTS) {
  const font = x.getFontString({ fontSize: size, fontFamily: family });
  widths.push({ family, size, text, font, width: width(text, font) });
}

const PARAS = [
  "The quick brown fox jumps over the lazy dog. Pack my box with five dozen liquor jugs.",
  "Excalidraw is a virtual collaborative whiteboard tool that lets you easily sketch diagrams that have a hand-drawn feel to them.",
  "short\nlines\n\nwith blanks and a verylongwordthatcannotfitonanylineatall in it",
  "hyphen-ated words, slashes/and/paths, (brackets) and \"quotes\" — dashes – too",
];
const MAX = [40, 90, 150, 240, 400];
const wraps = [];
for (const [family] of FACES) for (const size of [16, 20, 28]) for (const text of PARAS) for (const maxWidth of MAX) {
  const font = x.getFontString({ fontSize: size, fontFamily: family });
  const wrapped = x.wrapText(text, font, maxWidth);
  const m = x.measureText(wrapped, font, 1.25);
  wraps.push({ family, size, text, maxWidth, wrapped, width: m.width, height: m.height });
}

writeFileSync(process.argv[2], JSON.stringify({ canvas: "3.2.5", widths, wraps }, null, 1) + "\n");
console.log(`wrote ${widths.length} widths, ${wraps.length} wraps to ${process.argv[2]}`);
process.exit(0);
