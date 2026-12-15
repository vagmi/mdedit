// Bundles the parts of @excalidraw/excalidraw the generators call into one
// Node module (out/excalidraw.bundle.mjs). The package itself doesn't load in
// Node (CommonJS dependencies imported by name, assets imported as modules);
// esbuild resolves both. Run under lib/dom.mjs, which supplies `window`.
import * as esbuild from "esbuild";

await esbuild.build({
  entryPoints: [new URL("./excalidraw-entry.mjs", import.meta.url).pathname],
  outfile: new URL("../out/excalidraw.bundle.mjs", import.meta.url).pathname,
  bundle: true,
  platform: "node",
  format: "esm",
  logLevel: "error",
  loader: { ".woff2": "empty", ".ttf": "empty", ".css": "empty", ".png": "empty", ".svg": "empty" },
  define: { "process.env.NODE_ENV": '"production"', "import.meta.env": '{"DEV":false,"PROD":true,"MODE":"production"}' },
  banner: { js: 'import { createRequire as __createRequire } from "module"; const require = __createRequire(import.meta.url);' },
});
console.log("built out/excalidraw.bundle.mjs");
