// Goldens for crates/board-model/tests/oracle_reconcile.rs: upstream's
// `reconcileElements` (data/reconcile.ts) at the pin on small local/remote
// pairs. Elements are given as [id, version, versionNonce, index]; both sides
// build them as rectangles from these and set the four fields after
// restoring, so restore can't repair the indices first.
// usage: node gen/reconcile.mjs <out.json>
import "../lib/dom.mjs";
import fs from "node:fs";

const [out] = process.argv.slice(2);
if (!out) { console.error("usage: node gen/reconcile.mjs <out.json>"); process.exit(2); }
const x = await import("../out/excalidraw.bundle.mjs");
Date.now = () => Date.UTC(2026, 11, 1);

const cases = [];
const add = (name, local, remote, editing = []) => cases.push({ name, local, remote, editing });
add("remote newer wins", [["a", 2, 10, "a0"]], [["a", 3, 99, "a0"]]);
add("local newer wins", [["a", 4, 10, "a0"]], [["a", 3, 1, "a0"]]);
add("equal versions: lower nonce wins (remote)", [["a", 3, 50, "a0"]], [["a", 3, 20, "a0"]]);
add("equal versions: lower nonce wins (local)", [["a", 3, 20, "a0"]], [["a", 3, 50, "a0"]]);
add("equal versions and nonces: local", [["a", 3, 20, "a0"]], [["a", 3, 20, "a0"]]);
add("only remote, only local", [["l", 1, 1, "a1"]], [["r", 1, 1, "a0"]]);
add("ordered by index", [["a", 1, 1, "a2"], ["b", 1, 1, "a0"]], [["c", 1, 1, "a1"], ["d", 1, 1, "a3"]]);
add("remote duplicates keep the first", [], [["a", 1, 1, "a0"], ["a", 5, 1, "a1"]]);
add("being edited keeps local", [["a", 1, 10, "a0"]], [["a", 9, 1, "a0"]], ["a"]);
add("duplicate indices repaired", [["a", 1, 1, "a0"], ["b", 1, 1, "a1"]], [["c", 1, 1, "a0"], ["d", 1, 1, "a1"]]);
add("missing index repaired", [["a", 1, 1, "a0"], ["b", 1, 1, null]], [["c", 1, 1, "a5"]]);
add("mixed", [["a", 2, 1, "a0"], ["b", 7, 3, "a2"], ["e", 1, 1, "a4"]], [["a", 3, 9, "a0"], ["b", 7, 2, "a1"], ["c", 1, 1, "a3"]]);

// One at a time: restoring a list gives a repeated id a new one.
const build = (specs) => specs.map(([id, version, versionNonce, index], i) => {
  const [e] = x.restoreElements([{ id, type: "rectangle", x: i * 10, y: 0, width: 5, height: 5 }], null);
  return { ...e, version, versionNonce, index };
});
for (const c of cases) {
  x.reseed(7);
  const appState = { resizingElement: c.editing.length ? { id: c.editing[0] } : null, newElement: null };
  const r = x.reconcileElements(build(c.local), build(c.remote), appState);
  c.result = r.map((e) => [e.id, e.version, e.versionNonce, e.index]);
}
fs.writeFileSync(out, JSON.stringify({ source: "@excalidraw/excalidraw@0.18.0-0d9da45 reconcileElements", cases }, null, 1) + "\n");
console.log(cases.length, "reconcile cases");
// (upstream leaves timers running, such as reconcile's throttled validation)
process.exit(0);
