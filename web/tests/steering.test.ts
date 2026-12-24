import assert from "node:assert/strict";
import { test } from "node:test";
import { deadZoneAround, pointerVector, SteeringKeys, StickRests, withDeadZone, worldSteering } from "../src/steering.ts";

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

test("a stick steers from zero at its dead zone's edge to full at full deflection", () => {
  assert.deepEqual(withDeadZone([0.06, 0.04], 0.15), [0, 0]);
  assert.deepEqual(withDeadZone([0, -0.25], 0.25), [0, -0]);
  assert.deepEqual(withDeadZone([0, -0.625], 0.25), [0, -0.5]);
  assert.deepEqual(withDeadZone([1, 0], 0.15), [1, 0]);
});

test("a dead zone keeps the stick's direction", () => {
  const [x, y] = withDeadZone([0.3, -0.4], 0.1);
  assert.ok(Math.abs(y / x + 4 / 3) < 1e-12);
});

test("a zero dead zone changes nothing", () => {
  assert.deepEqual(withDeadZone([0.06, -0.04], 0), [0.06, -0.04]);
  assert.deepEqual(withDeadZone([0, 0], 0), [0, 0]);
});

/** Flicks a stick out and lets it settle at each place in turn. */
function flick(rests: StickRests, places: [number, number][]): void {
  let timeMs = 0;
  for (const place of places) {
    for (const x of [.4, .9, 1, .5]) rests.watch(timeMs += 16, [x, 0]);
    for (let frame = 0; frame < 60; frame += 1) rests.watch(timeMs += 16, place);
  }
}

test("a dead zone set after a few flicks covers the farthest rest, whichever came last", () => {
  const rests = new StickRests();
  const places: [number, number][] = [[.05, 0], [-.08, .06], [0, .02]];
  flick(rests, places);
  const deadZone = deadZoneAround(rests.farthest!);
  assert.ok(deadZone > .1 && deadZone < .15, `${deadZone}`);
  for (const place of places) assert.deepEqual(withDeadZone(place, deadZone).map(Math.abs), [0, 0]);
});

test("a stick held out is no rest, and none makes the dead zone swallow the steering", () => {
  const rests = new StickRests();
  flick(rests, [[.7, .7], [1, 0]]);
  assert.equal(rests.farthest, undefined);
  flick(rests, [[.3, 0]]);
  assert.equal(deadZoneAround(rests.farthest!), .3);
  // It may have been a thumb that held it there.
  flick(rests, [[0, 0], [.01, 0], [0, .02], [0, 0], [.01, .01]]);
  assert.ok(deadZoneAround(rests.farthest!) < .05);
});
