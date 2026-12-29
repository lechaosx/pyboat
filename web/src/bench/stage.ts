/**
 * The game as one visit runs it, in a frame of the benchmark's page: the same
 * engine and shaders, opened anew for every frame. The page calls `stage`, and
 * copies what it gets: an object made here would keep the whole engine in memory.
 */
import type { BrowserGame } from "browser";
import engineUrl from "../../../crates/browser/pkg-production/browser_bg.wasm?url";
import { onlyCompatibleGraphics } from "../compatible-graphics";
import { trials as currentTrials } from "../trials";
import { mean, median, type Frame } from "./frames";
import { installProbes, probes, type Build } from "./probes";
import type { Span } from "./shaders";

const canvas = document.querySelector<HTMLCanvasElement>("#game")!;
const now = (): number => performance.now();
const pause = (ms: number): Promise<void> => new Promise(done => setTimeout(done, ms));
/** Which picture to draw, whatever the settings say: the benchmark's page puts it last in the frame's address. */
const picture = new URLSearchParams(location.search).get("picture") ?? "realistic";
let saved = "", trials: string[] = [];
try {
  saved = localStorage.getItem("graphics-settings") ?? "";
  trials = (new URLSearchParams(location.search).get("trial") ?? localStorage.getItem("trials") ?? "").split(",").filter(name => Object.hasOwn(currentTrials, name));
} catch { /* Then the game has only its defaults too. */ }

export interface Visit {
  /** Whether it connects to the server, as one who watches. */
  server?: boolean;
  withTimestamps?: boolean;
  freshShaders?: boolean;
}
/** The times count from when the browser began to open the frame. */
export interface Opening {
  /** Whether it draws the simple picture, and whether the browser can draw no other. */
  simple: boolean;
  simpleOnly: boolean;
  pageMs: number;
  downloadMs: number[];
  /** What came over the network, and the size of the file; the browser may have kept it. */
  transferredBytes: number | undefined;
  fileBytes: number | undefined;
  engineMs: number;
  adapterMs: number[];
  deviceMs: number[];
  builds: Build[];
  /** When the page's thread was busy while the engine was created. */
  busy: Span[];
  createdMs: number;
  server: string;
  serverMs: number | undefined;
  /** What the engine opened its connection with. */
  connection: ConstructorParameters<typeof WebTransport> | undefined;
  /** The page's work in the callbacks up to the first picture, when that was handed over, and when the page heard of its end. */
  callbacksMs: number[];
  handedMs: number;
  pictureMs: number;
  settings: string;
  engineBytes: number | undefined;
  graphicsBytes: number;
}
export interface FlatOut { msPerPicture: number; pageMs: number; size: string; passes: Map<string, number> }
/** `sizes` are those the scene was drawn at, each with when it began. */
export interface Sailing { frames: Frame[]; sizes: [atMs: number, size: string][]; passes: Map<string, number> }
export interface Settling extends Sailing { settled: boolean }

let game: BrowserGame;
let memory: WebAssembly.Memory | undefined;

function draw(callbackMs: number, elapsedSeconds: number, waits: boolean): Frame {
  const frame: Partial<Frame> = { callbackMs, startMs: now() };
  probes.frame = frame;
  probes.submitted = undefined;
  if (!waits) game.set_player_input(0, 0, 1, 0);
  game.frame(elapsedSeconds, elapsedSeconds, waits);
  probes.frame = undefined;
  frame.endMs = now();
  return frame as Frame;
}

/** Runs the game's loop until `finished` says so, and waits for the last picture. */
async function play(finished: (frames: Frame[]) => boolean): Promise<Frame[]> {
  const frames: Frame[] = [];
  let previousMs = now();
  await new Promise<void>((resolve, reject) => {
    const callback = (timeMs: number): void => {
      try {
        frames.push(draw(timeMs, (timeMs - previousMs) / 1000, false));
        previousMs = timeMs;
        if (finished(frames)) resolve();
        else requestAnimationFrame(callback);
      } catch (error) { reject(error as Error); }
    };
    requestAnimationFrame(callback);
  });
  await Promise.race([probes.submitted, pause(5000)]);
  return frames;
}
const drew = (frames: Frame[]): boolean => frames.at(-1)!.submitMs !== undefined;

/** Reads the engine to the end before it is imported, as the game's page does to show how far it is. */
async function download(): Promise<void> {
  const reader = (await fetch(engineUrl)).body!.getReader();
  while (!(await reader.read()).done);
}

/** Notes when the page's thread is busy for more than a few milliseconds, until `watch.over` is set. */
function watchThread(): { busy: Span[]; over: boolean } {
  const watch = { busy: [] as Span[], over: false };
  let beforeMs = now();
  const look = (): void => {
    const atMs = now();
    // Browsers hold a timer that follows many others for 4 ms.
    if (atMs - beforeMs > 10) watch.busy.push({ startMs: beforeMs, endMs: atMs });
    beforeMs = atMs;
    if (!watch.over) setTimeout(look);
  };
  setTimeout(look);
  return watch;
}

/** Sails with the settings as they are until `finished`. */
async function sailUntil(finished: (sailing: Sailing) => boolean, timePasses = false): Promise<Sailing> {
  Object.assign(probes, { timePasses, passTimes: [] });
  const sailing: Sailing = { frames: [], sizes: [], passes: new Map() };
  await play(frames => {
    sailing.frames = frames;
    const size = stage.size();
    if (size !== sailing.sizes.at(-1)?.[1]) sailing.sizes.push([now(), size]);
    return finished(sailing);
  });
  sailing.passes = await passMedians();
  return sailing;
}

const stage = {
  engine: engineUrl.split("/").at(-1)!,
  trials,

  async open({ server = false, withTimestamps = false, freshShaders = false }: Visit): Promise<Opening> {
    Object.assign(probes, { withTimestamps, freshShaders });
    const pageMs = now();
    installProbes();
    const asked = onlyCompatibleGraphics(navigator.gpu);
    let serverMs: number | undefined, connection: Opening["connection"];
    if (server && "WebTransport" in window) {
      window.WebTransport = class extends WebTransport {
        constructor(...parameters: ConstructorParameters<typeof WebTransport>) {
          super(...parameters);
          connection = parameters;
          this.ready.then(() => { serverMs = now(); }, () => {});
        }
      };
    } else window.WebTransport = class { constructor() { throw new Error("Without the server"); } } as unknown as typeof WebTransport;
    for (const name of ["instantiate", "instantiateStreaming"] as const) {
      const start = WebAssembly[name] as (...parameters: unknown[]) => Promise<WebAssembly.WebAssemblyInstantiatedSource | WebAssembly.Instance>;
      WebAssembly[name] = (async (...parameters: unknown[]) => {
        const made = await start(...parameters);
        memory = ("instance" in made ? made.instance : made).exports["memory"] as WebAssembly.Memory;
        return made;
      }) as never;
    }
    const downloadFromMs = now();
    await download().catch(() => {});
    const downloadMs = [downloadFromMs, now()];
    const stored = performance.getEntriesByType("resource").find(({ name }) => name.endsWith(stage.engine)) as PerformanceResourceTiming | undefined;
    const { BrowserGame } = await import("browser");
    const engineMs = now();

    const simpleOnly = await asked;
    const thread = watchThread();
    try {
      // Without the game's verdict that a phone is slow, whose threshold rests on
      // times of such phones in the realistic picture.
      game = await BrowserGame.create(canvas, saved, crypto.randomUUID().replaceAll("-", ""), simpleOnly, false, trials.includes("night"), trials.includes("surf"));
    } finally { thread.over = true; }
    const createdMs = now();
    const simple = new URLSearchParams(game.graphics_settings()).get("picture") === "simple";
    if (simple && !simpleOnly && picture !== "simple") throw new Error("the game took the simple picture, because the realistic one couldn't start");

    let answer = "", drawn: Frame | undefined, callbacks = 0;
    const frames = await play(frames => {
      if (!drawn && game.presented_frames() && drew(frames)) {
        drawn = frames.at(-1)!;
        callbacks = frames.length;
      }
      // Draws on until then, as the game does, or the browser may not tell for seconds.
      if (drawn) return drawn.doneMs !== undefined || now() - drawn.startMs > 60_000;
      const state = game.session_state();
      if (!["connecting", "loading"].includes(state)) answer ||= state;
      else if (now() - createdMs > 15_000) answer ||= "no answer";
      // Without a server the page's own run draws a sea too.
      if (answer && !game.salvage_state() && state !== "loading") game.start_salvage(0, 40);
      return false;
    });
    return {
      simple, simpleOnly, pageMs, downloadMs, transferredBytes: stored?.transferSize, fileBytes: stored?.encodedBodySize, engineMs,
      adapterMs: probes.adapterMs, deviceMs: probes.deviceMs, builds: probes.builds, busy: thread.busy, createdMs,
      server: server ? answer || "connected" : "not asked", serverMs, connection,
      callbacksMs: frames.slice(0, callbacks).map(({ startMs, endMs }) => endMs - startMs),
      handedMs: drawn!.submitMs!,
      pictureMs: drawn!.doneMs ?? NaN,
      settings: game.graphics_settings(),
      engineBytes: memory?.buffer.byteLength, graphicsBytes: probes.graphicsBytes,
    };
  },

  /** Begins the same salvage run every time, away from the server and with the player's other settings, and tells how long that took. */
  async sail(): Promise<number> {
    const fromMs = now();
    game.set_graphics_settings(saved, location.search);
    if (!game.salvage_state()) game.start_salvage(0, 40);
    await play(frames => game.session_state() === "salvaging" && drew(frames));
    return now() - fromMs;
  },

  /**
   * Sails until the resolution stays the same for twice the pictures after which
   * the game may change it (`RESOLUTION_WINDOW_FRAMES` in graphics.rs).
   */
  async settle(mostSeconds: number): Promise<Settling> {
    const untilMs = now() + mostSeconds * 1000;
    let settled = false;
    const sailing = await sailUntil(({ frames, sizes }) => {
      settled = frames.filter(({ startMs, submitMs }) => submitMs !== undefined && startMs > sizes.at(-1)![0]).length > 125;
      return settled || now() >= untilMs;
    });
    return { ...sailing, settled };
  },

  async play(seconds: number, timePasses = false): Promise<Sailing> {
    const untilMs = now() + seconds * 1000;
    return sailUntil(() => now() >= untilMs, timePasses);
  },

  /**
   * Draws one moment of the run over and over without waiting for the screen, so
   * the chip has no reason to slow its clock. Two pictures are always under way,
   * and the time between the first and the last counts, not the browser's news of
   * each.
   */
  async flatOut(settings: string, timePasses = false): Promise<FlatOut> {
    game.set_graphics_settings(settings, `picture=${picture}&fps=0`);
    const run = async (ms: number, least: number): Promise<Frame[]> => {
      const frames: Frame[] = [], underWay: Promise<void>[] = [], fromMs = now();
      while (now() - fromMs < ms || frames.length < least) {
        if (now() - fromMs > 8000 && frames.length > 2) break;
        if (now() - fromMs > 30_000) throw new Error("the game draws nothing");
        const frame = draw(now(), 0, true);
        if (probes.submitted) {
          frames.push(frame);
          underWay.push(probes.submitted);
          if (underWay.length === 2) await underWay.shift();
        } else await pause(0);
      }
      await Promise.all(underWay);
      return frames;
    };
    // A new setting first fills what the game keeps between pictures.
    await run(400, 6);
    Object.assign(probes, { timePasses, passTimes: [] });
    const frames = await run(1200, 5);
    return {
      msPerPicture: (frames.at(-1)!.doneMs! - frames[0]!.doneMs!) / (frames.length - 1),
      pageMs: mean(frames.map(({ startMs, endMs }) => endMs - startMs)),
      size: stage.size(),
      passes: await passMedians(),
    };
  },

  size: (): string => game.drawn_resolution().join(" × "),
  close(): void {
    // The engine may have crashed, or never started.
    try { game.dispose(); } catch { /* The frame goes away anyway. */ }
  },
};

/** What passes with the same name take together in a picture, as the median of the pictures. */
async function passMedians(): Promise<Map<string, number>> {
  if (!probes.timePasses) return new Map();
  await pause(150);
  probes.timePasses = false;
  const all = new Map<string, number[]>();
  for (const picture of probes.passTimes) {
    const sums = new Map<string, number>();
    for (const { name, ms } of picture) sums.set(name, (sums.get(name) ?? 0) + ms);
    for (const [name, ms] of sums) all.set(name, [...all.get(name) ?? [], ms]);
  }
  return new Map([...all].map(([name, ms]) => [name, median(ms)]));
}

export type Stage = typeof stage;
(window as unknown as { stage: Stage }).stage = stage;
