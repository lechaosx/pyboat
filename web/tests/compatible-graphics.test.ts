import assert from "node:assert/strict";
import { test } from "node:test";
import { onlyCompatibleGraphics } from "../src/compatible-graphics.ts";

test("a capable device whose graphics process fails during the first request keeps the full graphics", async () => {
  let failed = false;
  const adapter = { features: new Set(["core-features-and-limits"]) };
  const requestAdapter = async () => failed ? adapter : (failed = true, null);
  assert.equal(await onlyCompatibleGraphics({ requestAdapter } as unknown as GPU), false);
});

test("a request that fails leaves the question to the engine, which explains the failure", async () => {
  const requestAdapter = () => Promise.reject(new Error("no graphics process"));
  assert.equal(await onlyCompatibleGraphics({ requestAdapter } as unknown as GPU), false);
});
