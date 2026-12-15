// node-canvas with the bundled fonts registered under the family names
// Excalidraw's font strings use, and what an export's `environment` needs.
import { createRequire } from "node:module";
const { createCanvas, registerFont, Image, CanvasRenderingContext2D } = createRequire(import.meta.url)("canvas");

const FONTS = new URL("../../../crates/board-model/assets/fonts/", import.meta.url).pathname;
export const FACES = [
  [5, "Excalifont", "Excalifont-Regular.ttf"],
  [1, "Virgil", "Virgil-Regular.ttf"],
  [6, "Nunito", "Nunito-Medium.ttf"],
  [7, "Lilita One", "LilitaOne-Regular.ttf"],
  [8, "Comic Shanns", "ComicShanns-Regular.ttf"],
  [3, "Cascadia", "CascadiaCode-Regular.ttf"],
  [10, "Assistant", "Assistant-Regular.ttf"],
];
for (const [, family, file] of FACES) registerFont(FONTS + file, { family });

// node-canvas has no Path2D; upstream only ever fills one (freedraw:
// `context.fill(createPath(svgPath))`) with the absolute M / L / Q / Z data
// of getSvgPathFromStroke, which this replays onto the context.
class SvgPath { constructor(d) { this.d = d; } }
const fill = CanvasRenderingContext2D.prototype.fill;
CanvasRenderingContext2D.prototype.fill = function (path, rule) {
  if (!(path instanceof SvgPath)) return fill.apply(this, arguments);
  this.beginPath();
  const tokens = path.d.match(/[MLQZ]|-?[\d.]+(?:e-?\d+)?/gi) ?? [];
  let cmd = null;
  for (let i = 0; i < tokens.length;) {
    if (/[MLQZ]/i.test(tokens[i])) cmd = tokens[i++].toUpperCase();
    const n = () => +tokens[i++];
    if (cmd === "M") { this.moveTo(n(), n()); cmd = "L"; }
    else if (cmd === "L") this.lineTo(n(), n());
    else if (cmd === "Q") { const [a, b, c, d] = [n(), n(), n(), n()]; this.quadraticCurveTo(a, b, c, d); }
    else if (cmd === "Z") { this.closePath(); cmd = null; }
    else throw new Error(`path command ${cmd} in ${path.d.slice(0, 40)}`);
  }
  return fill.call(this, rule ?? "nonzero");
};

export const environment = {
  createCanvas: () => createCanvas(1, 1),
  createImage: () => new Image(),
  createPath: (d) => new SvgPath(d),
  loadFonts: async () => {},
};
export { createCanvas };
