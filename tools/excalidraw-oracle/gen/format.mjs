// Goldens for crates/board-model/tests/oracle_format.rs: each `.excalidraw`
// in the corpus read by upstream (`restoreElements`, `restoreAppState`, as
// `loadFromBlob` does) and written back (`serializeAsJSON`, type "local": the
// file form), at the pin. docs/excalidraw-support.md §7.2.
// usage: node gen/format.mjs <corpus dir> <out dir>
import "../lib/dom.mjs";
import fs from "node:fs";
import path from "node:path";

const [corpus, out] = process.argv.slice(2);
if (!corpus || !out) { console.error("usage: node gen/format.mjs <corpus dir> <out dir>"); process.exit(2); }
const x = await import("../out/excalidraw.bundle.mjs");

// What restoring makes up (seeds, nonces, `updated`) comes from a fixed stream
// and clock, so a golden only changes when upstream does.
const NOW = Date.UTC(2026, 11, 1);
Date.now = () => NOW;

fs.mkdirSync(out, { recursive: true });
let n = 0;
for (const name of fs.readdirSync(corpus).filter((f) => f.endsWith(".excalidraw")).sort()) {
  x.reseed(7);
  const data = JSON.parse(fs.readFileSync(path.join(corpus, name), "utf8"));
  const elements = x.restoreElements(data.elements, null, { repairBindings: true, refreshDimensions: false, deleteInvisibleElements: true });
  const appState = x.restoreAppState(data.appState, null);
  const json = x.serializeAsJSON(elements, appState, data.files ?? {}, "local");
  fs.writeFileSync(path.join(out, name.replace(/\.excalidraw$/, ".json")), json + "\n");
  n++;
}
console.log(n, "files restored and written by upstream");
// (upstream leaves timers running, such as reconcile's throttled validation)
process.exit(0);
