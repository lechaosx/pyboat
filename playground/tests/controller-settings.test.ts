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

test("standard neutral retains path-aware backing", () => {
  const tuned = { ...presets.Brig["angle-canvas"].settings, neutral: "Smooth", path: "Guarded" };
  assert.deepEqual(changeAxis(tuned, "neutral", "Standard"), { ...tuned, neutral: "Standard" });
  assert.notEqual(serialize("Brig", tuned), serialize("Brig", { ...tuned, path: "Direct" }));
});

test("choosing a gate preserves the strategy regardless of neutral", () => {
  const tuned = { ...presets.Brig["angle-canvas"].settings, neutral: "Smooth", path: "Guarded" };
  const assisted = changeAxis(tuned, "gate", "Always");
  assert.equal(assisted.assist, "Blend");
  const quartic = changeAxis(assisted, "assist", "Quartic");
  assert.equal(changeAxis(quartic, "gate", "Quadrant").assist, "Quartic");
  assert.deepEqual(changeAxis(assisted, "gate", "Off"), tuned);
});

test("the three research presets switch by changing only assistance", () => {
  for (const shape of ["Dinghy", "Brig"] as const) {
    const forward = presets[shape]["research-forward"]?.settings;
    assert.ok(forward);
    for (const assist of ["Projected", "Astern"]) {
      const other = presets[shape]["research-" + assist.toLowerCase()]?.settings;
      assert.deepEqual(changeAxis(forward, "assist", assist), other);
      assert.deepEqual(changeAxis(other, "assist", "Forward"), forward);
    }
  }
});
