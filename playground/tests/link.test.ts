import { test } from "node:test";
import assert from "node:assert/strict";
import { presets } from "../src/controller-settings.ts";
import { lookDifferences, sceneFromQuery, sceneQuery, type DetailPresets, type Scene } from "../src/link.ts";

const details: DetailPresets = {
  low: { waves: "low", material: "low", caustics: "off" },
  medium: { waves: "medium", material: "medium", caustics: "soft" },
  high: { waves: "high", material: "high", caustics: "detailed" },
};
const defaults: Scene = {
  seed: "0x5eed", x: 0, y: 0, view: 480, height: 1000, time: 37, clock: 1,
  ...details.high, renderScale: 1, autoResolution: false, fps: 0, diagnostic: "scene", check: "none",
};
const reopened = (scene: Scene) => sceneFromQuery(sceneQuery(scene, defaults, details), defaults, details);

test("a link restores the scene it was made from", () => {
  const plain: Scene = { ...defaults, x: -7872, y: 960, view: 15, time: 446400 };
  assert.deepEqual(reopened(plain), plain);
  const everything: Scene = {
    seed: "42", x: 12.34, y: -29000.5, view: 2400, height: 350, time: 9072240.25, clock: 0,
    waves: "low", material: "high", caustics: "soft", renderScale: 0.75, autoResolution: true, fps: 30,
    diagnostic: "wind_surface", check: "coverage",
    boat: { shape: "Dinghy", sailor: { ...presets.Dinghy["strict"]!.settings, helm: "LoadAware" }, course: -90 },
  };
  assert.deepEqual(reopened(everything), everything);
  for (const shape of ["Dinghy", "Brig"] as const) {
    for (const { settings } of Object.values(presets[shape])) {
      const sailing: Scene = { ...plain, boat: { shape, sailor: settings, course: 180 } };
      assert.deepEqual(reopened(sailing), sailing);
    }
  }
});

test("a link names a graphics preset as the game's address does", () => {
  const query = new URLSearchParams(sceneQuery({ ...defaults, ...details.medium }, defaults, details));
  assert.equal(query.get("quality"), "medium");
  assert.equal(query.has("waves"), false);
  assert.equal(sceneFromQuery("?quality=low&waves=high", defaults, details).waves, "high");
  assert.equal(sceneFromQuery("?quality=low&waves=high", defaults, details).material, "low");
});

test("unreadable parts of a link fall back one by one", () => {
  const scene = sceneFromQuery("?seed=reef&x=12&y=&view=-3&time=NaN&quality=ultra&diagnostic=soup&check=direct&boat=Raft", defaults, details);
  assert.deepEqual(scene, { ...defaults, x: 12, view: 0.1 });
  assert.deepEqual(
    sceneFromQuery("?boat=Dinghy&sailor=gone", defaults, details).boat,
    { shape: "Dinghy", sailor: presets.Dinghy["simple"]!.settings, course: 0 },
  );
});

test("an address opens the start scene's boat unless it names a place", () => {
  const start: Scene = { ...defaults, x: -7872, boat: { shape: "Dinghy", sailor: presets.Dinghy["simple"]!.settings, course: 90 } };
  assert.deepEqual(sceneFromQuery("", start, details), start);
  assert.deepEqual(sceneFromQuery("?fps=30", start, details), { ...start, fps: 30 });
  assert.equal(sceneFromQuery("?x=12&y=5", start, details).boat, undefined);
  const { boat: _, ...left } = start;
  assert.deepEqual(sceneFromQuery(sceneQuery(left, start, details), start, details), left);
});

test("two looks differ in what was changed between them", () => {
  assert.deepEqual(lookDifferences(defaults, { ...defaults, x: 5 } as Scene, details), []);
  assert.deepEqual(lookDifferences(defaults, { ...defaults, ...details.low, fps: 30 }, details), ["visual detail", "frame limit"]);
  assert.deepEqual(lookDifferences(defaults, { ...defaults, material: "low", check: "grids" }, details), ["ground", "renderer check"]);
});
