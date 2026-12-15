// A browser-like global scope for upstream code that touches `window` and
// `document` when it loads (jsdom; canvas measuring is mocked per generator).
import { JSDOM } from "jsdom";
const dom = new JSDOM("<!doctype html><html><body></body></html>", { url: "https://excalidraw.com/", pretendToBeVisual: true });
const g = globalThis;
for (const k of ["window", "document", "navigator", "HTMLElement", "Element", "Node", "Image", "HTMLCanvasElement", "HTMLImageElement", "DOMParser", "XMLSerializer", "getComputedStyle", "requestAnimationFrame", "cancelAnimationFrame", "devicePixelRatio", "location", "Blob", "File", "FileReader", "SVGElement", "MutationObserver", "CustomEvent", "Event", "KeyboardEvent", "PointerEvent", "MouseEvent"]) {
  if (!(k in g) || g[k] === undefined) { try { g[k] = dom.window[k]; } catch {} }
}
g.window.matchMedia ??= () => ({ matches: false, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {} });
g.matchMedia = g.window.matchMedia;
g.FontFace ??= class { constructor(family) { this.family = family; this.status = "loaded"; } load() { return Promise.resolve(this); } };
g.document.fonts ??= { add() {}, delete() {}, check: () => true, load: () => Promise.resolve([]), ready: Promise.resolve(), forEach() {}, [Symbol.iterator]: function* () {} };
export { dom };
