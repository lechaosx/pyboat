// Opens the built game and playground in Chromium, which draws with its
// software Vulkan driver, SwiftShader, so no graphics card is needed.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { join } from "node:path";
import { after, before, describe, test } from "node:test";
import { chromium, type Browser, type Page } from "playwright-core";
import { preview, type PreviewServer } from "vite";

// Building the shaders in software takes minutes on a busy machine. Only a page
// that is stuck waits this long, because an error ends the wait at once.
const READY_TIMEOUT_MS = 10 * 60_000;

const web = join(import.meta.dirname, "../..");
let site: PreviewServer;

before(async () => {
  site = await preview({ root: web, preview: { host: "127.0.0.1", port: 0 } });
});
after(() => site?.close());

// WebGPU spells out whole bind group layouts in one line.
const shorten = (text: string): string =>
  text.split("\n").map((line) => line.slice(0, 300)).join("\n");

function launch(adapter = "swiftshader"): Promise<Browser> {
  const executablePath = process.env["CHROMIUM"];
  return chromium.launch({
    ...(executablePath ? { executablePath } : { channel: "chromium" }),
    args: [
      "--enable-unsafe-webgpu",
      // The page's canvas needs the compositor on the same software driver.
      "--enable-features=Vulkan",
      "--use-vulkan=swiftshader",
      "--use-angle=swiftshader",
      `--use-webgpu-adapter=${adapter}`,
      // The published build has the real server's address compiled in. This
      // leads it, and anything else a page asks for, to this machine.
      "--host-resolver-rules=MAP * 127.0.0.1",
    ],
  });
}

async function openPage(path: string, ready: (page: Page) => Promise<void>, { datagrams = true, olderPhone = false, phone = false, outOfMemory = false } = {}): Promise<void> {
  const browser = await launch(olderPhone ? "opengles" : "swiftshader");
  try {
    // Small, because software takes seconds to draw a large frame.
    const page = await browser.newPage({ viewport: { width: 320, height: 180 }, hasTouch: phone, isMobile: phone });
    page.setDefaultTimeout(READY_TIMEOUT_MS);
    const messages = new Map<string, number>();
    const { promise: broken, reject } = Promise.withResolvers<never>();
    // The stack leads into Playwright's event handling, which helps nobody.
    const fail = (message: string) => reject(Object.assign(new Error(message), { stack: message }));
    page.on("console", (message) => {
      const text = `${message.type()}: ${shorten(message.text())}`;
      messages.set(text, (messages.get(text) ?? 0) + 1);
    });
    page.on("pageerror", (error) => fail(`Uncaught page error: ${error.stack}`));
    page.on("crash", () => fail("The page crashed"));
    await page.exposeFunction("reportGpuError", (message: string) => fail(shorten(message)));
    await page.addInitScript(() => {
      const requestDevice = GPUAdapter.prototype.requestDevice;
      GPUAdapter.prototype.requestDevice = async function (...descriptor) {
        const device = await requestDevice.apply(this, descriptor);
        device.addEventListener("uncapturederror", ({ error }) =>
          window.reportGpuError(`Uncaptured WebGPU error: ${error.message}`));
        void device.lost.then(({ message, reason }) => reason === "destroyed" || window.reportGpuError(`WebGPU device lost: ${message}`));
        window.gpuDevice = device;
        return device;
      };
    });
    // After `silenceConnection` nothing more arrives on what is open, although the
    // connection lives, and the next one refuses the page a stream, as Safari
    // did with some servers (WebKit bug 326195).
    await page.addInitScript(() => {
      const read = ReadableStreamDefaultReader.prototype.read;
      const readers = new Set<object>(), silent = new Set<object>();
      ReadableStreamDefaultReader.prototype.read = async function () {
        readers.add(this);
        const result = await read.call(this);
        return silent.has(this) ? new Promise<never>(() => {}) : result;
      };
      window.silenceConnection = () => {
        for (const reader of readers) silent.add(reader);
        const open = WebTransport.prototype.createUnidirectionalStream;
        WebTransport.prototype.createUnidirectionalStream = function () {
          WebTransport.prototype.createUnidirectionalStream = open;
          const notice = () => { window.refusalNoticed = true; };
          this.closed.then(notice, notice);
          return Promise.reject(new Error("This stream is refused"));
        };
      };
    });
    // Between the two calls the graphics never report a finished picture, so
    // that the page may draw no more.
    await page.addInitScript(() => {
      const { onSubmittedWorkDone } = GPUQueue.prototype;
      const { promise, resolve } = Promise.withResolvers<undefined>();
      window.holdGraphics = () => { GPUQueue.prototype.onSubmittedWorkDone = () => promise; };
      window.releaseGraphics = () => { Object.assign(GPUQueue.prototype, { onSubmittedWorkDone }); resolve(undefined); };
    });
    // The page gives a lost boat up after 30 s, and software can take that long
    // for two pictures. So the page's clock stops 1.5 s after each picture until
    // the next: enough for the page to act at every picture, however late.
    await page.addInitScript(() => {
      const request = window.requestAnimationFrame.bind(window), now = Date.now;
      let drawnMs = now(), lateMs = 0;
      Date.now = () => Math.min(now(), drawnMs + 1500) - lateMs;
      window.requestAnimationFrame = (draw) => request((timeMs) => {
        const nowMs = now();
        lateMs += Math.max(0, nowMs - drawnMs - 1500);
        drawnMs = nowMs;
        draw(timeMs - lateMs);
      });
    });
    // Chromium on Linux falls back to software Vulkan here, which no phone has.
    if (olderPhone) await page.addInitScript(() => {
      const requestAdapter = GPU.prototype.requestAdapter;
      GPU.prototype.requestAdapter = async function (options) {
        return options?.featureLevel === "compatibility" ? requestAdapter.call(this, options) : null;
      };
    });
    if (outOfMemory) await page.addInitScript(() => {
      GPUDevice.prototype.popErrorScope = async () => new GPUOutOfMemoryError("pretended");
    });
    if (!datagrams) await page.addInitScript(() => { Reflect.deleteProperty(WebTransport.prototype, "datagrams"); });
    const drawn = async () => {
      await page.goto(new URL(path, site.resolvedUrls!.local[0]).href);
      await ready(page);
      // Errors arrive late: wait until the graphics driver has finished the
      // frame on show and the one after it.
      await page.evaluate(async () => {
        for (let frame = 0; frame < 2; frame += 1) {
          await new Promise(requestAnimationFrame);
          await window.gpuDevice.queue.onSubmittedWorkDone();
        }
      });
    };
    try {
      await Promise.race([broken, drawn()]);
    } catch (error) {
      const progress = await page.locator("#status, #error-message").allTextContents()
        .catch(() => ["(the page no longer answers)"]);
      console.error([
        `${path.split("?")[0]} had got to: ${progress.filter(Boolean).join(" / ")}`,
        "It logged:",
        ...[...messages].slice(0, 20).map(([message, count]) => `${count} x ${message}`),
      ].join("\n"));
      throw error;
    }
  } finally {
    await browser.close();
  }
}

/**
 * Whether the page tells of a lost connection within that time of its clock.
 * Watched from within the page: it can be over before a busy machine asks.
 */
async function tellsOfLoss(page: Page, withinMs: number, cause: "holdGraphics" | "silenceConnection"): Promise<boolean> {
  await page.evaluate(([withinMs, cause]) => {
    window[cause]();
    window.told = undefined;
    const message = document.querySelector<HTMLElement>("#lost")!, sinceMs = Date.now();
    const watch = () => {
      if (!message.hidden) window.told = "yes";
      else if (Date.now() - sinceMs > withinMs) window.told = "no";
      else requestAnimationFrame(watch);
    };
    watch();
  }, [withinMs, cause] as const);
  return await (await page.waitForFunction(() => window.told)).jsonValue() === "yes";
}

describe("the built pages", { concurrency: true }, () => {
  for (const [variant, picture, resolution, device] of [
    ["", "&picture=realistic", 0.5, {}],
    // Software is slower than any phone, so the page chooses the simple picture.
    [" on a slow phone", "", 1, { phone: true }],
    // Only the realistic picture asks whether its memory fits.
    [" where the realistic picture can't start", "&picture=realistic", 1, { outOfMemory: true }],
    [" while the graphics hold the page up", "&picture=simple", 1, { held: true }],
    // As reported of Safari on iOS 26.6 (WebKit bug 322201).
    [" without datagrams", "&picture=realistic", 0.5, { datagrams: false }],
    // Only WebGPU's compatibility mode, over OpenGL ES 3.1.
    [" on an older phone", "&picture=realistic", 1, { olderPhone: true }],
  ] as const) test(`Set sail pressed at once ends at sea, and a connection that carries nothing is replaced${variant}`, async (t) => {
    const server = spawn("cargo", ["run", "--locked", "-p", "server", "--", "127.0.0.1:0"], {
      cwd: join(web, ".."),
      stdio: ["ignore", "pipe", "inherit"],
    });
    t.after(() => server.kill());
    const [port, hash] = await new Promise<string[]>((resolve, reject) => {
      let output = "";
      server.stdout.on("data", (chunk) => {
        output += chunk;
        const started = /127\.0\.0\.1:(\d+)[^]*hash: (\S+)\n/.exec(output);
        if (started) resolve(started.slice(1));
      });
      server.on("exit", (code) => reject(new Error(`The server stopped with code ${code}`)));
    });
    await openPage(
      `/?quality=low&resolution=half${picture}&webtransportPort=${port}&webtransportCertificateHash=${hash}`,
      async (page) => {
        await page.locator("#join").click();
        // The title stays until the player is at sea or something is wrong.
        const title = page.locator("#welcome-title");
        await title.and(page.getByText("Under sail")).waitFor({ state: "detached" });
        assert.equal(await title.textContent(), "At the helm");

        if ("held" in device) assert.ok(!await tellsOfLoss(page, 4000, "holdGraphics"), "a connection that works is kept");
        assert.ok(await tellsOfLoss(page, 5000, "silenceConnection"));
        await page.waitForFunction(() => window.refusalNoticed);
        await page.evaluate(() => window.releaseGraphics());
        await page.locator("#lost").waitFor({ state: "hidden" });
        assert.equal(await title.textContent(), "At the helm");

        await page.locator("#game.shown").waitFor();
        // The simple picture never has fewer pixels than the window has.
        const width = await page.evaluate(() => innerWidth);
        await page.locator("#menu-open").click();
        await page.locator("#graphics-open").click();
        assert.equal(await page.getByRole("radiogroup", { name: "Picture" }).isVisible(), !("olderPhone" in device));
        // The simple picture's settings leave the resolution out on this screen.
        const settings = page.locator("#settings");
        const drawn = (share: number) => page.locator("#graphics-drawn").filter({ hasText: `${share * width} × ` }).waitFor({ state: "attached" });
        await drawn(resolution);
        if (variant) return;
        // Another picture that fails once it is on the canvas gives way to the old one.
        await page.evaluate(() => {
          const { getCurrentTexture } = GPUCanvasContext.prototype, old = window.gpuDevice;
          GPUCanvasContext.prototype.getCurrentTexture = function () {
            const { device } = this.getConfiguration()!;
            if (device !== old) {
              GPUCanvasContext.prototype.getCurrentTexture = getCurrentTexture;
              device.destroy();
            }
            return getCurrentTexture.call(this);
          };
        });
        await page.getByRole("radio", { name: "Simple" }).click();
        await settings.getByText("couldn’t draw the simple picture").waitFor();
        assert.ok(await page.getByRole("radio", { name: "Realistic" }).isChecked());
        await drawn(resolution);
        // The other picture takes over without a break. The way back would build the
        // realistic one's programs, which takes minutes here, a second time.
        await page.getByRole("radio", { name: "Simple" }).click();
        await page.getByText("The simple picture is on").waitFor();
        await page.getByRole("button", { name: "Done" }).click();
        assert.equal(await title.textContent(), "At the helm");
        await page.locator("#graphics-open").click();
        await drawn(1);
      },
      device,
    );
  });

  test("a phone builds the realistic picture's programs one by one, and starts each time with those it built last", async (t) => {
    const browser = await launch();
    t.after(() => browser.close());
    const page = await browser.newPage({ viewport: { width: 320, height: 180 }, hasTouch: true, isMobile: true });
    page.setDefaultTimeout(READY_TIMEOUT_MS);
    // Nothing is really built, which would take minutes, so the page can start but not draw.
    await page.addInitScript(() => {
      window.programs = [];
      let building = false;
      const stand = <D extends GPUObjectDescriptorBase, P>(create: (descriptor: D) => Promise<P>) => async function (this: GPUDevice, descriptor: D): Promise<P> {
        // The page's own speed test has no label.
        if (!descriptor.label) return create.call(this, descriptor);
        window.programs.push(building ? "two at once" : descriptor.label);
        building = true;
        await new Promise((built) => setTimeout(built));
        building = false;
        return {} as P;
      };
      GPUDevice.prototype.createRenderPipelineAsync = stand(GPUDevice.prototype.createRenderPipelineAsync);
      GPUDevice.prototype.createComputePipelineAsync = stand(GPUDevice.prototype.createComputePipelineAsync);
    });
    const visit = async (query: string): Promise<string[]> => {
      await page.goto(new URL(`/?picture=${query}`, site.resolvedUrls!.local[0]).href);
      await page.locator("#graphics-controls:enabled").waitFor({ state: "attached" });
      return page.evaluate(() => window.programs);
    };
    const order = await visit("realistic");
    assert.ok(order.length > 10 && !order.includes("two at once"), order.join());
    assert.deepEqual(await visit("realistic"), order.toReversed());
    // The simple picture's few programs don't count.
    assert.ok((await visit("simple")).length < 10);
    assert.deepEqual(await visit("realistic"), order);
  });

  test("a typed name survives the reload to a newer version", () =>
    openPage("/", async (page) => {
      const name = page.locator("#nickname");
      let answer!: () => void;
      const answered = new Promise<void>((resolve) => { answer = resolve; });
      await page.route((url) => url.pathname === "/", async (route) => {
        if (route.request().resourceType() !== "fetch") return route.continue();
        await answered;
        await route.fulfill({ contentType: "text/html", body: "a newer page" });
      });
      await page.reload({ waitUntil: "commit" });
      await name.fill("Captain Typed");
      const reloaded = page.waitForEvent("framenavigated");
      answer();
      await reloaded;
      await page.waitForFunction(() => document.querySelector<HTMLInputElement>("#nickname")?.value);
      assert.equal(await name.inputValue(), "Captain Typed");
      await page.waitForFunction(() => window.gpuDevice);
    }));

  test("the playground draws its full scene, then the map its address names, and returns to it from a comparison", (t) =>
    openPage("/playground/?diagnostic=wind_surface", async (page) => {
      await page.locator("#preview[aria-busy=false]").waitFor();
      // Shown until the map is there.
      await page.locator("#status").waitFor({ state: "hidden" });

      const { width, height } = page.viewportSize()!;
      const wholeWindow = { x: 0, y: 0, width, height };
      assert.deepEqual(await page.locator("#preview").boundingBox(), wholeWindow);
      const comparison = page.locator("#compare");
      const closings = [() => page.locator("#compare-close").click(), () => page.keyboard.press("Escape"), () => page.goBack()];
      for (const close of closings) {
        await page.locator("#tabs [value=sail]").click();
        await page.locator("#compare-open").click();
        await comparison.waitFor();
        // Sailing both boats shows the game's picture.
        await page.waitForFunction(() => document.querySelector<HTMLSelectElement>("#diagnostic")!.value === "scene");
        assert.deepEqual(await page.locator("#preview").boundingBox(), wholeWindow);
        await close();
        await comparison.waitFor({ state: "hidden" });
        await page.waitForFunction(() => document.querySelector<HTMLSelectElement>("#diagnostic")!.value === "wind_surface");
        assert.doesNotMatch(page.url(), /compare/);
      }

      await t.test("a second finger zooms and lets go of the helm, and so does another window", async () => {
        await page.keyboard.press("h");
        await page.locator("#boat-go").and(page.getByText("Pause")).waitFor({ state: "attached" });
        const wheel = page.locator(".pointer-helm");
        const screen = await page.context().newCDPSession(page);
        const touch = (type: "touchStart" | "touchMove" | "touchEnd", ...xs: number[]) =>
          screen.send("Input.dispatchTouchEvent", { type, touchPoints: xs.map((x, id) => ({ x, y: 90, id })) });
        const seaShownM = () => page.locator("#view-height").inputValue().then(Number);
        const before = await seaShownM();
        await touch("touchStart", 140);
        await wheel.waitFor();
        await touch("touchStart", 140, 180);
        await wheel.waitFor({ state: "hidden", timeout: 60_000 });
        await touch("touchMove", 100, 220);
        await page.waitForFunction((before) => Number(document.querySelector<HTMLInputElement>("#view-height")!.value) < before, before);
        await touch("touchEnd");

        await touch("touchStart", 140);
        await wheel.waitFor();
        await page.evaluate(() => window.dispatchEvent(new Event("blur")));
        await wheel.waitFor({ state: "hidden", timeout: 60_000 });
      });
    }));
});
