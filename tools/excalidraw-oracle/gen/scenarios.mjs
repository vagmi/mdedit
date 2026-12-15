// Expected outputs of the interaction scenarios (scenarios/*.json): replayed
// in the real Excalidraw app by upstream-tests/oracle-scenarios.test.tsx,
// inside the upstream checkout (./fetch-upstream.sh first).
// usage: node gen/scenarios.mjs <out dir>
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const [out] = process.argv.slice(2);
if (!out) { console.error("usage: node gen/scenarios.mjs <out dir>"); process.exit(2); }
const here = path.dirname(new URL(import.meta.url).pathname);
const upstream = path.join(here, "../upstream");
if (!fs.existsSync(path.join(upstream, "node_modules"))) { console.error("no upstream checkout: run ./fetch-upstream.sh"); process.exit(2); }
const spec = "packages/excalidraw/tests/oracle-scenarios.test.tsx";
fs.copyFileSync(path.join(here, "../upstream-tests/oracle-scenarios.test.tsx"), path.join(upstream, spec));
fs.rmSync(path.resolve(out), { recursive: true, force: true });
try {
  execFileSync("pnpm", ["exec", "vitest", "run", spec], {
    cwd: upstream, stdio: "inherit",
    env: { ...process.env, ORACLE_SCENARIOS: path.join(here, "../scenarios"), ORACLE_OUT: path.resolve(out) },
  });
} finally {
  fs.rmSync(path.join(upstream, spec), { force: true });
}
console.log(fs.readdirSync(out).length, "scenarios replayed upstream");
