import { describeGraphicsSpeed } from "../graphics-speed";
import { measureConnection } from "./connection";
import { battery, describeDevice, megabytes } from "./device";
import { chipMs, clockStep, differences, mean, median, pictures, quantile } from "./frames";
import { chipMostMs, contradicting, describeEvenness, heldByPage, ms, Report, summarize, type Findings, type FlatOutTimes } from "./report";
import { judgeShaders, programs, shaderTime, type EarlierRun, type Programs } from "./shaders";
import type { FlatOut, Opening, Sailing, Settling, Stage, Visit } from "./stage";

const element = <T extends HTMLElement>(id: string): T => document.getElementById(id) as T;
const menu = element("menu"), running = element("running"), step = element("step"), progress = element<HTMLProgressElement>("progress");
const result = element("result"), interrupted = element("interrupted"), summary = element("summary"), full = element("report");
const share = element<HTMLButtonElement>("share"), copy = element<HTMLButtonElement>("copy");

/** The last report, and the step at which its run ended if it didn't get to its end. */
interface Kept { text: string; summary: string[]; step?: string }
const keptKey = "bench-report", earlierRunsKey = "bench-opened";
function keep(kept: Kept): void {
  try { localStorage.setItem(keptKey, JSON.stringify(kept)); } catch { /* The report is still on the page. */ }
}
function show({ text, summary: lines, step }: Kept): void {
  result.hidden = false;
  interrupted.hidden = step === undefined;
  interrupted.textContent = `The last run ended early, during “${step}”. If you didn’t stop it, the browser did, often for lack of memory. Below is what it found until then. Start again and leave the page in front; if it ends early again, pass this report on as it is.`;
  summary.replaceChildren(...lines.map(line => Object.assign(document.createElement("li"), { textContent: line })));
  full.textContent = [...step === undefined ? [] : [`ENDED EARLY during: ${step}`], ...lines, "", text].join("\n");
}
try {
  const kept = localStorage.getItem(keptKey);
  if (kept) show(JSON.parse(kept) as Kept);
} catch { /* Then there is none to show. */ }

share.hidden = !("share" in navigator);
share.addEventListener("click", () => { navigator.share({ title: "Under sail: benchmark", text: full.textContent }).catch(() => {}); });
copy.addEventListener("click", async () => {
  try {
    await navigator.clipboard.writeText(full.textContent);
    copy.textContent = "Copied";
  } catch {
    full.closest("details")!.open = true;
    getSelection()!.selectAllChildren(full);
    copy.textContent = "Selected below, copy it from there";
  }
  setTimeout(() => { copy.textContent = "Copy the report"; }, 3000);
});
element("stop").addEventListener("click", () => location.reload());
element("start").addEventListener("click", () => void run(false));
element("start-long").addEventListener("click", () => void run(true));

let stage: Stage | undefined;
function leave(): void {
  stage?.close();
  stage = undefined;
  element("stage").replaceChildren();
}
/** What the stage answers, without a tie to its frame. */
const own = async <T>(answer: Promise<T>): Promise<T> => structuredClone(await answer);
/** Opens the game anew in a frame of its own, as a visit does. */
async function visit(options: Visit): Promise<{ stage: Stage; opening: Opening }> {
  leave();
  const frame = document.createElement("iframe");
  frame.src = `./stage.html${location.search}`;
  const loaded = new Promise<void>(done => { frame.onload = () => done(); });
  element("stage").append(frame);
  await loaded;
  const opened = (frame.contentWindow as unknown as { stage: Stage }).stage;
  stage = opened;
  return { stage: opened, opening: await own(opened.open(options)) };
}

/** The times between the calls of an idle page. */
function idleIntervals(count: number): Promise<number[]> {
  return new Promise(done => {
    const calls: number[] = [];
    const call = (timeMs: number): void => {
      if (calls.push(timeMs) > count) done(differences(calls));
      else requestAnimationFrame(call);
    };
    requestAnimationFrame(call);
  });
}

/** Whether the browser had the engine, though it may have asked whether that is still the current one. */
const keptDownload = ({ transferredBytes, fileBytes }: Opening): boolean => transferredBytes !== undefined && transferredBytes < (fileBytes ?? 0) / 2;
function describeOpening(report: Report, title: string, opening: Opening): void {
  const { pageMs, downloadMs, transferredBytes, engineMs, adapterMs, deviceMs, builds, busy, createdMs, server, serverMs, callbacksMs, handedMs, pictureMs } = opening;
  const from = (times: number[]): string => `${ms(times[1]! - times[0]!)}, until ${ms(times[1]!)}`;
  const { aloneMs, besidePageMs, pageMs: workMs } = shaderTime(builds, busy);
  report.section(title,
    `page: until ${ms(pageMs)}`,
    `download of the engine: ${from(downloadMs)}, ${transferredBytes === undefined ? "size not told" : `${transferredBytes ? `${megabytes(transferredBytes)} over the network` : "nothing over the network"}${keptDownload(opening) ? ", kept from before" : ""}`}`,
    `“Drawing the sea”, as the game's page calls all of the following: ${ms(pictureMs - downloadMs[1]!)}`,
    `start of the engine: ${ms(engineMs - downloadMs[1]!)}, until ${ms(engineMs)}`,
    `graphics adapter: ${from(adapterMs)}; device: ${from(deviceMs)}`,
    `shaders: ${builds.length} programs; ${ms(aloneMs)} in which the page waited for nothing else, and ${ms(besidePageMs)} beside the page's own work, when they were built or already done`,
    `page's own work while the engine started (the world's map, the boats' pictures): ${ms(workMs)} in ${busy.length} pieces, longest ${ms(Math.max(0, ...busy.map(({ startMs, endMs }) => endMs - startMs)))}`,
    `engine ready: ${ms(createdMs)}`,
    `server: ${server}${serverMs === undefined ? "" : `, connection open at ${ms(serverMs)}`}`,
    `work in ${callbacksMs.length} callbacks up to the first picture: ${ms(callbacksMs.reduce((sum, time) => sum + time, 0))}, longest ${ms(Math.max(...callbacksMs))}`,
    `first picture: handed to the browser at ${ms(handedMs)}; the page heard that it was finished ${ms(pictureMs - handedMs)} later, after the browser's own work, the chip's, and any wait for the page's thread`,
    `memory: engine ${opening.engineBytes === undefined ? "not told" : megabytes(opening.engineBytes)}, textures and buffers it asked for ${megabytes(opening.graphicsBytes)}`,
  );
}
/** Each program, the slowest first. */
const programLines = (times: Programs, note: (name: string) => string): string[] =>
  Object.keys(times).sort((one, other) => times[other]! - times[one]!).map(name => `  ${name}: ${ms(times[name]!)}${note(name)}`);

const sumOf = (passes: Map<string, number>): number | undefined => passes.size ? [...passes.values()].reduce((sum, time) => sum + time, 0) : undefined;
const timesOf = ({ msPerPicture, pageMs, passes }: FlatOut): FlatOutTimes => ({ msPerPicture, pageMs, passesMs: sumOf(passes) });
function describeFlatOut(name: string, flatOut: FlatOut): string {
  const times = timesOf(flatOut);
  return `${name}, ${flatOut.size}: ${ms(times.msPerPicture)} per picture; page ${ms(times.pageMs)}${heldByPage(times) ? ", which holds it up, so the graphics need less" : ""}${times.passesMs === undefined ? "" : `; passes ${ms(times.passesMs)}`}`;
}
const sizesOf = ({ sizes }: Sailing): string => sizes.map(([, size]) => size).join(", then ");
/** A row for each pass, the most expensive first. */
function passTable(columns: [name: string, passes: Map<string, number>][]): string[] {
  const names = new Set(columns.flatMap(([, passes]) => [...passes.keys()]));
  const most = (name: string): number => Math.max(...columns.map(([, passes]) => passes.get(name) ?? 0));
  const row = (name: string, value: (passes: Map<string, number>) => number): string =>
    `  ${name}: ${columns.map(([column, passes]) => `${column} ${passes.size ? value(passes).toFixed(2) : "–"}`).join(", ")}`;
  return [
    "time of each pass in ms, medians; browsers round them. Chips that work in tiles do parts of passes at once, so the sum can be more than a picture takes",
    ...[...names].sort((first, second) => most(second) - most(first)).map(name => row(name, passes => passes.get(name) ?? 0)),
    row("sum", passes => [...passes.values()].reduce((sum, time) => sum + time, 0)),
  ];
}

const QUICK_STEPS = 6, LONG_STEPS = 9;
/** A step that tells nothing new for so long has got stuck. The slowest phones build shaders for minutes. */
const STUCK_MS = 5 * 60_000;
/** Runs remembered of other versions of the game, trials or browsers. */
const OTHER_VERSIONS_KEPT = 5;
const HEAT_ROUNDS = 10, HEAT_ROUND_SECONDS = 30;

async function run(long: boolean): Promise<void> {
  menu.hidden = true;
  running.hidden = false;
  const findings: Findings = {}, failures: string[] = [], startedAt = new Date(), startedMs = performance.now();
  let steps = 0, name = "", newsMs = 0, hiddenMs = 0, hiddenSinceMs: number | undefined;
  const store = (): void => {
    newsMs = performance.now();
    keep({ text: report.toString(), summary: summarize(findings), step: name });
  };
  const report = new Report(store);

  let wake: WakeLockSentinel | undefined;
  const stayAwake = async (): Promise<void> => { wake = await navigator.wakeLock?.request("screen").catch(() => undefined); };
  // A page that is left or reloaded is hidden last of all.
  let leaving = false;
  addEventListener("pagehide", () => { leaving = true; });
  const watchHiding = (): void => {
    if (leaving) return;
    if (document.hidden) {
      hiddenSinceMs = performance.now();
      findings.hidden = true;
      // The browser may close the page before it comes back.
      store();
    } else if (hiddenSinceMs !== undefined) {
      hiddenMs += performance.now() - hiddenSinceMs;
      hiddenSinceMs = undefined;
      store();
      // The browser took the lock back.
      void stayAwake();
    }
  };
  document.addEventListener("visibilitychange", watchHiding);
  await stayAwake();

  /** One failure doesn't end the run, nor does a step that never ends. */
  async function measure(what: string, work: () => Promise<void>): Promise<void> {
    name = what;
    step.textContent = `${name}…`;
    progress.value = steps++ / (long ? LONG_STEPS : QUICK_STEPS);
    store();
    let watch: number | undefined;
    const stuck = new Promise<never>((_, reject) => {
      watch = setInterval(() => { if (!document.hidden && performance.now() - newsMs > STUCK_MS) reject(new Error("nothing happened for minutes")); }, 5000);
    });
    try {
      await Promise.race([work(), stuck]);
    } catch (error) {
      failures.push(`${name}: ${(error as Error | undefined)?.message ?? String(error)}`);
      leave();
    } finally { clearInterval(watch); }
  }

  let refreshMs = 1000 / 60, adapter: GPUAdapter | undefined;
  await measure("Looking at the device", async () => {
    const { usual, compatible } = await describeDevice(report);
    adapter = usual ?? compatible;
    findings.device = { usual: Boolean(usual), compatible: Boolean(compatible), webGpu: "gpu" in navigator, webTransport: "WebTransport" in window };
    const idle = await idleIntervals(90);
    refreshMs = median(idle);
    const clock = Array.from({ length: 20_000 }, () => performance.now());
    report.section("Clock and screen",
      `refreshes: ${(1000 / refreshMs).toFixed(1)} a second while the page is idle, every ${ms(refreshMs)}; 95% within ${ms(quantile(idle, .95))}, worst ${ms(Math.max(...idle))}`,
      `the page's clock moves in steps of ${clockStep(clock).toFixed(3)} ms`,
    );
    if (usual) report.section("The game's speed test for phones", await describeGraphicsSpeed(navigator.gpu));
  });

  let first: Opening | undefined, connection: Opening["connection"], wantedPerSecond = Infinity;
  const timed = long && adapter?.features.has("timestamp-query") === true;
  const note = (name: string, flatOut: FlatOut): void => {
    (findings.presets ??= {})[name] = { ...timesOf(flatOut), size: flatOut.size };
    report.more(describeFlatOut(name, flatOut));
  };

  if (adapter) {
    /** By what builds other programs: the engine, its trials and the browser. */
    let earlier: Record<string, EarlierRun> = {}, version = "", times: Programs = {}, again: Programs = {}, fresh: Programs = {};
    const describePrograms = (): void => {
      if (!Object.keys(again).length) return;
      const { longest, origin, line } = judgeShaders({ first: times, again, last: earlier[version], fresh });
      findings.shaders = line;
      report.section("Shader programs, each at the first opening",
        "Browsers don't tell which they had kept. “Kept” is one that took a small part of the longest it ever did here, “built anew” one that took long and right after only a small part of that, or both times as long as a known build",
        "times are without the page's own work meanwhile; a device without a touch screen builds several at once, so each contains waiting for others",
        ...programLines(times, name => `, right after ${ms(again[name] ?? NaN)}, longest known ${ms(longest[name]!)}: ${origin[name]}`));
    };
    const remember = (builtOthers: boolean): void => {
      if (!first) return;
      const { longest, built, pushed } = judgeShaders({ first: times, again, last: earlier[version], fresh });
      // What this run built can have pushed out the programs of the others.
      const others = Object.entries(earlier).filter(([other]) => other !== version).map(([other, run]) => [other, { ...run, pushed: Object.keys(run.longest) }] as const)
        .sort(([, one], [, other]) => other.at.localeCompare(one.at)).slice(0, OTHER_VERSIONS_KEPT);
      const run: EarlierRun = { at: startedAt.toISOString(), pictureMs: first.pictureMs, longest, built, pushed: builtOthers ? Object.keys(longest) : pushed };
      try { localStorage.setItem(earlierRunsKey, JSON.stringify({ ...Object.fromEntries(others), [version]: run })); } catch { /* The next run then knows nothing of this one. */ }
    };
    await measure("Opening the game", async () => {
      const { stage, opening } = await visit({ server: true });
      first = opening;
      connection = opening.connection;
      findings.simpleOnly = opening.simpleOnly;
      wantedPerSecond = Number(new URLSearchParams(opening.settings).get("fps")) || Infinity;
      findings.wantedMs = Math.max(refreshMs, 1000 / wantedPerSecond);
      findings.opening = { firstMs: opening.pictureMs, seaMs: opening.pictureMs - opening.downloadMs[1]!, shaders: shaderTime(opening.builds, opening.busy), callbacksMs: opening.callbacksMs.reduce((sum, time) => sum + time, 0), handedMs: opening.handedMs, kept: keptDownload(opening) };
      describeOpening(report, "Opening the game, as this browser has it now", opening);
      const { engine, trials } = stage;
      version = [engine, opening.simple, ...trials, navigator.userAgent].join(" ");
      try { earlier = JSON.parse(localStorage.getItem(earlierRunsKey) ?? "{}") as typeof earlier; } catch { /* Then this is the first. */ }
      const last = earlier[version];
      times = programs(opening.builds, opening.busy);
      remember(false);
      report.more(
        `the player's settings: ${opening.settings}; graphics: ${opening.simple ? "simple" : "full"}; trials: ${trials.join(", ") || "none"}; engine: ${engine}`,
        last ? `the last run here like this, ${last.at}, had its first picture after ${ms(last.pictureMs)}` : `no earlier run here with this version of the game, its trials and the browser${Object.keys(earlier).length ? ", but with another" : ""}`,
      );
    });
    await measure("Opening it again", async () => {
      const { opening } = await visit({ server: true });
      describeOpening(report, "Opening it again right after", opening);
      if (!first || !findings.opening) return;
      findings.opening.againMs = opening.pictureMs;
      again = programs(opening.builds, opening.busy);
      remember(false);
      describePrograms();
    });
    const isAutomatic = (): boolean => {
      const settings = new URLSearchParams(first?.settings);
      return settings.get("resolution") === "auto" && settings.get("fps") !== "0" && !first?.simple;
    };
    const settle = (): Promise<Settling> => own(stage!.settle(isAutomatic() ? 45 : 4));
    await measure("Sailing", async () => {
      if (!stage) await visit({});
      const waitedMs = await stage!.sail(), settling = await settle(), early = pictures(settling.frames);
      report.section("Evenness, sailing without the server",
        `beginning the run took ${ms(waitedMs)}`,
        `${((settling.frames.at(-1)!.endMs - settling.frames[0]!.startMs) / 1000).toFixed(0)} s to settle at ${sizesOf(settling)}${settling.settled || !isAutomatic() ? "" : ", but it never stayed the same for long"}, with ${(1000 / mean(differences(early.map(({ callbackMs }) => callbackMs)))).toFixed(1)} pictures a second`);
      const sailing = await own(stage!.play(15));
      report.more(`from here on for 15 s, drawn at ${sizesOf(sailing)}`);
      findings.drawn = { size: sailing.sizes.at(-1)![1], automatic: isAutomatic(), settled: settling.settled };
      findings.even = describeEvenness(report, sailing.frames, refreshMs, wantedPerSecond);
      const drawn = pictures(sailing.frames), graphics = chipMs(drawn);
      report.more("every picture, in ms: since the one before / page's work / graphics at most / callback until finished",
        `  ${drawn.map(({ callbackMs, startMs, endMs, doneMs }, index) => [callbackMs - (drawn[index - 1]?.callbackMs ?? callbackMs), endMs - startMs, graphics[index]!, doneMs - callbackMs].map(time => Math.round(time)).join("/")).join(" ")}`);
    });

    const simple = first?.simple ?? false;
    await measure("Drawing as fast as it can", async () => {
      if (timed) {
        remember(true);
        await visit({ withTimestamps: true });
      } else if (!stage) await visit({});
      await stage!.sail();
      report.section("Graphics, one moment drawn over and over", "the time per picture is that of the graphics, the browser's own work for the chip included, unless the page holds it up", timed && "opened once more for this with passes that the chip times, which the browser builds other shaders for");
      const columns: [string, Map<string, number>][] = [];
      if (timed) {
        // Automatic resolution began anew with this opening.
        const { settled } = await settle(), { passes, sizes } = await own(stage!.play(4, true)), size = sizes.at(-1)![1], sum = sumOf(passes);
        findings.passes = sum === undefined ? undefined : { ms: sum, size };
        report.more(`sailing on for the passes at ${size}${settled ? "" : ", still looking for the right resolution"}; the pictures above were judged at ${findings.drawn?.size}`);
        columns.push([`sailing at ${size}`, passes]);
      }
      const draw = (settings: string): Promise<FlatOut> => own(stage!.flatOut(settings, timed));
      const drawPreset = async (quality: string): Promise<void> => {
        const flatOut = await draw(`${simple ? "" : `quality=${quality}&`}resolution=window`);
        note(quality, flatOut);
        columns.push([quality, flatOut.passes]);
      };
      for (const quality of simple ? ["simple"] : ["low", "medium", "high"]) await drawPreset(quality);
      for (const quality of contradicting(findings.presets!, findings.wantedMs!)) {
        report.more("too slow, though a dearer preset is fast enough, so once more:");
        await drawPreset(quality);
      }
      if (timed) report.more(...passTable(columns));
      if (simple) {
        report.more(describeFlatOut("simple at full resolution", await draw("resolution=full")));
        return;
      }
      const quality = new URLSearchParams(first?.settings).get("quality")!;
      const sizes: { megapixels: number; ms: number }[] = [];
      for (const resolution of ["half", "window", "full"]) {
        const flatOut = await draw(`quality=${quality}&resolution=${resolution}`);
        report.more(describeFlatOut(`${quality} at ${resolution} resolution`, flatOut));
        const [width = 0, height = 0] = flatOut.size.split(" × ").map(Number), times = timesOf(flatOut);
        if (times.passesMs !== undefined || !heldByPage(times)) sizes.push({ megapixels: width * height / 1e6, ms: chipMostMs(times) });
      }
      report.more("the player's preset at window resolution came twice, so other differences as small as between those two say nothing");
      const [least, most] = [sizes[0], sizes.at(-1)];
      if (least && most && most.megapixels > least.megapixels) {
        const perMegapixel = (most.ms - least.ms) / (most.megapixels - least.megapixels);
        report.more(`so ${ms(perMegapixel)} for each million pixels, and ${ms(least.ms - perMegapixel * least.megapixels)} whatever the resolution (from the fewest and the most pixels)`);
      }
    });
    leave();

    if (long) {
      if (!simple) await measure("Trying the simple graphics", async () => {
        const { opening } = await visit({ simple: true, withTimestamps: timed });
        await stage!.sail();
        report.section("The simple graphics", `${opening.builds.length} shader programs; first picture after ${ms(opening.pictureMs)}`);
        const flatOut = await own(stage!.flatOut("resolution=window", timed));
        note("simple", flatOut);
        if (timed) report.more(...passTable([["simple", flatOut.passes]]));
      });
      await measure("Opening it as on a first visit", async () => {
        const { opening } = await visit({ freshShaders: true });
        describeOpening(report, "Opening it with shaders the browser never saw", opening);
        fresh = programs(opening.builds, opening.busy);
        remember(true);
        // Knows better now how long each takes to build.
        describePrograms();
      });
      await measure("Sailing for some minutes", async () => {
        await visit({});
        await stage!.sail();
        const atOnce = async (): Promise<number> => (await own(stage!.flatOut("resolution=window"))).msPerPicture;
        // Two each, because one can be a hiccup.
        const before = [await atOnce(), await atOnce()];
        report.section("Heat", `sailing on with the player's settings; battery ${await battery()}`, `one moment drawn over and over before: ${before.map(ms).join(" and ")} per picture`);
        await stage!.sail();
        for (let round = 0; round < HEAT_ROUNDS; round += 1) {
          step.textContent = `Sailing for some minutes, ${round + 1} of ${HEAT_ROUNDS}…`;
          const sailing = await own(stage!.play(HEAT_ROUND_SECONDS)), drawn = pictures(sailing.frames);
          report.more(`  ${Math.round((performance.now() - startedMs) / 1000)} s: ${(1000 / mean(differences(drawn.map(({ callbackMs }) => callbackMs)))).toFixed(1)} pictures a second at ${sizesOf(sailing)}, page ${ms(mean(drawn.map(({ startMs, endMs }) => endMs - startMs)))}, graphics at most ${ms(median(chipMs(drawn)))}`);
        }
        const after = [await atOnce(), await atOnce()];
        findings.heat = { firstMs: mean(before), lastMs: mean(after) };
        report.more(`the same after: ${after.map(ms).join(" and ")}; battery ${await battery()}`);
      });
      leave();
    }
  }

  await measure("Listening to the server", async () => {
    if (connection) findings.connection = await measureConnection(report, connection, 10);
    else report.section("Connection", "not watched, because the game opened none");
  });

  document.removeEventListener("visibilitychange", watchHiding);
  await wake?.release();
  if (hiddenSinceMs !== undefined) hiddenMs += performance.now() - hiddenSinceMs;
  report.section("What this can’t tell",
    "when the screen really showed a picture: no browser says, so that time is estimated from when the page heard that it was finished",
    adapter && !timed && `how long the chip took for each pass: ${long ? "this browser has no clock for that" : "only the long run asks, because the browser builds other shaders for it, which could push the game's out of its store"}`,
    "which functions the processor spends its time in: browsers only profile pages whose server allows it, which GitHub Pages can’t",
    "temperature and clock rates, which browsers keep to themselves; the game’s sound, which stays silent here; sailing with others, whose boats and replayed commands come on top",
    `the page was in the background, or the screen off, for ${ms(hiddenMs)}`,
  );
  if (failures.length) report.section("What failed", ...failures);
  report.first(`Benchmark of Under sail, ${long ? "long" : "quick"} run, ${startedAt.toISOString()}`, [
    `took ${Math.round((performance.now() - startedMs) / 1000)} s; ${failures.length ? `${failures.length} steps failed, see the end` : "every step finished"}`,
  ]);
  const lines = summarize(findings);
  if (failures.length) lines.push("Some of it didn’t work here. The report says what.");
  const kept: Kept = { text: report.toString(), summary: lines };
  keep(kept);
  show(kept);
  running.hidden = true;
  menu.hidden = false;
  scrollTo(0, 0);
}
