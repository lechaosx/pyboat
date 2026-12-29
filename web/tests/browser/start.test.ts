// The page around the game, with a stand-in for the engine.
import assert from "node:assert/strict";
import { join } from "node:path";
import { after, before, test, type TestContext } from "node:test";
import { chromium, type Browser, type Page, type Route } from "playwright-core";
import { createServer, type ViteDevServer } from "vite";
import { trials, type Trial } from "../../src/trials.ts";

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

async function loadPage(page: Page, timeout = 30_000, search = ""): Promise<void> {
  // Not every machine has the WebGPU that the page asks for first.
  await page.addInitScript(() => { Object.defineProperty(navigator, "gpu", { value: { requestAdapter: async () => ({}) } }); });
  await page.goto(site.resolvedUrls!.local[0]! + search, { timeout });
}
async function openPage(t: TestContext, beside?: Page, prepare?: () => void, clockStart?: string): Promise<Page> {
  const context = beside?.context() ?? await browser.newContext();
  if (!beside) t.after(() => context.close());
  const page = await context.newPage();
  // Before the page loads: the clock can't clear a timer set without it.
  if (clockStart) await page.clock.install({ time: clockStart });
  if (prepare) await page.addInitScript(prepare);
  await loadPage(page);
  return page;
}
/** The same visitor's next page, on a touch screen, after they left this one. */
async function phoneBeside(t: TestContext, page: Page): Promise<Page> {
  // A page that ends without telling, or is still starting, would count as one that died.
  await page.waitForFunction(() => window.startEngine);
  await page.evaluate(() => { window.dispatchEvent(new Event("pagehide")); });
  return openPage(t, page, () => {
    const { matchMedia } = window;
    window.matchMedia = (query) => query === "(pointer: coarse)" ? { matches: true } as MediaQueryList : matchMedia.call(window, query);
  });
}
async function startEngine(page: Page): Promise<void> {
  await page.waitForFunction(() => window.startEngine);
  await page.evaluate(() => window.startEngine());
  await page.waitForFunction(() => window.engine);
}
/** A page with its engine and a clock that only the test moves on, however slow the machine is. */
async function startOnStoppedClock(t: TestContext): Promise<Page> {
  const page = await openPage(t, undefined, undefined, "2026-06-01T12:00:00Z");
  await startEngine(page);
  // Far beyond the time that loading takes: the clock can't stop in the past.
  await page.clock.pauseAt("2026-06-01T18:00:00Z");
  return page;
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

test("a visitor still watches the same boat after a lost connection", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  const roster: [string, string][] = [["player-1", "First"], ["player-2", "Second"]];
  await answer(page, "ready", roster);
  await page.getByRole("button", { name: "Next boat" }).click();
  await calls(page);
  await answer(page, "lost", []);
  await page.waitForFunction(() => window.engine.state === "connecting");
  assert.deepEqual(await calls(page), ["reconnect", "spectate player-2"]);
  await answer(page, "ready", roster);
  assert.equal(await page.locator("#watched").textContent(), "Watching Second, one of 2 at sea");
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

const buttons = { A: 0, B: 1, X: 2, Y: 3, RT: 7, Menu: 9, Down: 13, Right: 15 };
type Button = keyof typeof buttons;
/** Lets the page see a gamepad with this button held and the left stick there. */
const gamepad = (page: Page, button?: Button, axes = [0, 0]): Promise<void> => page.evaluate(async ([held, axes]) => {
  const pad = { connected: true, axes, buttons: Array.from({ length: 17 }, (_, at) => ({ pressed: at === held })) } as unknown as Gamepad;
  navigator.getGamepads = () => [pad];
  window.dispatchEvent(new Event("gamepadconnected"));
  for (let frame = 0; frame < 3; frame += 1) await new Promise(requestAnimationFrame);
}, [button && buttons[button], axes] as const);
const press = async (page: Page, button: Button, axes?: number[]) => {
  await gamepad(page, button, axes);
  await gamepad(page, undefined, axes);
};
const focused = (page: Page) => page.evaluate(() => document.activeElement!.id);
const pressUntilOn = async (page: Page, id: string) => {
  for (let presses = 0; await focused(page) !== id; presses += 1) {
    assert.ok(presses < 30, `#${id} was not reached`);
    await press(page, "Down");
  }
};

test("the steering hint fits the input in use and leaves for good once that has steered", async (t) => {
  const page = await openPage(t);
  const hint = page.locator("#steering-hint");
  const sail = async () => {
    await startEngine(page);
    await answer(page, "playing");
  };
  await sail();
  assert.match(await hint.innerText(), /W, A, S and D/);
  await page.keyboard.press("KeyX");
  assert.ok(await hint.isVisible());
  await page.keyboard.down("KeyW");
  await hint.waitFor({ state: "hidden" });
  await page.keyboard.up("KeyW");

  await page.reload();
  await sail();
  assert.ok(await hint.isHidden());
  await gamepad(page, "A");
  assert.match(await hint.innerText(), /left stick/);
  await gamepad(page, undefined, [0, -1]);
  await hint.waitFor({ state: "hidden" });
});

test("the gamepad's A button presses Set sail once", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "ready");
  await gamepad(page, "A");
  assert.equal((await calls(page)).length, 1);
  await answer(page, "playing");
  await answer(page, "dead");
  assert.deepEqual(await calls(page), []);
  await gamepad(page);
  await gamepad(page, "A");
  assert.equal((await calls(page)).length, 1);
});

test("a gamepad alone sails, opens the menu, changes a setting and sails on", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await page.evaluate(() => {
    window.steered = [];
    window.engine.set_player_input = (...input: number[]) => { window.steered.push(input); };
  });
  /** Whether the boat was told to go anywhere while the stick is there. */
  const steers = async (axes: number[]) => {
    await page.evaluate(() => { window.steered = []; });
    await gamepad(page, undefined, axes);
    return page.evaluate(() => window.steered.some((input) => input.some(Boolean)));
  };
  await answer(page, "ready");
  await press(page, "A");
  assert.match((await calls(page)).join(), /^join /);
  await answer(page, "playing");
  assert.ok(await steers([0, -1]));

  await press(page, "Menu");
  assert.ok(!await steers([0, -1]), "the stick steers behind the menu");
  await gamepad(page);
  await pressUntilOn(page, "graphics-open");
  await press(page, "A");
  await pressUntilOn(page, "stick-dead-zone");
  await press(page, "Right");
  const deadZone = page.locator("#stick-dead-zone");
  await page.locator("#stick-calibrate").waitFor();
  await press(page, "A");
  assert.equal(await deadZone.inputValue(), "0.16");
  await gamepad(page, undefined, [0, 1]);
  assert.equal(await focused(page), "stick-calibrate");
  await press(page, "A");
  assert.equal(await deadZone.inputValue(), "0.02");
  await press(page, "B");
  // The stick is held out while the menu closes.
  await gamepad(page, undefined, [0, -1]);
  await press(page, "B", [0, -1]);
  assert.ok(await page.locator("#welcome").isHidden());
  assert.ok(!await steers([0, -1]), "the held stick jerks the boat");
  assert.ok(!await steers([0, -.4]), "the stick jerks the boat on its way back");
  await gamepad(page);
  assert.ok(await steers([0, -1]));
});

test("a drag steers from where it began, fully at the wheel's rim, until it ends or the window changes", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "playing");
  const orders = () => page.evaluate(() => new Promise<number[]>((resolve) => {
    window.engine.set_player_input = (...input: number[]) => { resolve(input); };
  }));
  const wheel = page.locator(".pointer-helm");
  await page.mouse.move(300, 300);
  await page.mouse.down();
  assert.deepEqual(await orders(), [0, 0, 0, 0]);
  assert.ok(await wheel.isVisible());
  await page.mouse.move(332, 268);
  assert.deepEqual(await orders(), [0, 0, .5, .5]);
  await page.keyboard.down("KeyW");
  await page.mouse.move(300, 500);
  assert.deepEqual(await orders(), [1, 0, 0, -1]);
  await page.keyboard.up("KeyW");
  await page.mouse.up();
  assert.deepEqual(await orders(), [0, 0, 0, 0]);
  assert.ok(await wheel.isHidden());

  await page.mouse.down();
  await page.mouse.move(364, 500);
  assert.deepEqual(await orders(), [0, 0, 1, 0]);
  await page.setViewportSize({ width: 900, height: 700 });
  await wheel.waitFor({ state: "hidden" });
  assert.deepEqual(await orders(), [0, 0, 0, 0]);
});

test("a stick too worn to rest in its dead zone still steers", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await page.evaluate(() => {
    window.steered = [];
    window.engine.set_player_input = (...input: number[]) => { window.steered.push(input); };
  });
  await gamepad(page, undefined, [.2, 0]);
  await answer(page, "playing");
  await gamepad(page, undefined, [.2, -.9]);
  assert.ok(await page.evaluate(() => window.steered.some((input) => input.some(Boolean))));
});

test("a gamepad starts a salvage run and another one after it", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "ready");
  await pressUntilOn(page, "salvage");
  await press(page, "A");
  assert.deepEqual(await calls(page), ["salvage"]);
  await answer(page, "salvaged");
  await press(page, "A");
  assert.deepEqual(await calls(page), ["salvage"]);
});

test("a gamepad suggests other names but keeps a typed one", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "ready");
  const name = page.locator("#nickname");
  const suggested = await name.inputValue();
  await pressUntilOn(page, "nickname");
  await press(page, "A");
  assert.notEqual(await name.inputValue(), suggested);
  await name.fill("My own name");
  await press(page, "A");
  assert.equal(await name.inputValue(), "My own name");
});

const reconnected = (page: Page) => page.waitForFunction(() => window.engine.state === "connecting");

test("a trouble while the game loads takes back Set sail, also from under a half-typed name", async (t) => {
  const page = await openPage(t);
  await page.locator("#join").click();
  await startEngine(page);
  await page.locator("#nickname").fill("Old Mar");
  await answer(page, "lost");
  await page.getByRole("heading", { name: "Connection lost" }).waitFor();
  await reconnected(page);
  await answer(page, "ready");
  assert.deepEqual(await calls(page), ["reconnect"]);
  assert.equal(await page.locator("#join").textContent(), "Set sail");
});

test("a long trouble is tried less often", async (t) => {
  const page = await startOnStoppedClock(t);
  const triesInAMinute = async () => {
    await calls(page);
    for (let second = 0; second < 60; second += 1) {
      await page.evaluate(() => { window.engine.state = "unreachable"; });
      await page.clock.runFor(1000);
    }
    return (await calls(page)).length;
  };
  const first = await triesInAMinute();
  await page.clock.runFor(300_000);
  const later = await triesInAMinute();
  assert.ok(first >= 8 && later >= 1 && later <= 3, `${first} tries in the first minute, ${later} in a later one`);
});

/** Puts the player at sea on a stopped clock. */
async function sail(t: TestContext): Promise<Page> {
  const page = await startOnStoppedClock(t);
  await become(page, "playing");
  return page;
}
const silence = (page: Page) => page.evaluate(() => { window.engine.heardMs = Date.now(); });
/** The state that a new connection gets into, or a lost one, and what the page makes of it in the time after. */
async function become(page: Page, state: string, ms = 100): Promise<void> {
  await page.evaluate((state) => { window.engine.state = state; }, state);
  await page.clock.runFor(ms);
}

test("a silent connection counts down over the sea until the player is back at the helm", async (t) => {
  const page = await sail(t);
  const message = page.locator("#lost"), menu = page.locator("#welcome");
  await silence(page);
  await page.clock.runFor(800);
  assert.ok(await message.isHidden(), "a short gap shows nothing");
  await page.clock.runFor(700);
  assert.ok(await message.isVisible());
  assert.match(await message.innerText(), /Connection lost.*\b29$/s);

  await become(page, "lost");
  assert.deepEqual(await calls(page), ["seek boat"]);
  await become(page, "unreachable", 10_000);
  assert.ok((await calls(page)).every((call) => call === "seek boat"));
  assert.match(await message.innerText(), /\b19$/);
  assert.ok(await menu.isHidden());

  await page.evaluate(() => { delete window.engine.heardMs; });
  await become(page, "playing");
  assert.ok(await message.isHidden() && await menu.isHidden());
});

test("a new connection that gets no answer is given up for another", async (t) => {
  const page = await sail(t);
  await become(page, "lost", 10_000);
  const sought = await calls(page);
  assert.ok(sought.length >= 2 && sought.length <= 4, sought.join());
});

test("when the time is up the player is out of the match and gets no boat back unasked", async (t) => {
  const page = await sail(t);
  const oldKey = await page.evaluate(() => window.engine.boatKey);
  await become(page, "lost");
  await become(page, "unreachable", 31_000);
  assert.ok(await page.locator("#lost").isHidden());
  assert.ok(await page.getByRole("heading", { name: "Connection lost" }).isVisible());
  assert.match(await page.locator("#status").innerText(), /boat is gone/);
  const made = (await calls(page)).filter((call) => call !== "seek boat");
  const newKey = /^forget boat ([0-9a-f]{32})$/.exec(made[0]!)![1];
  assert.notEqual(newKey, oldKey);
  assert.equal(await page.evaluate(() => localStorage.getItem("boat-key")), newKey);
  assert.equal(made[1], "reconnect");

  await become(page, "unreachable");
  await calls(page);
  await page.getByRole("button", { name: "Try now" }).click();
  assert.deepEqual(await calls(page), ["reconnect"]);
  await become(page, "ready");
  assert.match(await page.locator("#status").innerText(), /new one is ready/);
  assert.ok(await page.getByRole("button", { name: "Set sail" }).isVisible());
});

test("a page that slept still looks for the boat before it gives it up", async (t) => {
  const page = await sail(t);
  await silence(page);
  await page.clock.fastForward(45_000);
  await become(page, "lost", 500);
  assert.ok(await page.locator("#lost").isHidden());
  await page.clock.runFor(3000);
  assert.match(await page.locator("#lost").innerText(), /\b7$/);
  assert.ok((await calls(page)).every((call) => call === "seek boat"));
  await page.clock.runFor(8000);
  assert.ok(await page.getByRole("heading", { name: "Connection lost" }).isVisible());
});

/** From the next picture on, one comes only every so often, while the page's timers run on. */
const drawEvery = (page: Page, ms: number) => page.evaluate((ms) => {
  window.requestAnimationFrame = (draw) => window.setTimeout(() => draw(performance.now()), ms);
}, ms);

test("a player whose device takes seconds for a picture hears of the lost connection too", async (t) => {
  const page = await sail(t);
  await drawEvery(page, 4000);
  await silence(page);
  await page.clock.runFor(9000);
  assert.ok(await page.locator("#lost").isVisible());
  assert.match(await page.locator("#lost").innerText(), /Connection lost.*\b2\d$/s);
  await become(page, "unreachable", 30_000);
  assert.ok(await page.getByRole("heading", { name: "Connection lost" }).isVisible());
  assert.match(await page.locator("#status").innerText(), /boat is gone/);
});

test("a page behind another tab still looks for the boat before it gives it up", async (t) => {
  const page = await sail(t);
  await drawEvery(page, 45_000);
  await silence(page);
  await page.clock.runFor(44_900);
  await page.evaluate(() => { document.dispatchEvent(new Event("visibilitychange")); });
  await drawEvery(page, 16);
  await become(page, "lost", 500);
  assert.ok(await page.locator("#lost").isHidden());
  await page.clock.runFor(3000);
  assert.match(await page.locator("#lost").innerText(), /\b7$/);
  assert.ok((await calls(page)).every((call) => call === "seek boat"));
});

test("a device that sets its clock back still tells of a lost connection and ends the search", async (t) => {
  const page = await sail(t);
  const message = page.locator("#lost");
  const setClockBack = async () => page.clock.setSystemTime(await page.evaluate(() => Date.now() - 3_600_000));
  await page.clock.fastForward(45_000);
  await setClockBack();
  await silence(page);
  await page.clock.runFor(1500);
  assert.ok(await message.isVisible(), "set back after waking");

  await become(page, "unreachable");
  await setClockBack();
  await page.clock.runFor(1500);
  assert.ok(await message.isVisible(), "set back during the loss");
  await page.clock.runFor(30_000);
  assert.ok(await page.getByRole("heading", { name: "Connection lost" }).isVisible());
});

test("a boat that is left while the message shows stays left", async (t) => {
  const page = await sail(t);
  await silence(page);
  await page.clock.runFor(1500);
  await page.getByRole("button", { name: "Menu" }).click();
  await page.getByRole("button", { name: "Leave boat" }).click();
  assert.match((await calls(page)).join(), /^forget boat \w+,reconnect$/);
});

test("a server that answers in the last moment still gives the boat back", async (t) => {
  const page = await sail(t);
  await become(page, "lost");
  await become(page, "unreachable", 29_000);
  await become(page, "loading", 3000);
  assert.match(await page.locator("#lost").innerText(), /your boat…\s*$/);
  await page.evaluate(() => { delete window.engine.heardMs; });
  await become(page, "playing");
  assert.ok((await calls(page)).every((call) => call === "seek boat"));
  assert.ok(await page.locator("#welcome").isHidden());
});

for (const [end, waitMs, name] of [
  ["lost", 100, "falls silent"], ["loading", 5000, "never shows the boat"],
] as const) test(`a connection that opens but ${name} doesn't stretch the search`, async (t) => {
  const page = await sail(t);
  await become(page, "lost");
  await become(page, "loading", 31_000);
  await calls(page);
  await become(page, end, waitMs);
  assert.match((await calls(page)).join(), /^forget boat \w+,reconnect$/);
  assert.match(await page.locator("#status").innerText(), /boat is gone/);
});

for (const [found, title, message] of [
  ["dead", "Your boat sank", /^$/],
  ["ready", "Under sail", /lost the connection to your boat/],
  ["restarting", "The server is restarting", /new match/],
  ["full", "The match is full", /get your boat back/],
] as const) test(`a player who comes back to a ${found} state hears of it in the menu`, async (t) => {
  const page = await sail(t);
  await become(page, "lost");
  await become(page, found);
  assert.ok(await page.locator("#lost").isHidden());
  assert.ok(await page.getByRole("heading", { name: title }).isVisible());
  assert.match(await page.locator("#status").innerText(), message);
});

test("the menu stays open while the page looks for the boat, and offers to leave it", async (t) => {
  const page = await sail(t);
  await page.getByRole("button", { name: "Menu" }).click();
  await become(page, "lost");
  await become(page, "playing");
  assert.ok(await page.locator("#welcome").isVisible());
  await become(page, "lost");
  await calls(page);
  await page.getByRole("button", { name: "Leave boat" }).click();
  const made = await calls(page);
  assert.match(made.join(), /^(seek boat,)*forget boat \w+,reconnect$/);
  await become(page, "ready");
  assert.doesNotMatch(await page.locator("#status").innerText(), /your boat/);
});

test("a match that ended keeps no boat, whatever goes wrong next", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "playing");
  await answer(page, "lost");
  for (const trouble of ["restarting", "lost", "incompatible"]) {
    await answer(page, trouble);
    assert.doesNotMatch(await page.locator("#status").innerText(), /your boat/);
  }
  await answer(page, "ready");
  assert.match(await page.locator("#status").innerText(), /new match/);
});

test("a page returns to its boat after a reload and after it was closed, but not beside itself", async (t) => {
  const keyOf = async (page: Page) => {
    await startEngine(page);
    return page.evaluate(() => window.engine.boatKey);
  };
  const first = await openPage(t);
  const key = await keyOf(first);
  assert.match(key, /^[0-9a-f]{32}$/);
  await first.reload();
  assert.equal(await keyOf(first), key);
  const second = await openPage(t, first);
  assert.notEqual(await keyOf(second), key);
  await first.close();
  const third = await openPage(t, second);
  assert.equal(await keyOf(third), key);
});

for (const [browser, prepare] of Object.entries({
  "refuses locks": () => { navigator.locks.request = () => Promise.reject(new DOMException("Storage is blocked", "SecurityError")); },
  "has no locks": () => { Object.defineProperty(navigator, "locks", { value: undefined }); },
})) test(`the game starts in a browser that ${browser}`, async (t) => {
  const page = await openPage(t, undefined, prepare);
  await startEngine(page);
  assert.match(await page.evaluate(() => window.engine.boatKey), /^[0-9a-f]{32}$/);
});

test("a press held while the page returns to the boat is used up by that", async (t) => {
  const page = await openPage(t);
  await page.locator("#join").click();
  await startEngine(page);
  await answer(page, "playing");
  await answer(page, "dead");
  assert.deepEqual(await calls(page), []);
  assert.equal(await page.locator("#join").innerText(), "Set sail again");
});

test("one press waits for a place in a full match, with the others in view", async (t) => {
  const page = await openPage(t);
  const button = page.locator("#join");
  await startEngine(page);
  const others: [string, string][] = [["player-1", "First"], ["player-2", "Second"]];
  await answer(page, "crowded", others);
  assert.equal(await page.locator("#welcome-title").innerText(), "The match is full");
  await button.click();
  assert.equal(await button.innerText(), "Stop waiting");
  await page.getByRole("button", { name: "Next boat" }).click();
  assert.deepEqual(await calls(page), ["spectate player-1", "spectate player-2"]);
  await answer(page, "ready", others);
  assert.match((await calls(page)).join(), /join/);
  // Someone else was quicker.
  await answer(page, "crowded", others);
  assert.equal(await button.innerText(), "Stop waiting");
  await answer(page, "ready", others);
  assert.match((await calls(page)).join(), /join/);
});

for (const [place, go] of Object.entries<(page: Page) => Promise<unknown>>({
  // As Android's Back leaves it, which only hides the keyboard.
  "the name": page => page.locator("#nickname").focus(),
  "the settings": page => page.getByRole("button", { name: "Settings" }).click(),
})) test(`a player who waits in ${place} still gets the free place`, async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "crowded");
  await page.locator("#join").click();
  await go(page);
  await answer(page, "ready");
  await page.waitForFunction(() => window.engine.state === "joining");
  await answer(page, "playing");
  assert.ok(await page.getByRole("button", { name: "Menu" }).isVisible());
});

test("a press holds while a full server turns the page away", async (t) => {
  const page = await openPage(t);
  const button = page.locator("#join");
  await startEngine(page);
  await answer(page, "full");
  await button.click();
  await reconnected(page);
  assert.equal(await button.innerText(), "Stop waiting");
  await answer(page, "full");
  await reconnected(page);
  await answer(page, "ready");
  assert.match((await calls(page)).join(), /^reconnect,reconnect,join /);
});

test("a player can stop waiting for a place", async (t) => {
  const page = await openPage(t);
  const button = page.locator("#join");
  await startEngine(page);
  for (const stop of [
    () => page.keyboard.press("Escape"),
    () => page.evaluate(() => { window.dispatchEvent(new Event("blur")); }),
  ]) {
    await answer(page, "crowded");
    await button.click();
    assert.equal(await button.innerText(), "Stop waiting");
    await stop();
    assert.equal(await button.innerText(), "Wait for a place");
    await answer(page, "ready");
    assert.deepEqual(await calls(page), []);
    // Sooner the next press would be a double-click.
    await page.waitForTimeout(600);
  }
});

test("a restarting server is named until it is back, then the new match", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "playing");
  await answer(page, "restarting");
  const title = page.locator("#welcome-title");
  assert.equal(await title.innerText(), "The server is restarting");
  await reconnected(page);
  await answer(page, "unreachable");
  assert.equal(await title.innerText(), "The server is restarting");
  await reconnected(page);
  await answer(page, "ready");
  assert.match(await page.locator("#status").innerText(), /new match/);
});

test("losing the connection leaves a visitor in the settings and claims no lost boat", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "ready");
  await page.getByRole("button", { name: "Settings" }).click();
  await answer(page, "lost");
  await reconnected(page);
  await answer(page, "unreachable");
  assert.ok(await page.getByRole("heading", { name: "Settings" }).isVisible());
  await page.getByRole("button", { name: "Done" }).click();
  await reconnected(page);
  await answer(page, "ready");
  await page.getByRole("button", { name: "Set sail" }).click();
  await answer(page, "lost");
  await reconnected(page);
  await answer(page, "ready");
  assert.doesNotMatch(await page.locator("#status").innerText(), /your boat/);
});

test("the page changes nothing while no new frame is drawn", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "playing");
  const changes = await page.evaluate(async () => {
    const refreshes = async (count: number) => { while (count--) await new Promise(requestAnimationFrame); };
    window.engine.presented_frames = () => 1;
    await refreshes(2);
    let changes = 0;
    // Writing an attribute's own value again is reported, but costs no layout.
    const changed = (record: MutationRecord) => record.type !== "attributes" || record.oldValue !== (record.target as Element).getAttribute(record.attributeName!);
    new MutationObserver(records => { changes += records.filter(changed).length; }).observe(document.body, { subtree: true, childList: true, attributeOldValue: true, characterData: true });
    await refreshes(30);
    return changes;
  });
  assert.equal(changes, 0);
});

test("a salvage run needs no server, tells its result and starts again only when asked", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "unreachable");
  await page.getByRole("button", { name: "Salvage run" }).click();
  assert.deepEqual(await calls(page), ["salvage"]);
  await answer(page, "salvaging");
  await page.getByRole("button", { name: "Menu" }).click();
  await page.getByRole("button", { name: "Keep sailing" }).click();
  assert.doesNotMatch(await page.locator("#run").innerText(), /full/);
  await page.evaluate(() => { window.engine.run = [360, 0, 0.9, 0, 1, 0, 1, 80, 0, 40]; });
  await page.locator("#run").getByText("Hold full").waitFor();
  const troubled = async (trouble: Record<string, number>, shown: string): Promise<void> => {
    await page.evaluate(({ water = 0, aground = 0, leaks = 0, rising = 0, unattended = 0, pushing = 0, ashore = 0, heavy = 0, mended = 0, damaged = 0 }) => {
      window.engine.run = [360, 0, 0.9, water, 1, 0, 1, 80, 0, 40, aground, leaks, rising, unattended, pushing, ashore, heavy, mended, damaged];
    }, trouble);
    await page.locator("#run").getByText(shown).waitFor();
  };
  const wet = { water: 0.1 };
  await troubled({ ...wet, rising: 1 }, "Taking on water");
  await troubled({ ...wet, rising: 1, unattended: 1 }, "Nobody bailing");
  await troubled({ ...wet, leaks: 1, rising: 1, unattended: 1 }, "Holed, nobody bailing");
  await troubled({ ...wet, leaks: 1, rising: 1 }, "Holed, filling");
  await troubled(wet, "Crew bailing");
  await troubled({ pushing: 1 }, "Crew pushing");
  assert.equal(await page.locator("#row span").innerText(), "Push off");
  await troubled({ aground: 1, pushing: 1, ashore: 1 }, "Pushing ashore");
  await troubled({ aground: 1, pushing: 1, heavy: 1 }, "Too heavy to push");
  await troubled({ aground: 1 }, "Aground");
  await troubled({ ...wet, mended: 1, damaged: 1 }, "Being mended");
  await troubled({ ...wet, mended: 1 }, "Hull mended");

  await page.getByRole("button", { name: "Menu" }).click();
  await page.getByRole("button", { name: "Finish the run" }).click();
  assert.deepEqual(await calls(page), ["finish"]);
  await page.evaluate(() => { window.engine.run = [60, 240, 0.6, 0, 0, 0, 1, 80, 0, 40]; });
  await answer(page, "salvaged");
  assert.match(await page.locator("#status").innerText(), /earned 240 coins.* another 60 /);
  assert.deepEqual(await calls(page), []);
  await page.getByRole("button", { name: "Sail again" }).click();
  assert.deepEqual(await calls(page), ["salvage"]);

  await page.evaluate(() => { window.engine.run = [0, 0, 0, 1, 0, 1, 1, 80, 0, 40]; });
  await answer(page, "salvaged");
  await page.getByRole("heading", { name: "Your boat went down" }).waitFor();
  await page.getByRole("button", { name: "Leave the run" }).click();
  assert.deepEqual(await calls(page), ["reconnect"]);
  await answer(page, "ready");
  await page.getByRole("button", { name: "Set sail" }).click();
  assert.equal((await calls(page)).length, 1);
});

test("a run offers its end at sea when the boat is aground", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "ready");
  await page.getByRole("button", { name: "Salvage run" }).click();
  await answer(page, "salvaging");
  const finish = page.getByRole("button", { name: "Finish the run" });
  assert.equal(await finish.isVisible(), false);
  await calls(page);
  await page.evaluate(() => { window.engine.run = [0, 0, 0, 0, 0, 0, 1, 80, 0, 40, 1]; });
  await finish.click();
  assert.deepEqual(await calls(page), ["finish"]);
  await page.getByRole("button", { name: "Menu" }).click();
  assert.equal(await finish.count(), 1);
  await page.getByRole("button", { name: "Keep sailing" }).click();
  await page.evaluate(() => { window.engine.run = [0, 0, 0, 0, 0, 0, 1, 80, 0, 40, 0]; });
  await finish.waitFor({ state: "hidden" });

  await page.evaluate(() => { window.engine.run = [0, 0, 0, 0, 0, 0, 1, 80, 0, 40, 1]; });
  await page.locator("#run").getByText("Aground").waitFor();
  assert.equal(await page.locator("#row span").innerText(), "Push off");
  await press(page, "Y");
  assert.deepEqual(await calls(page), ["finish"]);
});

test("in a salvage run keys, buttons and a gamepad row and throw cargo out while they are held", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "ready");
  await page.getByRole("button", { name: "Salvage run" }).click();
  await answer(page, "salvaging");
  const does = async (oars: boolean, throws: boolean): Promise<void> => {
    await page.waitForFunction(wanted => String(window.engine.actions) === wanted, String([oars, throws]));
  };
  await does(false, false);
  await page.keyboard.down("Space");
  await does(true, false);
  await page.keyboard.up("Space");
  await does(false, false);
  assert.equal(await page.locator("#throw").isVisible(), false);
  await page.evaluate(() => { window.engine.run = [60, 0, 0.1, 0, 0, 0, 1, 80, 0, 40]; });
  await page.locator("#throw").hover();
  await page.mouse.down();
  await does(false, true);
  await page.mouse.up();
  await does(false, false);
  await gamepad(page, "RT");
  await does(true, false);
  await gamepad(page, "X");
  await does(false, true);
  await gamepad(page);
  await page.keyboard.down("KeyE");
  await does(false, true);
  await page.getByRole("button", { name: "Menu" }).click();
  await does(false, false);
});

test("Space held for the oars starts no other run when the boat goes down", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "ready");
  await page.getByRole("button", { name: "Salvage run" }).click();
  await answer(page, "salvaging");
  await calls(page);
  await page.keyboard.down("Space");
  await answer(page, "salvaged");
  await page.getByRole("button", { name: "Sail again" }).focus();
  await page.keyboard.down("Space");
  await page.keyboard.up("Space");
  assert.deepEqual(await calls(page), []);
  await page.keyboard.press("Space");
  assert.deepEqual(await calls(page), ["salvage"]);
});

test("Set sail pressed while a salvage run loads doesn't join the match after it", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "ready");
  await page.getByRole("button", { name: "Salvage run" }).click();
  await page.getByRole("button", { name: "Set sail" }).click();
  await answer(page, "salvaging");
  await page.getByRole("button", { name: "Menu" }).click();
  await page.getByRole("button", { name: "Finish the run" }).click();
  await answer(page, "salvaged");
  await page.getByRole("button", { name: "Leave the run" }).click();
  await answer(page, "ready");
  assert.deepEqual(await calls(page), ["salvage", "finish", "reconnect"]);
});

/** Lets a test see the page's sound outputs. */
const listen = (): void => {
  window.sounds = [];
  window.AudioContext = class extends AudioContext {
    constructor(options: AudioContextOptions) { super(options); window.sounds.push(this); }
  };
};
const sounds = (page: Page): Promise<string[]> => page.evaluate(() => window.sounds.map((sound) => sound.state));
const soundBecomes = (page: Page, state: string) => page.waitForFunction((state) => window.sounds[0]?.state === state, state);

test("sound begins with the first press, and Mute silences it for good", async (t) => {
  const page = await openPage(t, undefined, listen);
  await startEngine(page);
  await answer(page, "ready");
  assert.deepEqual(await sounds(page), []);
  await page.getByRole("button", { name: "Settings" }).click();
  await soundBecomes(page, "running");
  await page.getByRole("checkbox", { name: "Mute" }).check();
  await soundBecomes(page, "suspended");
  await page.reload();
  await startEngine(page);
  await answer(page, "ready");
  await page.getByRole("button", { name: "Settings" }).click();
  assert.ok(await page.getByRole("checkbox", { name: "Mute" }).isChecked());
  assert.deepEqual(await sounds(page), []);
  await page.getByRole("checkbox", { name: "Mute" }).uncheck();
  await soundBecomes(page, "running");
});

test("a finger that only steers after a Set sail tapped too early hears the sea", async (t) => {
  const context = await browser.newContext({ hasTouch: true });
  t.after(() => context.close());
  const page = await context.newPage();
  await page.addInitScript(listen);
  const { promise: tapped, resolve: runScript } = Promise.withResolvers<void>();
  await page.route("**/src/main.ts", async (route) => { await tapped; await route.continue(); });
  const loaded = loadPage(page);
  await page.locator("#join").tap();
  runScript();
  await loaded;
  await startEngine(page);
  await answer(page, "ready");
  await page.waitForFunction(() => window.engine.state === "joining");
  await answer(page, "playing");
  const finger = await context.newCDPSession(page);
  await finger.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: 300, y: 300 }] });
  await finger.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: 360, y: 240 }] });
  await finger.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await soundBecomes(page, "running");
});

/** Sails with a first download of the recordings that ends like this. */
async function sailWithout(t: TestContext, ending: (route: Route) => Promise<void>) {
  const page = await openPage(t, undefined, () => {
    const wait = window.setTimeout;
    window.longWaits = [];
    window.setTimeout = ((done: () => void, ms?: number) => ms! >= 10_000 ? window.longWaits.push(done) : wait(done, ms)) as typeof setTimeout;
  });
  await page.addInitScript(listen);
  await page.reload();
  let downloads = 0;
  await page.route("**/sounds/sea.opus*", (route) => (downloads += 1) === 1 ? ending(route) : route.continue());
  await startEngine(page);
  await answer(page, "playing");
  const missing = page.waitForEvent("console", (message) => message.text().includes("recorded sounds are missing"));
  await page.keyboard.press("w");
  await missing;
  const pressKeys = async () => { for (let presses = 0; presses < 5; presses += 1) await page.keyboard.press("w"); };
  await pressKeys();
  assert.equal(downloads, 1);
  return {
    page,
    downloads: () => downloads,
    waitLong: async () => {
      await page.evaluate(() => { for (const done of window.longWaits.splice(0)) done(); });
      await pressKeys();
    },
  };
}

test("recordings that fail to load are asked for again, but not with every press", async (t) => {
  const { page, downloads, waitLong } = await sailWithout(t, (route) => route.abort());
  await Promise.all([page.waitForResponse("**/sounds/sea.opus*", { timeout: 5_000 }), waitLong()]);
  await waitLong();
  assert.equal(downloads(), 2);
});

test("recordings the browser can't decode are not downloaded again, and the other sounds go on", async (t) => {
  const { page, downloads, waitLong } = await sailWithout(t, (route) => route.fulfill({ body: "not a sound it knows" }));
  await waitLong();
  await page.waitForTimeout(500);
  assert.equal(downloads(), 1);
  assert.deepEqual(await sounds(page), ["running"]);
});

test("where a gamepad's button doesn't count as a press, the settings say why it is silent", async (t) => {
  // Playwright's own scripts count as presses, so the page's sound waits for a real key here.
  const page = await openPage(t, undefined, () => {
    let pressed = false;
    window.addEventListener("keydown", (event) => { pressed ||= event.isTrusted; }, true);
    window.AudioContext = class extends AudioContext {
      constructor(options: AudioContextOptions) { super(options); void this.suspend(); }
      override resume(): Promise<void> { return pressed ? super.resume() : new Promise(() => {}); }
    };
  });
  await startEngine(page);
  await answer(page, "ready");
  await pressUntilOn(page, "graphics-open");
  await press(page, "A");
  const why = page.locator("#sound-settings").getByText("only after a click");
  await why.waitFor();
  await pressUntilOn(page, "sound-volume");
  await press(page, "Right");
  assert.equal(await page.locator("#sound-volume").inputValue(), "0.65");
  await pressUntilOn(page, "sound-mute");
  await press(page, "A");
  assert.ok(await page.locator("#sound-mute").isChecked());
  await why.waitFor({ state: "hidden" });
  await press(page, "A");
  await why.waitFor();
  await page.keyboard.press("Shift");
  await why.waitFor({ state: "hidden" });
});

test("the resolutions a player can choose all draw differently on their screen", async (t) => {
  for (const [deviceScaleFactor, chosen, offered, checked] of [
    [1, "window", ["auto", "half", "full"], "full"],
    [1.5, "half", ["auto", "half", "window", "full"], "half"],
    [2, "half", ["auto", "window", "full"], "window"],
  ] as const) {
    const context = await browser.newContext({ deviceScaleFactor });
    t.after(() => context.close());
    const page = await context.newPage();
    await loadPage(page, undefined, `?resolution=${chosen}`);
    await startEngine(page);
    await answer(page, "ready");
    await page.getByRole("button", { name: "Settings" }).click();
    const resolutions = page.locator("input[name=resolution]");
    const shown = await resolutions.evaluateAll((inputs) => (inputs as HTMLInputElement[]).filter((input) => input.checkVisibility()).map((input) => input.value));
    assert.deepEqual(shown, offered);
    await resolutions.first().focus();
    const reached: string[] = [];
    for (const _ of offered) {
      reached.push(await page.evaluate(() => (document.activeElement as HTMLInputElement).value));
      await press(page, "Right");
    }
    assert.deepEqual(reached, offered, "a gamepad's steps");
    assert.equal(await page.locator("input[name=resolution]:checked").inputValue(), checked);
  }
});

test("the preset may improve on the home screen but never once a player sails", async (t) => {
  for (const start of ["Set sail", "Salvage run"]) {
    const page = await openPage(t);
    await startEngine(page);
    await answer(page, "ready");
    await page.waitForFunction(() => window.engine.raises > 0);
    const raisesAfter = await page.getByRole("button", { name: start }).evaluate(async (button: HTMLElement) => {
      button.click();
      const before = window.engine.raises;
      for (let frame = 0; frame < 3; frame += 1) await new Promise(requestAnimationFrame);
      return window.engine.raises - before;
    });
    assert.equal(raisesAfter, 0, start);
  }
});

test("a phone that proves too slow starts with the simple picture on its next visit", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "ready");
  await page.evaluate(() => { window.engine.tooSlow = true; });
  await page.waitForFunction(() => Object.values(localStorage).some((value) => value.startsWith("Infinity")));
  await page.getByRole("button", { name: "Settings" }).click();
  assert.ok(await page.getByRole("radio", { name: "Realistic" }).isChecked(), "nothing changes by itself");

  const phone = await phoneBeside(t, page);
  await startEngine(phone);
  await answer(phone, "ready");
  await phone.getByRole("button", { name: "Settings" }).click();
  assert.ok(await phone.getByRole("radio", { name: "Simple" }).isChecked());
  const reason = phone.getByText("because this device is slow");
  assert.ok(await reason.isVisible());
  await phone.getByRole("radio", { name: "Simple" }).click();
  assert.equal(await reason.isVisible(), false, "the player's own choice");
});

test("a phone's graphics are measured again by a newer browser and after a reset", async (t) => {
  const page = await openPage(t);
  const browserVersion = await page.evaluate(() => navigator.userAgent);
  // Without hardware graphics nothing can be measured here, which leaves the realistic picture.
  for (const [saved, picture] of [
    [`100000 ${browserVersion}`, "Simple"],
    [`0.1 ${browserVersion}`, "Realistic"],
    ["100000 an older browser", "Realistic"],
  ] as const) {
    await page.evaluate((saved) => localStorage.setItem("graphics-probe", saved), saved);
    const phone = await phoneBeside(t, page);
    await startEngine(phone);
    await answer(phone, "ready");
    await phone.getByRole("button", { name: "Settings" }).click();
    assert.ok(await phone.getByRole("radio", { name: picture }).isChecked(), saved);
    await phone.getByRole("button", { name: "Reset graphics" }).click();
    assert.equal(await phone.evaluate(() => localStorage.getItem("graphics-probe")), null);
    await phone.close();
  }
});

test("the realistic picture is saved only once it has drawn, for building it can end a weak phone's page", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "ready");
  const saved = (): Promise<string> => page.evaluate(() => Object.values(localStorage).join());
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("radio", { name: "Simple" }).click();
  await page.evaluate(() => { window.engine.change = "building"; });
  await page.getByText("Getting the simple picture ready").waitFor();
  await page.evaluate(() => { window.engine.change = ""; });
  await page.getByText("The simple picture is on").waitFor();

  await page.getByRole("radio", { name: "Realistic" }).click();
  await page.evaluate(() => { window.engine.change = "building"; });
  await page.getByText("Getting the realistic picture ready").waitFor();
  await page.getByRole("radio", { name: "Quality" }).click();
  assert.match(await saved(), /picture=simple/);
  assert.match(await saved(), /quality=high/);
  await page.evaluate(() => { window.engine.change = ""; });
  await page.getByText("The realistic picture is on").waitFor();
  assert.match(await saved(), /picture=realistic/);
});

test("a device that can't start the realistic picture says so and starts with the simple one", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await page.evaluate(() => { window.engine.stays = "simple"; window.engine.change = "failed"; });
  await answer(page, "ready");
  const line = page.locator("#welcome").getByText("couldn’t draw the realistic picture, so the simple one is on");
  await line.waitFor();
  await page.getByRole("button", { name: "Settings" }).click();
  assert.ok(await page.getByRole("radio", { name: "Simple" }).isChecked());
  assert.match(await page.evaluate(() => Object.values(localStorage).join()), /picture=simple/);
  await page.evaluate(() => { delete window.engine.stays; });
  await page.getByRole("radio", { name: "Realistic" }).click();
  await page.evaluate(() => { window.engine.change = "building"; });
  await page.getByText("Getting the realistic picture ready").waitFor();
  await page.getByRole("button", { name: "Done" }).click();
  assert.equal(await line.isVisible(), false);
});

test("a page that died while the realistic picture started gives way to the simple one on the next visit", async (t) => {
  const loseServer = async (page: Page): Promise<void> => {
    await page.evaluate(async () => {
      window.startEngine();
      while (!window.engine) await Promise.resolve();
      window.engine.presented_frames = () => 0;
    });
    await answer(page, "unreachable");
  };
  // A page that stays open stands in for one that died: neither tells that it ends.
  for (const [end, picture, before] of [
    ["died while starting", "Simple", async () => {}],
    ["was left while starting", "Realistic", (page: Page) => page.goto("about:blank")],
    ["died in the background", "Realistic", (page: Page) => page.evaluate(() => {
      Object.defineProperty(document, "hidden", { value: true });
      document.dispatchEvent(new Event("visibilitychange"));
    })],
    ["died after drawing", "Realistic", async (page: Page) => {
      await startEngine(page);
      await page.waitForFunction(() => window.engine.presented_frames() > 30);
      await answer(page, "ready");
    }],
    ["ended while the server was out of reach", "Realistic", loseServer],
    ["died at the first picture after the server came back", "Simple", async (page: Page) => {
      await loseServer(page);
      await answer(page, "loading");
    }],
  ] as const) {
    const page = await openPage(t);
    await page.waitForFunction(() => window.startEngine);
    await before(page);
    const next = await openPage(t, page);
    await startEngine(next);
    await answer(next, "ready");
    const note = next.locator("#welcome").getByText("couldn’t draw the realistic picture, so the simple one is on");
    assert.equal(await note.isVisible(), picture === "Simple", end);
    await next.getByRole("button", { name: "Settings" }).click();
    assert.ok(await next.getByRole("radio", { name: picture }).isChecked(), end);
  }
});

test("another picture can be chosen for the next visit after the graphics stopped", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "ready");
  await page.evaluate(() => { window.engine.frame = () => { throw new Error("lost"); }; });
  await page.getByText("The graphics stopped").waitFor();
  assert.ok(await page.getByText("choose the simple picture in the settings").isVisible());
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("radio", { name: "Simple" }).click();
  await page.getByText("Saved for the next visit").waitFor();
  assert.match(await page.evaluate(() => Object.values(localStorage).join()), /picture=simple/);

  await page.reload();
  await startEngine(page);
  await answer(page, "ready");
  await page.evaluate(() => { window.engine.frame = () => { throw new Error("lost"); }; });
  await page.getByText("The graphics stopped").waitFor();
  assert.equal(await page.getByText("choose the simple picture in the settings").isVisible(), false);
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("radio", { name: "Realistic" }).click();
  await page.getByText("Saved for the next visit").waitFor();
  assert.match(await page.evaluate(() => Object.values(localStorage).join()), /picture=realistic/);
});

test("the other picture is announced while it is built, and taken back if that fails", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "ready");
  await page.getByRole("button", { name: "Settings" }).click();
  const automatic = page.getByText("lowers the resolution");
  assert.ok(await automatic.isVisible());
  await page.getByRole("radio", { name: "Quality" }).click();
  await page.getByRole("radio", { name: "Simple" }).click();
  // On this screen the simple picture draws every resolution alike.
  assert.equal(await automatic.isVisible(), false);
  assert.equal(await page.getByRole("radiogroup", { name: "Visual detail" }).isVisible(), false);
  assert.equal(await page.getByRole("radiogroup", { name: "Resolution" }).isVisible(), false);
  await page.evaluate(() => { window.engine.change = "building"; });
  await page.getByText("Getting the simple picture ready").waitFor();
  await page.evaluate(() => { window.engine.stays = "realistic"; window.engine.change = "failed"; });
  await page.locator("#settings").getByText("so the realistic one is on").waitFor();
  assert.ok(await page.getByRole("radio", { name: "Realistic" }).isChecked());
  assert.ok(await page.getByRole("radio", { name: "Quality" }).isChecked(), "the detail is kept");
  assert.match(await page.evaluate(() => Object.values(localStorage).join()), /picture=realistic/);
});

test("a graphics choice that is already shown is kept once pressed", async (t) => {
  const page = await openPage(t);
  await startEngine(page);
  await answer(page, "ready");
  await page.getByRole("button", { name: "Settings" }).click();
  const saved = () => page.evaluate(() => Object.values(localStorage).join());
  assert.doesNotMatch(await saved(), /quality/);
  await page.getByRole("radio", { name: "Balanced" }).click();
  assert.match(await saved(), /quality=medium/);
});

test("the screen's own frame rate is offered where the screen is faster than 60 Hz", async (t) => {
  for (const [refreshMs, search, offered] of [
    [1000 / 60, "", ["30", "60"]],
    [1000 / 60, "?fps=0", ["30", "60", "0"]],
    [1000 / 144, "", ["30", "60", "0"]],
  ] as const) {
    const context = await browser.newContext();
    t.after(() => context.close());
    const page = await context.newPage();
    await page.addInitScript((refreshMs) => {
      let timeMs = 0;
      window.requestAnimationFrame = (draw) => window.setTimeout(() => draw(timeMs += refreshMs), 1);
    }, refreshMs);
    await loadPage(page, undefined, search);
    await startEngine(page);
    await answer(page, "ready");
    await page.waitForFunction(() => window.engine.raises > 60);
    await page.getByRole("button", { name: "Settings" }).click();
    const shown = await page.locator("input[name=fps]").evaluateAll((inputs) => (inputs as HTMLInputElement[]).filter((input) => input.checkVisibility()).map((input) => input.value));
    assert.deepEqual(shown, offered, `${refreshMs} ms ${search}`);
    assert.equal(await page.locator("input[name=fps]:checked").inputValue(), search ? "0" : "60");
    await page.getByText(search ? "keeps the window’s size" : "lowers the resolution").waitFor();
  }
});

// Any trial will do, so this outlives each of them.
const [anyTrial] = Object.entries<Trial>(trials);
test("a trial from a link stays on the device until Settings turns it off", { skip: !anyTrial }, async (t) => {
  const [key, { name }] = anyTrial!;
  const page = await openPage(t);
  const box = page.getByRole("checkbox", { name, exact: true });
  const isOn = async () => {
    await page.getByRole("button", { name: "Settings" }).click();
    return box.isChecked();
  };
  assert.equal(await isOn(), false);
  // The engine can't read this parameter once its colons are encoded.
  const others = "?webtransportCertificateHash=d7:3a";
  await page.goto(new URL(`/${others}&trial=${key}`, page.url()).href);
  assert.equal(new URL(page.url()).search, others);
  assert.equal(await isOn(), true);
  await page.goto(new URL("/", page.url()).href);
  assert.equal(await isOn(), true);
  await box.uncheck();
  await Promise.all([page.waitForEvent("load"), page.getByRole("button", { name: "Reload to apply" }).click()]);
  assert.equal(await isOn(), false);
  await page.reload();
  assert.equal(await isOn(), false);
});
