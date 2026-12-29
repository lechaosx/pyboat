import assert from "node:assert/strict";
import { test } from "node:test";
import { chipMs, clockStep, evenness, pictures, type Frame } from "../src/bench/frames.ts";
import { summarize, type FlatOutTimes } from "../src/bench/report.ts";
import { judgeShaders, programs, shaderTime, type EarlierRun, type Programs } from "../src/bench/shaders.ts";

const REFRESH_MS = 1000 / 60;
/** Pictures drawn at these refreshes, each `workMs` on the page and `chipMs` on the chip. */
function drawnAt(refreshes: number[], { workMs = 2, chipMs = 5, refreshMs = REFRESH_MS }: { workMs?: number; chipMs?: number; refreshMs?: number } = {}): Frame[] {
  return refreshes.map((refresh) => {
    const callbackMs = refresh * refreshMs, submitMs = callbackMs + workMs;
    return { callbackMs, startMs: callbackMs, pictureMs: callbackMs + 1, encodeMs: callbackMs + 1, submitMs, endMs: submitMs, doneMs: submitMs + chipMs };
  });
}
/**
 * The game's loop on a device where the page needs `pageMs` for a picture and
 * `chipMs` pass until it is finished: a picture is due every `wantedMs` at the
 * nearest refresh, at most three are under way, and news waits for the thread.
 */
function sailed({ pageMs, chipMs, wantedMs = 1000 / 30, seconds = 20 }: { pageMs: number; chipMs: number; wantedMs?: number; seconds?: number }): Frame[] {
  const frames: Frame[] = [];
  let freeMs = 0, chipFreeMs = 0, dueMs = 0, underWay: { frame: Frame; endsMs: number }[] = [];
  for (let callbackMs = 0; callbackMs < seconds * 1000;) {
    const heard = underWay.filter(({ endsMs }) => endsMs <= callbackMs);
    for (const { frame, endsMs } of heard) frame.doneMs = Math.max(endsMs, freeMs > endsMs ? freeMs + .1 : endsMs);
    underWay = underWay.filter(({ endsMs }) => endsMs > callbackMs);
    const startMs = callbackMs + .2, frame: Frame = { callbackMs, startMs, endMs: startMs + 1 };
    if (callbackMs + REFRESH_MS / 2 >= dueMs && underWay.length < 3) {
      const endMs = startMs + pageMs;
      Object.assign(frame, { pictureMs: startMs + pageMs / 2, encodeMs: startMs + pageMs / 2, submitMs: endMs, endMs });
      chipFreeMs = Math.max(chipFreeMs, endMs) + chipMs;
      underWay.push({ frame, endsMs: chipFreeMs });
      dueMs = Math.max(dueMs + wantedMs, callbackMs + wantedMs / 2);
    }
    frames.push(frame);
    freeMs = frame.endMs;
    callbackMs = Math.ceil((freeMs + .1) / REFRESH_MS) * REFRESH_MS;
  }
  return frames;
}
const near = (actual: number, expected: number): void => assert.ok(Math.abs(actual - expected) < 1e-6, `${actual} instead of ${expected}`);
const pace = (frames: Frame[], { passesMs, timedAt = "600 × 1000", refreshMs = REFRESH_MS }: { passesMs?: number; timedAt?: string; refreshMs?: number } = {}): string =>
  summarize({ even: evenness(frames, refreshMs, 30), wantedMs: 1000 / 30, drawn: { size: "600 × 1000", automatic: true, settled: true }, passes: passesMs === undefined ? undefined : { ms: passesMs, size: timedAt } })[0]!;

test("pictures for every second refresh are even at 30 a second", () => {
  const even = evenness(drawnAt([0, 2, 4, 6, 8]), REFRESH_MS, 30);
  near(even.picturesPerSecond, 30);
  assert.equal(even.late, 0);
  assert.deepEqual(even.refreshes, [0, 4]);
  assert.ok(even.offMs.every((ms) => Math.abs(ms) < 1e-6));
});

test("a late picture is put down to what held it up", () => {
  const of = (frames: Frame[]) => evenness(frames, REFRESH_MS, 60).lateBy;
  assert.deepEqual(of(drawnAt([0, 2, 4], { workMs: 20 })), { page: 2, chip: 0, browser: 0 });
  assert.deepEqual(of(drawnAt([0, 2, 4], { chipMs: 25 })), { page: 0, chip: 2, browser: 0 });
  assert.deepEqual(of(drawnAt([0, 2, 4])), { page: 0, chip: 0, browser: 2 });
});

test("a slow chip is not put down to a page that keeps within a picture's time, though it takes longer than a refresh", () => {
  for (const pageMs of [5, 18, 28]) {
    const { late, lateBy } = evenness(sailed({ pageMs, chipMs: 40 }), REFRESH_MS, 30);
    assert.ok(late > .2, `${late} late`);
    assert.equal(lateBy.page, 0);
    assert.ok(lateBy.chip > 9 * lateBy.browser, JSON.stringify(lateBy));
  }
});

test("the summary names what is too slow", () => {
  assert.match(pace(sailed({ pageMs: 18, chipMs: 40 })), /^The game draws 25 pictures.* wait for the graphics:.* long run/);
  assert.match(pace(sailed({ pageMs: 60, chipMs: 10 })), / wait for the processor, which needs 60 ms for a typical picture, and there are 33 ms/);
  assert.match(pace(sailed({ pageMs: 18, chipMs: 10 })), /^The game draws 30 pictures a second evenly at [^.]*\.$/);
  assert.match(pace(drawnAt(Array.from({ length: 41 }, (_, index) => Math.floor(2.5 * index)))), /Neither/);
});

test("news of finished pictures that comes late to a busy page isn't put down to the graphics", () => {
  const frames = sailed({ pageMs: 85, chipMs: 10 }), drawn = pictures(frames);
  drawn.forEach((picture, index) => { picture.doneMs = (drawn[index + 2] ?? picture).endMs + 5; });
  assert.match(pace(frames), / wait for the processor.* can’t be told/);
  assert.doesNotMatch(pace(frames), /Both/);
});

test("a processor that is too slow for the wanted pace isn't blamed for a wait far longer than its work", () => {
  const frames = sailed({ pageMs: 38, chipMs: 105 });
  assert.match(pace(frames), /The processor needs 38 ms .* longer wait is for the graphics: the chip, or/);
  assert.match(pace(frames, { passesMs: 12 }), /longer wait is for the browser’s own work.* needs only 12 ms/);
  assert.match(pace(frames, { passesMs: 100 }), /Both the processor and the graphics chip/);
  assert.match(pace(sailed({ pageMs: 34, chipMs: 10 })), /wait for the processor/);
});

test("timed passes tell the chip from everything before it", () => {
  const slowChip = sailed({ pageMs: 18, chipMs: 40 }), slowPage = sailed({ pageMs: 45, chipMs: 60 });
  assert.match(pace(slowChip, { passesMs: 38 }), /wait for the graphics chip, which needs 38 ms/);
  assert.match(pace(slowChip, { passesMs: 10 }), /wait for the browser’s own work.* needs only 10 ms/);
  assert.match(pace(slowPage, { passesMs: 58 }), /Both the processor and the graphics chip.* 45 ms .*the chip 58 ms/);
  assert.match(pace(slowPage, { passesMs: 10 }), /wait for the processor.*chip needs only 10 ms/);
});

test("passes timed at another resolution only tell what holds at the pictures' own", () => {
  const frames = sailed({ pageMs: 18, chipMs: 40 });
  // Half the pixels take at least half the time, and at most as long.
  assert.match(pace(frames, { passesMs: 51, timedAt: "1200 × 1000" }), /wait for the graphics: the chip, or .*another resolution/);
  assert.match(pace(frames, { passesMs: 90, timedAt: "1200 × 1000" }), /wait for the graphics chip, which needs 45 to 90 ms/);
  assert.match(pace(frames, { passesMs: 20, timedAt: "1200 × 1000" }), /browser’s own work.* needs only 10 to 20 ms/);
  assert.match(pace(frames, { passesMs: 20, timedAt: "300 × 1000" }), /wait for the graphics: the chip, or .*another resolution/);
});

test("a chip busy for nearly all of a picture's time isn't called too slow, because one with time to spare slows its clock", () => {
  assert.match(pace(sailed({ pageMs: 18, chipMs: 40 }), { passesMs: 30 }), /wait for the graphics: the chip, or .*30 ms.*slows its clock/);
  assert.match(pace(sailed({ pageMs: 60, chipMs: 10 }), { passesMs: 30 }), /wait for the processor.* can’t be told/);
});

test("33 and 50 ms in turn are told from a steady 40 ms", () => {
  const inTurn = Array.from({ length: 101 }, (_, index) => Math.floor(2.5 * index));
  assert.match(pace(drawnAt(inTurn, { chipMs: 40 })), /24 pictures a second at .*\. That is uneven: some stay for 33 ms and others for 50/);
  const steady = Array.from({ length: 101 }, (_, index) => index);
  assert.match(pace(drawnAt(steady, { chipMs: 39, refreshMs: 40 }), { refreshMs: 40 }), /^The game draws 25 pictures a second evenly/);
  const steadyOnFastScreen = steady.map((index) => 5 * index);
  assert.match(pace(drawnAt(steadyOnFastScreen, { chipMs: 39, refreshMs: 8 }), { refreshMs: 8 }), /25 pictures a second at .*\. That is even, but 30 are wanted/);
});

test("a chip is only judged where the page doesn't hold it up", () => {
  const judge = (times: FlatOutTimes): string => summarize({ wantedMs: 1000 / 30, presets: { medium: { ...times, size: "412 × 860" } } })[0]!;
  assert.match(judge({ msPerPicture: 20, pageMs: 5 }), /at 412 × 860, .*the graphics are fast enough for Balanced/);
  assert.match(judge({ msPerPicture: 45, pageMs: 18 }), /too slow for Balanced/);
  assert.match(judge({ msPerPicture: 60, pageMs: 58 }), /can’t be told, because the processor takes longer/);
  assert.match(judge({ msPerPicture: 131, pageMs: 54 }), /can’t be told/);
  assert.match(judge({ msPerPicture: 60, pageMs: 58, passesMs: 10 }), /the graphics chip is fast enough for Balanced/);
  assert.match(judge({ msPerPicture: 60, pageMs: 58, passesMs: 50 }), /too slow for Balanced/);
  assert.match(judge({ msPerPicture: 20, pageMs: 18 }), /fast enough/);
});

test("a preset isn't called too slow beside a dearer one that is fast enough", () => {
  const judge = (...times: (number | [msPerPicture: number, pageMs: number])[]): string => {
    const presets = Object.fromEntries(["low", "medium", "high"].map((name, index) => {
      const time = times[index]!, [msPerPicture, pageMs] = typeof time === "number" ? [time, 5] : time;
      return [name, { msPerPicture, pageMs, size: "412 × 860" }];
    }));
    return summarize({ wantedMs: 1000 / 30, presets })[0]!;
  };
  assert.match(judge(24, 29, 28), /fast enough for Performance and Quality\..*Balanced can’t be told, because.*contradict/);
  assert.doesNotMatch(judge(24, 29, 28), /too slow/);
  assert.match(judge(20, 40, 60), /fast enough for Performance and too slow for Balanced and Quality/);
  // Where the page hides the chip's time, the others can still tell.
  assert.match(judge([30, 29], 20, 40), /fast enough for Performance and Balanced and too slow for Quality/);
  assert.match(judge(20, 40, [60, 58]), /fast enough for Performance and too slow for Balanced and Quality/);
});

test("a picture that the chip finishes a refresh later than the others is shown at the wrong time", () => {
  const frames = drawnAt([0, 1, 2, 3, 4]);
  frames[2]!.doneMs! += REFRESH_MS;
  const { offMs, unseen } = evenness(frames, REFRESH_MS, 60);
  [0, REFRESH_MS, -REFRESH_MS, 0].forEach((ms, index) => near(offMs[index]!, ms));
  assert.equal(unseen, .25);
});

test("the chip's time for a picture begins when it is free", () => {
  const frames = drawnAt([0, 1], { workMs: 0, chipMs: 30 });
  frames[1]!.doneMs = 60;
  assert.deepEqual(chipMs(pictures(frames)), [30, 30]);
});

test("the smallest step of a rounded clock is found", () => {
  near(clockStep([.3, .1, .1, .7, .2, .2]), .1);
});

test("a freeze of the chip is put down to it, though two more pictures were already waiting", () => {
  const drawn = drawnAt([0, 1, 2, 3, 4, 120, 121]);
  for (const frozen of drawn.slice(2, 5)) frozen.doneMs = 119 * REFRESH_MS;
  // The browser goes on calling the page, which may draw nothing.
  const waiting = Array.from({ length: 115 }, (_, index): Frame => ({ callbackMs: (index + 5) * REFRESH_MS, startMs: (index + 5) * REFRESH_MS, endMs: (index + 5) * REFRESH_MS + 1 }));
  const frames = [...drawn.slice(0, 5), ...waiting, ...drawn.slice(5)];
  assert.deepEqual(evenness(frames, REFRESH_MS, 60).lateBy, { page: 0, chip: 1, browser: 0 });
});

test("seconds in which the browser didn't call the page are named on their own and blamed on nothing", () => {
  const stops = (frames: Frame[], atMs: number, forMs: number): Frame[] => frames.map((frame) => {
    const moved = (ms: number | undefined): number | undefined => ms !== undefined && ms > atMs ? ms + forMs : ms;
    return Object.fromEntries(Object.entries(frame).map(([name, ms]) => [name, moved(ms)])) as unknown as Frame;
  });
  const steady = sailed({ pageMs: 18, chipMs: 10 }), slowPage = sailed({ pageMs: 60, chipMs: 10 });
  const line = pace(stops(steady, steady[300]!.startMs - .1, 17_000));
  assert.match(line, /30 pictures a second.*17 s.*didn’t call the page/);
  assert.doesNotMatch(line, /late|uneven|wait for the/);
  // Without the stop, the pace and what holds it up are the same.
  const usual = pace(slowPage).match(/draws (\d+).*(They wait.*)$/)!, stopped = pace(stops(slowPage, slowPage[100]!.startMs - .1, 17_000));
  assert.ok(stopped.includes(`draws ${usual[1]} `) && stopped.includes(usual[2]!), stopped);
  const few = pace(stops(sailed({ pageMs: 41, chipMs: 10, seconds: .3 }), 150, 17_000));
  assert.match(few, /too few pictures.*17 s.*didn’t call the page/);
  assert.doesNotMatch(few, /wait for the/);
});

test("sailing with one long freeze is not called even", () => {
  const refreshes = Array.from({ length: 300 }, (_, index) => 2 * index + (index > 100 ? 208 : 0));
  const line = pace(drawnAt(refreshes));
  assert.doesNotMatch(line, /evenly/);
  assert.match(line, /3\.5 s/);
});

test("the page's own work is kept apart from the time of the shaders", () => {
  const builds = [{ name: "a", startMs: 0, endMs: 100 }, { name: "b", startMs: 100, endMs: 1000 }, { name: "never", startMs: 1000 }];
  const busy = [{ startMs: 50, endMs: 150 }, { startMs: 900, endMs: 1300 }];
  assert.deepEqual(shaderTime(builds, busy), { aloneMs: 800, besidePageMs: 200, pageMs: 500 });
  assert.deepEqual(programs(builds, busy), { a: 50, b: 750 });
});

const cold: Programs = { sea: 13_000, light: 9_000, small: 30 }, warm: Programs = { sea: 40, light: 30, small: 20 };
// Read from the browser's store, which takes a slow phone a moment.
const stored: Programs = { sea: 500, light: 300, small: 25 };
const earlier: EarlierRun = { at: "", pictureMs: 0, longest: cold, built: cold, pushed: [] };

test("opening the game names its largest part first, and how fast a slow download came", () => {
  const opened = { firstMs: 32_500, againMs: 518, seaMs: 1473, pageMs: 701, downloadMs: 30_315, downloadBytes: 2_400_000, engineMs: 1048, shaders: { aloneMs: 50, besidePageMs: 4, pageMs: 49 }, callbacksMs: 61, handedMs: 32_477 };
  assert.match(summarize({ opening: opened })[0]!, /^Opening the game took 33 s: 30 s for the download \(2\.4 MB at 0\.6 Mbit\/s\), 1\.0 s for starting the engine, 0\.7 s .*“Drawing the sea” was 1\.5 s/);
  const built = { ...opened, firstMs: 27_000, seaMs: 26_000, pageMs: 60, downloadMs: 80, downloadBytes: undefined, engineMs: 111, shaders: { aloneMs: 20_000, besidePageMs: 2000, pageMs: 3000 }, callbacksMs: 200, handedMs: 25_000 };
  assert.match(summarize({ opening: built })[0]!, /^Opening the game took 27 s: 20 s for nothing but shaders, 3\.2 s for the page’s own work.*2\.0 s for the first picture/);
  assert.doesNotMatch(summarize({ opening: built })[0]!, /download \(/);
});

test("a player whose settings choose the simple picture is told so, and reads about both", () => {
  const even = evenness(sailed({ pageMs: 18, chipMs: 40 }), REFRESH_MS, 30), simpleEven = evenness(sailed({ pageMs: 5, chipMs: 5 }), REFRESH_MS, 30);
  const [first, ...others] = summarize({ wantedMs: 1000 / 30, chosen: "simple", even, drawn: { size: "600 × 1000", automatic: true, settled: true }, simple: { even: simpleEven, drawn: { size: "703 × 1333", automatic: false, settled: true } } });
  assert.match(first!, /settings say Simple/);
  assert.match(others[0]!, /^In the realistic picture the game draws 25 pictures/);
  assert.match(others[1]!, /^In the simple picture the game draws 30 pictures a second evenly at 703 × 1333/);
  assert.match(summarize({ chosen: "slow" })[0]!, /too slow for the realistic picture/);
  assert.match(summarize({ simpleOnly: true, even: simpleEven })[0]!, /only the simple picture/);
  assert.match(summarize({ chosen: "simple", realisticFailed: true })[1]!, /realistic picture couldn’t start/);
});

test("whether the browser keeps the shaders is concluded from two runs of the same version", () => {
  const conclude = (first: Programs, again: Programs, last?: EarlierRun): string => judgeShaders({ first, again, last }).line;
  assert.match(conclude(cold, warm), /2 of the 2 .* anew, which took 22\.0 s.* expected if it never opened this version.*close the browser/i);
  assert.match(conclude(stored, warm, earlier), /still had the shaders.*If it was fully closed since the last visit, it keeps them/);
  assert.match(conclude({ ...stored, sea: 13_000 }, warm, earlier), /1 of the 2 .*13\.0 s, although it had them in the last run.*doesn’t keep those/);
  assert.match(conclude(stored, stored), /^No shader program took over a second.*aren’t what makes opening slow.*close the browser/);
});

test("slow programs right after are only called built again against the time of a known build", () => {
  const slowRead: Programs = { sea: 1150 }, slowReadAgain: Programs = { sea: 1100 };
  assert.match(judgeShaders({ first: slowRead, again: slowReadAgain }).line, /can’t be told/);
  // An earlier run that never saw a build knows no better.
  assert.match(judgeShaders({ first: slowRead, again: slowReadAgain, last: { ...earlier, longest: slowRead, built: {} } }).line, /can’t be told/);
  assert.doesNotMatch(judgeShaders({ first: slowRead, again: slowReadAgain, last: { ...earlier, longest: { sea: 4000 }, built: { sea: 4000 } } }).line, /while it is open/);
  assert.match(judgeShaders({ first: cold, again: { ...cold, light: 30 }, last: earlier }).line, /2 of the 2 .*1 of them once more right after.*while it is open/);
  assert.match(judgeShaders({ first: cold, again: cold, fresh: cold }).line, /while it is open/);
});

test("programs that this page's other runs may have pushed out aren't held against the browser until they were built again", () => {
  const afterLong: EarlierRun = { ...earlier, pushed: ["sea", "light", "small"] };
  assert.match(judgeShaders({ first: cold, again: warm, last: afterLong }).line, /may have pushed them out/);
  // The next run still found one, so only the other was built again.
  const next = judgeShaders({ first: { ...stored, sea: 13_000 }, again: warm, last: afterLong });
  assert.match(next.line, /may have pushed them out/);
  assert.deepEqual(next.pushed, ["light", "small"]);
  const lightGone = judgeShaders({ first: { ...stored, light: 9_000 }, again: warm, last: { ...earlier, pushed: next.pushed } });
  assert.match(lightGone.line, /may have pushed them out/);
  assert.match(judgeShaders({ first: { ...stored, light: 9_000 }, again: warm, last: { ...earlier, pushed: lightGone.pushed } }).line, /doesn’t keep those/);
});
