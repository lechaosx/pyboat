import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";
import { reloadIfOutdated } from "../src/freshness.ts";

const page = (version: string) => `<script type="module" src="./assets/index-${version}.js"></script>`;
const script = (version: string) => `https://example.com/game/assets/index-${version}.js`;
const idle = () => true;
let reloads = 0;
let answer: (signal: AbortSignal) => Promise<Response>;

beforeEach(() => {
  reloads = 0;
  const stored = new Map<string, string>();
  Object.assign(globalThis, {
    fetch: (_: string, { signal }: { signal: AbortSignal }) => answer(signal),
    location: { href: "https://example.com/game/", reload: () => { reloads += 1; } },
    sessionStorage: { getItem: (key: string) => stored.get(key) ?? null, setItem: (key: string, value: string) => { stored.set(key, value); } },
  });
});

test("the published version keeps running", async () => {
  answer = async () => new Response(page("a"));
  await reloadIfOutdated(script("a"), idle);
  assert.equal(reloads, 0);
});

test("versions that keep taking turns reload the page once each", async () => {
  for (const [running, published] of ["ab", "ba", "ab", "ba"]) {
    answer = async () => new Response(page(published!));
    await reloadIfOutdated(script(running!), idle);
  }
  assert.equal(reloads, 2);
});

test("a player who joined while the answer was on its way keeps playing", async () => {
  let playing = false;
  answer = async () => { playing = true; return new Response(page("b")); };
  await reloadIfOutdated(script("a"), () => !playing);
  assert.equal(reloads, 0);
  playing = false;
  answer = async () => new Response(page("b"));
  await reloadIfOutdated(script("a"), () => !playing);
  assert.equal(reloads, 1);
});

test("the page keeps running when the published version is unknown", async () => {
  answer = async () => new Response("Not found", { status: 404 });
  await reloadIfOutdated(script("a"), idle);
  answer = () => Promise.reject(new TypeError("Failed to fetch"));
  await reloadIfOutdated(script("a"), idle);
  assert.equal(reloads, 0);
});

test("the page stops waiting for an answer that never comes", { timeout: 1000 }, async (t) => {
  t.mock.method(AbortSignal, "timeout", () => AbortSignal.abort());
  answer = signal => new Promise((_, reject) => { if (signal?.aborted) reject(signal.reason); });
  await reloadIfOutdated(script("a"), idle);
  assert.equal(reloads, 0);
});
