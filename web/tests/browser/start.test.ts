// The page around the game, with a stand-in for the engine.
import assert from "node:assert/strict";
import { join } from "node:path";
import { after, before, test, type TestContext } from "node:test";
import { chromium, type Browser, type Page } from "playwright-core";
import { createServer, type ViteDevServer } from "vite";

let browser: Browser;
let site: ViteDevServer;

before(async () => {
  site = await createServer({
    root: join(import.meta.dirname, "../.."),
    resolve: { alias: { browser: join(import.meta.dirname, "engine.ts") } },
    server: { host: "127.0.0.1", port: 0, hmr: false },
  });
  await site.listen();
  const executablePath = process.env["CHROMIUM"];
  browser = await chromium.launch(executablePath ? { executablePath } : { channel: "chromium" });
  // The first load also compiles the page, which takes long on a busy machine.
  const timeout = 10 * 60_000;
  const page = await browser.newPage();
  await loadPage(page, timeout);
  await page.waitForFunction(() => window.startEngine, undefined, { timeout });
  await page.close();
});
after(async () => {
  await browser?.close();
  await site?.close();
});

async function loadPage(page: Page, timeout = 30_000): Promise<void> {
  // Not every machine has the WebGPU that the page asks for first.
  await page.addInitScript(() => { Object.defineProperty(navigator, "gpu", { value: {} }); });
  await page.goto(site.resolvedUrls!.local[0]!, { timeout });
}
async function openPage(t: TestContext): Promise<Page> {
  const context = await browser.newContext();
  t.after(() => context.close());
  const page = await context.newPage();
  await loadPage(page);
  return page;
}
async function startEngine(page: Page): Promise<void> {
  await page.waitForFunction(() => window.startEngine);
  await page.evaluate(() => window.startEngine());
  await page.waitForFunction(() => window.engine);
}
/** Lets the server answer, and waits until the page has seen it. */
async function answer(page: Page, state: string, roster: [string, string][] = []): Promise<void> {
  await page.evaluate(([state, roster]) => new Promise<void>((seen) => { Object.assign(window.engine, { state, roster, seen }); }), [state, roster] as const);
}
const calls = (page: Page): Promise<string[]> => page.evaluate(() => window.engine.calls.splice(0));

test("a visitor watches the others in turn, but after sinking their own wreck", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  const roster: [string, string][] = [["player-2", "Second"], ["player-1", "First"], ["player-3", "Third"]];
  await answer(page, "ready", roster);
  const watched = page.locator("#watched");
  assert.equal(await watched.textContent(), "Watching First, one of 3 at sea");
  await page.getByRole("button", { name: "Next boat" }).click();
  assert.equal(await watched.textContent(), "Watching Third, one of 3 at sea");
  await page.getByRole("button", { name: "Next boat" }).click();
  assert.equal(await watched.textContent(), "Watching Second, one of 3 at sea");
  assert.deepEqual(await calls(page), ["spectate player-1", "spectate player-3", "spectate player-2"]);

  await answer(page, "playing", roster);
  await answer(page, "dead", roster);
  assert.equal(await watched.textContent(), "3 at sea");
  assert.deepEqual(await calls(page), []);
});

test("a name being typed while the game starts is finished before sailing", async (t) => {
  const page = await openPage(t);
  await page.locator("#nickname").fill("");
  await page.keyboard.type("Old ");
  await startEngine(page);
  await answer(page, "loading");
  await page.keyboard.type("Mar");
  await answer(page, "ready");
  await page.keyboard.type(" ten");
  assert.equal(await page.locator("#nickname").inputValue(), "Old Mar ten");
  assert.deepEqual(await calls(page), []);
});

test("a captain keeps their name on the next visit and never sails without one", async (t) => {
  const page = await openPage(t);
  const name = page.locator("#nickname");
  const reload = async () => {
    await page.reload();
    await startEngine(page);
    await answer(page, "ready");
  };
  await reload();
  // Pasted from a table; the server takes no control characters.
  await name.fill("Old\tMarten");
  await reload();
  assert.equal(await name.inputValue(), "Old Marten");
  await name.fill("");
  await reload();
  assert.match(await name.inputValue(), /\w/);
  await name.fill(" ");
  await page.getByRole("button", { name: "Set sail" }).click();
  const [joined] = await calls(page);
  assert.match(joined!, /^join \w/);
  await reload();
  assert.equal(`join ${await name.inputValue()}`, joined);
});

test("Set sail pressed while the game loads waits for the game and for the name", async (t) => {
  const page = await openPage(t);
  const button = page.locator("#join");
  await button.click();
  assert.equal(await button.textContent(), "Sailing when it’s ready");
  await startEngine(page);
  const name = page.locator("#nickname");
  await name.fill("Old");
  await name.press("Enter");
  await name.fill("Old Mar");
  await answer(page, "ready");
  assert.deepEqual(await calls(page), []);
  await name.fill("Old Marten");
  await name.blur();
  await page.waitForFunction(() => window.engine.state === "joining");
  assert.deepEqual(await calls(page), ["join Old Marten"]);
  // The press is used up.
  await answer(page, "playing");
  await answer(page, "dead");
  assert.deepEqual(await calls(page), []);
});

for (const [reason, giveUp] of Object.entries<(page: Page) => Promise<unknown>>({
  "a second press": async page => {
    // Sooner it would be a double-click.
    await page.waitForTimeout(600);
    await page.locator("#join").click();
  },
  "Escape": page => page.keyboard.press("Escape"),
  "going to another window": page => page.evaluate(() => { window.dispatchEvent(new Event("blur")); }),
  "loading the page again": page => page.reload(),
})) test(`${reason} takes back a Set sail pressed too early`, async (t) => {
  const page = await openPage(t);
  const button = page.locator("#join");
  await button.click();
  await giveUp(page);
  assert.equal(await button.textContent(), "Set sail");
  await startEngine(page);
  await answer(page, "ready");
  assert.deepEqual(await calls(page), []);
});

test("a double-click presses Set sail once", async (t) => {
  const button = (await openPage(t)).locator("#join");
  await button.evaluate((button: HTMLButtonElement) => { button.click(); button.click(); });
  assert.equal(await button.textContent(), "Sailing when it’s ready");
});

test("a held Enter presses Set sail once", async (t) => {
  const page = await openPage(t);
  await page.locator("#join").focus();
  await page.keyboard.down("Enter");
  await page.waitForTimeout(600);
  // Without a release in between, this is the key's repeat.
  await page.keyboard.down("Enter");
  assert.equal(await page.locator("#join").textContent(), "Sailing when it’s ready");
});

test("nobody is put to sea while they are in another window", async (t) => {
  const page = await openPage(t);
  await page.locator("#join").click();
  await startEngine(page);
  await page.evaluate(() => { document.hasFocus = () => false; });
  await answer(page, "ready");
  assert.deepEqual(await calls(page), []);
});
