// Copied into the upstream checkout (packages/excalidraw/tests/) by
// gen/scenarios.mjs and run with upstream's vitest and setupTests.ts:
// replays each scenario in ORACLE_SCENARIOS (a directory of JSON files)
// against the real <Excalidraw /> app through upstream's own test helpers,
// and writes what it records to ORACLE_OUT. docs/excalidraw-support.md §7.4.
import fs from "node:fs";
import path from "node:path";
import React from "react";
import { reseed } from "@excalidraw/common";

import { Excalidraw } from "../index";
import { restoreAppState, restoreElements } from "../data/restore";
import { serializeAsJSON } from "../data/json";

import { API } from "./helpers/api";
import { Keyboard, Pointer } from "./helpers/ui";
import { render, unmountComponent } from "./test-utils";

unmountComponent();

const { h } = window;
const dir = process.env.ORACLE_SCENARIOS!;
const out = process.env.ORACLE_OUT!;
const files = fs.readdirSync(dir).filter((f) => f.endsWith(".json")).sort();

type Step = {
  key?: string; down?: [number, number]; move?: [number, number]; up?: [number, number];
  click?: [number, number]; dblclick?: [number, number]; undo?: true; redo?: true;
  mods?: ("alt" | "shift" | "mod")[]; snap?: true;
};

// what excalidraw.com saves from the editor, and what reading that file
// back and saving it again gives
const saved = () => JSON.parse(serializeAsJSON(h.elements, h.state, h.app.files, "local"));
const reloaded = (file: any) => JSON.parse(serializeAsJSON(
  restoreElements(file.elements, null, { repairBindings: true, deleteInvisibleElements: true }),
  restoreAppState(file.appState, null), file.files ?? {}, "local"));

const snapshot = (step: number | "end") => ({
  step,
  saved: saved(),
  reloaded: reloaded(saved()),
  elements: JSON.parse(JSON.stringify(h.elements)),
  selectedElementIds: Object.keys(h.state.selectedElementIds).filter((id) => h.state.selectedElementIds[id]).sort(),
  editingGroupId: h.state.editingGroupId,
  activeTool: h.state.activeTool.type,
  undo: API.getUndoStack().length,
  redo: API.getRedoStack().length,
});

const withMods = (mods: Step["mods"], cb: () => void) => {
  if (!mods?.length) return cb();
  Keyboard.withModifierKeys({ alt: mods.includes("alt"), shift: mods.includes("shift"), ctrl: mods.includes("mod") }, cb);
};

beforeEach(() => {
  localStorage.clear();
  reseed(7);
});

describe("oracle scenarios", () => {
  for (const file of files) {
    it(file, async () => {
      const scenario = JSON.parse(fs.readFileSync(path.join(dir, file), "utf8"));
      await render(<Excalidraw handleKeyboardGlobally={true} />);
      const mouse = new Pointer("mouse");
      const snaps: ReturnType<typeof snapshot>[] = [];
      (scenario.steps as Step[]).forEach((s, i) => {
        withMods(s.mods, () => {
          if (s.key) Keyboard.keyPress(s.key);
          if (s.down) mouse.downAt(...s.down);
          if (s.move) mouse.moveTo(...s.move);
          if (s.up) mouse.upAt(...s.up);
          if (s.click) mouse.clickAt(...s.click);
          if (s.dblclick) mouse.doubleClickAt(...s.dblclick);
          if (s.undo) Keyboard.undo();
          if (s.redo) Keyboard.redo();
        });
        if (s.snap) snaps.push(snapshot(i));
      });
      snaps.push(snapshot("end"));
      fs.mkdirSync(out, { recursive: true });
      fs.writeFileSync(path.join(out, file), JSON.stringify({ name: scenario.name, source: "@excalidraw/excalidraw@0d9da45 (upstream test helpers)", snapshots: snaps }, null, 1) + "\n");
    });
  }
});
