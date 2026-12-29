/** When what happened in one of the page's animation callbacks, in milliseconds of its clock. */
export interface Frame {
  /** The refresh the browser called for, from which the game takes its time. */
  callbackMs: number;
  startMs: number;
  /** The next four are missing where the game drew nothing. */
  pictureMs?: number;
  encodeMs?: number;
  submitMs?: number;
  /** When the page heard that the graphics chip had finished the picture. */
  doneMs?: number;
  endMs: number;
}
export type Picture = Required<Frame>;

export function quantile(values: readonly number[], share: number): number {
  const sorted = [...values].sort((first, second) => first - second);
  const place = share * (sorted.length - 1), below = Math.floor(place);
  const low = sorted[below] ?? NaN;
  return low + (place - below) * ((sorted[below + 1] ?? low) - low);
}
export const median = (values: readonly number[]): number => quantile(values, .5);
export const mean = (values: readonly number[]): number => values.reduce((sum, value) => sum + value, 0) / values.length;
const shareOf = <T>(values: readonly T[], counts: (value: T) => boolean): number => values.filter(counts).length / Math.max(1, values.length);
export const differences = (values: readonly number[]): number[] => values.slice(1).map((value, index) => value - values[index]!);

export const pictures = (frames: readonly Frame[]): Picture[] => frames.filter((frame): frame is Picture => frame.doneMs !== undefined);

/**
 * How long each picture was with the graphics chip at most: from when it was
 * handed over, or the one before was heard of, until the page heard of its end.
 * That news waits for the page's thread, on a slow processor for several
 * pictures, so a fast chip can look slow here.
 */
export const chipMs = (drawn: readonly Picture[]): number[] =>
  drawn.map(({ submitMs, doneMs }, index) => doneMs - Math.max(submitMs, drawn[index - 1]?.doneMs ?? 0));

/**
 * How long the browser stood still each time, without calling the page. The
 * rest is about the time in between.
 */
export interface Evenness {
  stoodMs: number[];
  picturesPerSecond: number;
  /** Between the refreshes that pictures were drawn for. */
  stepsMs: number[];
  /** How many pictures stayed for one refresh, for two and so on. */
  refreshes: number[];
  /** The share of pictures that came half a refresh or more after they were wanted. */
  late: number;
  /** What held those up: the page's own work, the graphics, or something else that made the browser call late. */
  lateBy: { page: number; chip: number; browser: number };
  /** The median of the page's work per picture. */
  pageMs: number;
  /** The share of the screen's refreshes that the browser didn't call the page for. */
  uncalled: number;
  /** The share of callbacks without a picture because it hadn't heard of the end of any of three. */
  held: number;
  /**
   * By how much the time that passed on the screen from one picture to the next
   * differed from the time that passed in it. The browser doesn't tell when it
   * shows a picture. This takes the first refresh after the chip finished it.
   */
  offMs: number[];
  /** The share of pictures replaced before a refresh could show them. */
  unseen: number;
}

/** Where the browser didn't call an idle page for much longer than a picture usually stays, it stood still. */
function stretches(frames: readonly Frame[]): { parts: Frame[][]; stoodMs: number[] } {
  const usualMs = median(differences(pictures(frames).map(({ callbackMs }) => callbackMs)));
  const parts: Frame[][] = [[]], stoodMs: number[] = [];
  frames.forEach((frame, index) => {
    const idleMs = index ? frame.startMs - frames[index - 1]!.endMs : 0;
    if (idleMs > Math.max(250, 5 * usualMs)) {
      stoodMs.push(idleMs);
      parts.push([]);
    }
    parts.at(-1)!.push(frame);
  });
  return { parts, stoodMs };
}

export function evenness(frames: readonly Frame[], refreshMs: number, wantedPerSecond: number): Evenness {
  const wantedMs = Math.max(refreshMs, 1000 / wantedPerSecond), { parts, stoodMs } = stretches(frames);
  const steps: number[] = [], refreshes: number[] = [], offMs: number[] = [], onScreen: number[] = [], lateBy = { page: 0, chip: 0, browser: 0 };
  let late = 0, heldCalls = 0, calls = 0, passed = 0;
  parts.forEach((part, place) => {
    const drawn = pictures(part), callbacks = drawn.map(({ callbackMs }) => callbackMs), stepsMs = differences(callbacks);
    // What was under way when the browser stood still tells nothing about the chip.
    const nextMs = parts[place + 1]?.[0]?.startMs ?? Infinity, heard = drawn.filter(({ doneMs }) => doneMs < nextMs), chip = chipMs(heard);
    // The game draws nothing while it hasn't heard of the end of any of three.
    const held = ({ startMs, submitMs }: Frame): boolean => submitMs === undefined
      && drawn.filter(picture => picture.submitMs < startMs && picture.doneMs > startMs).length >= 3;
    stepsMs.forEach((stepMs, index) => {
      const stayed = Math.max(1, Math.round(stepMs / refreshMs));
      refreshes[stayed - 1] = (refreshes[stayed - 1] ?? 0) + 1;
      if (stepMs < wantedMs + refreshMs / 2) return;
      late += 1;
      const between = part.filter(({ callbackMs }) => callbackMs >= callbacks[index]! && callbackMs < callbacks[index + 1]!);
      if (between.some(({ callbackMs, startMs, endMs }) => endMs - callbackMs > wantedMs && endMs - startMs > wantedMs / 2)) lateBy.page += 1;
      // Up to three pictures are under way, so the slow one may be two back.
      else if (between.some(held) || Math.max(...chip.slice(Math.max(0, index - 2), index + 1)) > wantedMs) lateBy.chip += 1;
      else lateBy.browser += 1;
    });
    const shown: number[] = [];
    for (const { callbackMs, doneMs } of heard) {
      shown.push(Math.max(callbackMs + Math.ceil((doneMs - callbackMs) / refreshMs) * refreshMs, shown.at(-1) ?? 0));
    }
    const shownFor = differences(shown), called = differences(part.map(({ callbackMs }) => callbackMs));
    steps.push(...stepsMs);
    onScreen.push(...shownFor);
    offMs.push(...shownFor.map((ms, index) => ms - stepsMs[index]!));
    heldCalls += part.filter(held).length;
    calls += called.length;
    passed += called.reduce((sum, ms) => sum + Math.max(1, Math.round(ms / refreshMs)), 0);
  });
  return {
    stoodMs,
    picturesPerSecond: 1000 / mean(steps),
    stepsMs: steps,
    refreshes: Array.from(refreshes, count => count ?? 0),
    late: late / Math.max(1, steps.length),
    lateBy,
    pageMs: median(pictures(frames).map(({ startMs, endMs }) => endMs - startMs)),
    uncalled: 1 - calls / Math.max(1, passed),
    held: heldCalls / Math.max(1, frames.length),
    offMs,
    unseen: shareOf(onScreen, ms => ms < refreshMs / 2),
  };
}

/** The smallest step between any of `values`, which shows how far a clock rounds. */
export function clockStep(values: readonly number[]): number {
  return Math.min(...differences([...values].sort((first, second) => first - second)).filter(step => step > 1e-6));
}
