// Goldens for crates/board-model/tests/oracle_freedraw.rs: upstream's
// getFreedrawOutlinePoints (perfect-freehand for variable width,
// @excalidraw/laser-pointer for constant width) on restored freedraw
// elements.
// usage: node gen/freedraw.mjs <out.json>
import "../lib/dom.mjs";
import { writeFileSync } from "node:fs";
const x = await import("../out/excalidraw.bundle.mjs");

const STROKES = {
  dot: [[0, 0]],
  two: [[0, 0], [12, 5]],
  three: [[0, 0], [10.25, 4], [20, 12]],
  wave: [[0, 0], [10.25, 4], [20, 12], [30.5, 6], [41, -3], [55, 2], [60, 14]],
  corner: [[0, 0], [30, 0], [60, 0], [60, 30], [60, 60], [30, 60]],
  long: Array.from({ length: 40 }, (_, i) => [i * 4, Math.sin(i / 3) * 20]),
};
const cases = [];
for (const [name, points] of Object.entries(STROKES)) {
  const pressures = points.map((_, i) => 0.3 + ((i * 37) % 60) / 100);
  for (const variability of ["constant", "variable"]) for (const simulatePressure of [true, false]) for (const [strokeWidth, streamline] of [[1, 0.35], [2, 0.5], [4, 0.2]]) {
    const raw = { id: `${name}`, type: "freedraw", x: 10, y: 20, points, pressures: simulatePressure ? [] : pressures, simulatePressure, strokeWidth, strokeOptions: { variability, streamline } };
    const [e] = x.restoreElements([raw], null);
    cases.push({ name, variability, simulatePressure, strokeWidth, streamline, element: raw, outline: x.getFreedrawOutlinePoints(e) });
  }
}
// a legacy element without strokeOptions restores as constant width
const legacy = { id: "legacy", type: "freedraw", x: 0, y: 0, points: STROKES.wave, pressures: [], simulatePressure: true, strokeWidth: 1 };
const [le] = x.restoreElements([legacy], null);
cases.push({ name: "legacy", restored: le.strokeOptions, element: legacy, outline: x.getFreedrawOutlinePoints(le) });
writeFileSync(process.argv[2], JSON.stringify(cases) + "\n");
console.log(`wrote ${cases.length} cases to ${process.argv[2]}`);
process.exit(0);
