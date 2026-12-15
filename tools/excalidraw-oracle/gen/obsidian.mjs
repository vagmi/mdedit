// Fixtures for crates/board-model/tests/obsidian.rs: our own drawings, laid
// out as the Obsidian Excalidraw plugin writes `*.excalidraw.md` (the format
// as observed; no plugin code or files, the plugin being AGPL-3.0), and an
// lz-string golden: `compressToBase64` from the npm lz-string the plugin uses.
// usage: node gen/obsidian.mjs <corpus dir> <oracle dir>
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
const lz = createRequire(import.meta.url)("lz-string");

const [corpus, oracle] = process.argv.slice(2);
if (!corpus || !oracle) { console.error("usage: node gen/obsidian.mjs <corpus dir> <oracle dir>"); process.exit(2); }
fs.mkdirSync(corpus, { recursive: true });

// the plugin's chunking: 256-character lines with a blank line between
const compress = (s) => { const c = lz.compressToBase64(s); const out = []; for (let i = 0; i < c.length; i += 256) out.push(c.slice(i, i + 256)); return out.join("\n\n"); };
const el = (o) => ({ angle: 0, strokeColor: "#1e1e1e", backgroundColor: "transparent", fillStyle: "solid", strokeWidth: 2, strokeStyle: "solid", roughness: 1, opacity: 100, groupIds: [], frameId: null, roundness: null, seed: 1, version: 1, versionNonce: 1, isDeleted: false, boundElements: null, updated: 1, link: null, locked: false, ...o });
const text = (id, x, y, t, raw) => el({ id, type: "text", x, y, width: 10 * t.length, height: 25, text: t, rawText: raw ?? t, fontSize: 20, fontFamily: 5, textAlign: "left", verticalAlign: "top", containerId: null, originalText: t, autoResize: true, lineHeight: 1.25 });
const scene = (elements, files = {}) => JSON.stringify({ type: "excalidraw", version: 2, source: "https://github.com/zsviczian/obsidian-excalidraw-plugin/releases/tag/2.10.0", elements, appState: { gridSize: null, viewBackgroundColor: "#ffffff" }, files }, null, "\t");
const frontmatter = "---\n\nexcalidraw-plugin: parsed\ntags: [excalidraw]\n\n---\n";
const notice = "==⚠  Switch to EXCALIDRAW VIEW in the MORE OPTIONS menu of this document. ⚠== You can decompress Drawing data with the command palette: 'Decompress current Excalidraw file'. For more info check in plugin settings under 'Saving'\n\n\n";

const files = {};
// 1. compressed, with a wikilink in a text's raw form, an element link and an image file
{
  const els = [
    el({ id: "Rk2pQ9aZ", type: "rectangle", x: 0, y: 0, width: 200, height: 100, index: "a0", link: "[[Projects/Plan]]" }),
    text("Tx8bLm3Q", 20, 30, "See Plan", "See [[Projects/Plan|Plan]]"),
    text("Ml4nVc7W", 20, 150, "two\nlines"),
    el({ id: "Im5kJh2D", type: "image", x: 250, y: 0, width: 64, height: 64, index: "a3", fileId: "f1e2d3c4b5a6", status: "saved", scale: [1, 1], crop: null }),
  ];
  els[1].index = "a1"; els[2].index = "a2";
  const md = frontmatter + notice + "# Excalidraw Data\n\n## Text Elements\nSee [[Projects/Plan|Plan]] ^Tx8bLm3Q\n\ntwo\nlines ^Ml4nVc7W\n\n## Element Links\nRk2pQ9aZ: [[Projects/Plan]]\n\n## Embedded Files\nf1e2d3c4b5a6: [[attachments/logo.png]]\n\n%%\n## Drawing\n```compressed-json\n" + compress(scene(els)) + "\n```\n%%";
  files["compressed.excalidraw.md"] = md;
}
// 2. plain JSON, the data hidden by `%%` before it, user Markdown kept
{
  const els = [el({ id: "Ab12Cd34", type: "ellipse", x: 10, y: 10, width: 80, height: 60, index: "a0" }), text("Ef56Gh78", 30, 30, "hi")];
  els[1].index = "a1";
  const md = "---\nexcalidraw-plugin: parsed\ntags: [automation]\naliases: [Hidden data]\n---\n\nUser notes stay here, with a [[link]].\n\n%%\n# Excalidraw Data\n\n## Text Elements\nhi ^Ef56Gh78\n\n## Drawing\n```json\n" + scene(els) + "\n```\n%%\n";
  files["plain-hidden.excalidraw.md"] = md;
}
// 3. an older layout: `# Text Elements` and `# Drawing`, no `# Excalidraw Data`
{
  const els = [text("Old1Old2", 0, 0, "legacy")];
  els[0].index = "a0";
  const md = "---\n\nexcalidraw-plugin: parsed\n\n---\n# Text Elements\nlegacy ^Old1Old2\n\n%%\n# Drawing\n```json\n" + scene(els) + "\n```\n%%";
  files["legacy.excalidraw.md"] = md;
}
// 4. a new drawing: frontmatter only
files["empty.excalidraw.md"] = frontmatter;

for (const [name, md] of Object.entries(files)) fs.writeFileSync(path.join(corpus, name), md);

// lz-string golden
const samples = ["", "a", "hello hello hello", "ünïcødé 测试 🎨", scene([text("Zz9Yy8Xx", 0, 0, "golden")]), "x".repeat(5000)];
fs.writeFileSync(path.join(oracle, "lz-string.json"), JSON.stringify({ source: "lz-string@1.5.0 compressToBase64", cases: samples.map((s) => ({ input: s, base64: lz.compressToBase64(s) })) }, null, 1) + "\n");
console.log(Object.keys(files).length, "drawings,", samples.length, "lz-string cases");
