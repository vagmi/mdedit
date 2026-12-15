// Goldens for crates/board-model/tests/board_rough.rs: the drawables the real
// rough.js generates for each case in cases/rough.mjs.
// usage: node gen/rough.mjs <sloppy|roughjs> <out.json>
//   sloppy:  @excalidraw/sloppy, the rough.js fork upstream draws with since 2026-12-03 (the pin)
//   roughjs: roughjs 4.6.4, what quiet-md ported, for comparison
import fs from "node:fs";
import { createRequire } from "node:module";
import { cases, mulberry } from "../cases/rough.mjs";

const [which, out] = process.argv.slice(2);
const require = createRequire(import.meta.url);
const lib = which === "sloppy" ? (await import("@excalidraw/sloppy")).rough
  : which === "roughjs" ? require("roughjs/bundled/rough.cjs.js") : null;
if (!lib || !out) { console.error("usage: node gen/rough.mjs <sloppy|roughjs> <out.json>"); process.exit(2); }
// (read from node_modules: @excalidraw/sloppy doesn't export its package.json)
const version = JSON.parse(fs.readFileSync(new URL(`../node_modules/${which === "sloppy" ? "@excalidraw/sloppy" : "roughjs"}/package.json`, import.meta.url), "utf8")).version;

const gen = lib.generator();
const results = [];
for (const c of cases) {
  // sloppy has no `arc` (roughjs's, unused by upstream): its `ellipseArc` is a
  // different primitive (pie wedges), with goldens of its own to come.
  if (typeof gen[c.call] !== "function") { console.log("  no", c.call, "in", which, "- skipped:", c.name); continue; }
  Math.random = mulberry(c.options.seed || 0);
  const d = gen[c.call](...c.args, c.options);
  results.push({ ...c, shape: d.shape, sets: d.sets.map((s) => ({ type: s.type, ops: s.ops.map((o) => [o.op, ...o.data.map((v) => Math.round(v * 1e8) / 1e8)]) })) });
}
fs.writeFileSync(out, JSON.stringify({ source: `${which === "sloppy" ? "@excalidraw/sloppy" : "roughjs"}@${version}`, cases: results }));
console.log(results.length, "cases from", which, version);
