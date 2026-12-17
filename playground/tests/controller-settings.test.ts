import { test } from "node:test";
import assert from "node:assert/strict";
import { changeAxis, presets, serialize, presetFor } from "../src/controller-settings.ts";

test("changing a policy keeps compatible choices and clears inapplicable modifiers", () => {
  const tuned = { ...presets.Dinghy["angle-canvas"].settings, side: "Directional", switching: "Travel", horizon: "16", helm: "FlowRelative" };
  const reset = changeAxis(tuned, "side", "Original");
  assert.equal(reset.helm, "FlowRelative");
  assert.equal(reset.switching, "None");
  const assist = presets.Brig["turn-only"].settings;
  assert.equal(changeAxis(assist, "gate", "Off").assist, "Blend");
});

test("each named configuration round-trips and changing one axis selects custom", () => {
  for (const shape of ["Dinghy", "Brig"] as const) {
    for (const [id, preset] of Object.entries(presets[shape])) {
      assert.equal(presetFor(shape, preset.settings), id);
      assert.notEqual(serialize(shape, preset.settings), serialize(shape === "Dinghy" ? "Brig" : "Dinghy", preset.settings));
    }
  }
  assert.equal(presetFor("Dinghy", { ...presets.Dinghy.strict.settings, helm: "LoadAware" }), "custom");
});

test("linked edits cannot install hidden settings on the other controller", () => {
  const direct = presets.Brig["angle-canvas"].settings;
  assert.deepEqual(changeAxis(direct, "assist", "Transfer"), direct);
  assert.deepEqual(changeAxis(direct, "horizon", "16"), direct);
  assert.deepEqual(changeAxis(direct, "switching", "Travel"), direct);
});
