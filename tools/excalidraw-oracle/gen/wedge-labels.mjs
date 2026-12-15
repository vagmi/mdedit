// Goldens for crates/board-model/tests/board_ellipse_arc.rs: where upstream's
// `computeBoundTextPosition` puts a wedge's label (outside the ellipse, on its
// centre line: `computeEllipseArcLabelPosition`, upstream f50332d53), over arcs,
// rotations, ellipse proportions and label sizes.
// usage: node gen/wedge-labels.mjs <out.json>
import fs from "node:fs";
import { computeBoundTextPosition } from "@excalidraw/element";

const [out] = process.argv.slice(2);
if (!out) { console.error("usage: node gen/wedge-labels.mjs <out.json>"); process.exit(2); }
const cases = [];
const arcs = [[0, Math.PI / 2], [Math.PI * 1.5, 0.4], [1, 2], [Math.PI / 2 - 0.05, 0.1], [3, 2.5], [5.5, 1.2]];
const boxes = [[0, 0, 200, 100], [50, 30, 120, 240], [-40, 10, 300, 300]];
const labels = [[60, 25], [140, 50], [20, 20]];
for (const [start, sweep] of arcs) for (const [x, y, width, height] of boxes) for (const angle of [0, 0.7, Math.PI]) for (const [lw, lh] of labels) {
  const container = { id: "c", type: "ellipse", x, y, width, height, angle, arc: { start, sweep }, boundElements: [{ id: "t", type: "text" }] };
  const text = { id: "t", type: "text", x: 0, y: 0, width: lw, height: lh, angle: 0, containerId: "c", textAlign: "center", verticalAlign: "middle" };
  const map = new Map([["c", container], ["t", text]]);
  const p = computeBoundTextPosition(container, text, map);
  cases.push({ container: { x, y, width, height, angle, start, sweep }, label: [lw, lh], position: [p.x, p.y] });
}
fs.writeFileSync(out, JSON.stringify({ source: "@excalidraw/element@0.18.0-0d9da45 computeBoundTextPosition", cases }) + "\n");
console.log(cases.length, "wedge label positions");
