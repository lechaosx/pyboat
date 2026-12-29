// The built benchmark's page with the real engine, whose start and frame it
// takes apart, and where the game can't run.
import assert from "node:assert/strict";
import { join } from "node:path";
import { after, before, describe, test, type TestContext } from "node:test";
import { chromium, type Page } from "playwright-core";
import { preview, type PreviewServer } from "vite";

const SOFTWARE = ["--enable-unsafe-webgpu", "--enable-features=Vulkan", "--use-vulkan=swiftshader", "--use-angle=swiftshader"];
const root = join(import.meta.dirname, "../..");
// Software draws slowly, and slower still beside other tests.
const TIMEOUT_MS = 10 * 60_000;
let site: PreviewServer;
before(async () => { site = await preview({ root, preview: { host: "127.0.0.1", port: 0 } }); });
after(() => site?.close());

/** Runs the benchmark, and returns its summary and the lines of its report. */
async function benchmark(t: TestContext, args: string[], prepare: () => void = () => {}): Promise<{ page: Page; summary: string; lines: string[] }> {
  const executablePath = process.env["CHROMIUM"];
  const browser = await chromium.launch({ ...(executablePath ? { executablePath } : { channel: "chromium" }), args: ["--host-resolver-rules=MAP * 127.0.0.1", ...args], timeout: TIMEOUT_MS });
  t.after(() => browser.close());
  const page = await browser.newPage({ viewport: { width: 320, height: 180 }, hasTouch: true, isMobile: true });
  page.setDefaultTimeout(TIMEOUT_MS);
  await page.addInitScript(prepare);
  await page.goto(`${site.resolvedUrls!.local[0]}bench/`);
  await page.locator("#start").click();
  await page.locator("#running").waitFor({ state: "hidden" });
  return { page, summary: (await page.locator("#summary").textContent())!, lines: (await page.locator("#report").textContent())!.split("\n") };
}

describe("the benchmark's page", { concurrency: true }, () => {
  test("measures the game's own engine on a phone whose browser has only WebGPU's compatibility mode", async (t) => {
    const { summary, lines } = await benchmark(t, [...SOFTWARE, "--use-webgpu-adapter=opengles"], () => {
      localStorage.setItem("trials", "ended");
      const requestAdapter = GPU.prototype.requestAdapter;
      GPU.prototype.requestAdapter = async function (options) {
        return options?.featureLevel === "compatibility" ? requestAdapter.call(this, options) : null;
      };
    });
    const report = lines.join("\n");
    assert.match(report, /; every step finished\n/);
    assert.match(summary, /only the simple picture, so nothing else/);
    assert.match(summary, /The game (usually )?draws \d+ pictures a second/);
    // A part is missing when the engine makes its calls in another order.
    for (const part of [/shaders: [1-9]\d* programs; [\d.]+ ms/, /physics and boats: median [\d.]+ ms/, /preparing the scene: median [\d.]+ ms/, /encoding for the graphics chip: median [\d.]+ ms/, /^simple, 320 × 1\d\d: [\d.]+ ms per picture/m]) assert.match(report, part);
    assert.match(report, /the server can't be reached/);
    assert.match(report, /; trials: none; /);
  });

  test("tries the realistic picture though the settings say Simple, and still reports the simple one when that can't start", async (t) => {
    const { page, summary, lines } = await benchmark(t, [...SOFTWARE, "--use-webgpu-adapter=swiftshader"], () => {
      if (top === window) localStorage.setItem("graphics-settings", "picture=simple&quality=low");
      // Only the realistic picture asks whether its memory fits.
      GPUDevice.prototype.popErrorScope = async () => new GPUOutOfMemoryError("pretended");
    });
    assert.match(summary, /The settings say Simple.*The realistic picture couldn’t start/);
    assert.match(summary, /In the simple picture the game (usually )?draws \d+ pictures a second/);
    assert.match(summary, /Opening it in the simple picture took/);
    assert.match(lines.join("\n"), /## What failed\nOpening the game: /);
    // The game's own choices and marks stay as they were.
    assert.deepEqual(await page.evaluate(() => Object.entries(localStorage).filter(([key]) => !key.startsWith("bench-"))), [["graphics-settings", "picture=simple&quality=low"]]);
  });

  test("tells what it can where there is no graphics adapter", async (t) => {
    const { summary, lines } = await benchmark(t, ["--disable-gpu"]);
    assert.match(summary, /can’t run here/);
    assert.ok(lines.some((line) => line.startsWith("compatibility mode: ")));
    assert.match(lines.join("\n"), /; every step finished\n/);
  });
});
