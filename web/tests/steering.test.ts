import assert from "node:assert/strict";
import { test } from "node:test";
import { pointerVector, SteeringKeys, worldSteering } from "../src/steering.ts";

test("pointer drag preserves fractional magnitude and maps screen up to world up", () => {
  assert.deepEqual(pointerVector(0, 0), [0, 0]);
  assert.deepEqual(pointerVector(0.25, -0.5), [0.25, 0.5]);
  assert.deepEqual(pointerVector(-0.0001, 0), [-0.0001, 0]);
});

test("pointer drag saturates at the unit disk while preserving direction", () => {
  assert.deepEqual(pointerVector(3, -4), [0.6, 0.8]);
  assert.deepEqual(pointerVector(-2, 0), [-1, 0]);
});

test("gamepad and pointer add in world coordinates even with a small stick input", () => {
  assert.deepEqual(worldSteering([0.0001, 0], [0.5, 0.5]), [0.5001, 0.5]);
  assert.deepEqual(worldSteering([0, -0.5], [0.5, 0.5]), [0.5, 1]);
  assert.deepEqual(worldSteering([0.5, 0.5], [-0.5, 0.5]), [0, 0]);
  assert.deepEqual(worldSteering([0.0001, 0], [0, 0]), [0.0001, 0]);
  assert.deepEqual(worldSteering([0, 0], [0.5, 0.5]), [0.5, 0.5]);
  assert.deepEqual(worldSteering(undefined, [0.5, 0.5]), [0.5, 0.5]);
});

const plain = { metaKey: false, ctrlKey: false, altKey: false };

test("browser shortcuts neither steer nor count as handled", () => {
  for (const modifier of ["metaKey", "ctrlKey", "altKey"]) {
    const keys = new SteeringKeys();
    assert.equal(keys.press({ ...plain, code: "KeyS", [modifier]: true }), false);
    assert.equal(keys.axis("KeyW", "KeyS"), 0);
  }
});

test("a key let go while Cmd is held, which macOS does not report, stops steering", () => {
  const keys = new SteeringKeys();
  assert.equal(keys.press({ ...plain, code: "KeyW" }), true);
  assert.equal(keys.axis("KeyW", "KeyS"), 1);
  keys.press({ ...plain, code: "MetaLeft", metaKey: true });
  assert.equal(keys.axis("KeyW", "KeyS"), 0);
});
