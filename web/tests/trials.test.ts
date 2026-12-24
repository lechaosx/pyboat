import assert from "node:assert/strict";
import { test } from "node:test";
import { trials } from "../src/trials.ts";

test("few trials run at once", () => {
  assert.ok(Object.keys(trials).length <= 4, "Finish or remove a trial before you begin another.");
});
