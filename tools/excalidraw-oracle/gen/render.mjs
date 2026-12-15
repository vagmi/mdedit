// Goldens for crates/board-editor/tests/oracle_render.rs: upstream's
// exportScene of each corpus scene, as a canvas in node-canvas (the bundled
// fonts registered, lib/canvas.mjs) saved as PNG, and as SVG (fonts not
// inlined: the Rust side rasterizes both SVGs with the same font files).
// usage: node gen/render.mjs <corpus dir> <out dir>
import "../lib/dom.mjs";
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { environment } from "../lib/canvas.mjs";

const [corpus, out] = process.argv.slice(2);
// all-elements.excalidraw's image is a stub that doesn't decode: upstream
// logs the failure (with a stack) and draws its placeholder, as intended
const consoleError = console.error;
console.error = (...a) => { if (!String(a[0]?.message ?? a[0]).includes("Image given has not completed loading")) consoleError(...a); };
const x = await import("../out/excalidraw.bundle.mjs");
mkdirSync(out, { recursive: true });
// custom-fonts.excalidraw needs its provider's fonts, which node-canvas
// doesn't have.
const SCENES = readdirSync(corpus).filter((f) => f.endsWith(".excalidraw") && f !== "custom-fonts.excalidraw").sort();
const CANVAS = [["light", 1], ["light", 2], ["dark", 1]];
for (const f of SCENES) {
  const file = JSON.parse(readFileSync(`${corpus}/${f}`, "utf8"));
  const data = { elements: x.restoreElements(file.elements, null), appState: file.appState, files: file.files };
  const name = f.replace(/\.excalidraw$/, "");
  for (const [theme, scale] of CANVAS) {
    const canvas = await x.exportScene({ data, type: "canvas", config: { environment, theme, scale } });
    writeFileSync(`${out}/${name}.${theme}@${scale}x.png`, canvas.toBuffer("image/png"));
  }
  for (const theme of ["light", "dark"]) {
    const svg = await x.exportScene({ data, type: "svg", config: { environment, theme, skipInliningFonts: true } });
    writeFileSync(`${out}/${name}.${theme}.svg`, svg.outerHTML.replaceAll("&nbsp;", "&#160;") + "\n");
  }
  console.log(`rendered ${name}`);
}
process.exit(0);
