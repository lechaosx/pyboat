import { chipMs, differences, evenness, mean, median, pictures, quantile, type Evenness, type Frame, type Picture } from "./frames.ts";
import type { ShaderTime } from "./shaders.ts";

type Line = string | false | undefined;

/** The full report as text, readable while the benchmark still runs. */
export class Report {
  #parts: { title: string; lines: string[] }[] = [];
  readonly #changed: () => void;
  /** `changed` runs whenever there is more to keep. */
  constructor(changed: () => void) { this.#changed = changed; }
  section(title: string, ...lines: Line[]): void {
    this.#parts.push({ title, lines: [] });
    this.more(...lines);
  }
  /** Adds to the latest section. */
  more(...lines: Line[]): void {
    this.#parts.at(-1)!.lines.push(...lines.filter((line): line is string => Boolean(line)));
    this.#changed();
  }
  /** Puts a section before all others. */
  first(title: string, lines: string[]): void {
    this.#parts.unshift({ title, lines });
  }
  toString(): string {
    return this.#parts.map(({ title, lines }) => [`## ${title}`, ...lines].join("\n")).join("\n\n");
  }
}

export const ms = (value: number): string => Number.isFinite(value) ? `${value.toFixed(value < 100 ? 1 : 0)} ms` : "not told";
const percent = (share: number): string => `${Math.round(share * 100)}%`;
const spread = (values: readonly number[]): string => `median ${ms(median(values))}, 95% within ${ms(quantile(values, .95))}, worst ${ms(Math.max(...values))}`;

/** What the page's thread did for a picture, up to the engine's calls that part it. */
const PARTS: [name: string, from: keyof Picture, to: keyof Picture][] = [
  ["physics and boats", "startMs", "pictureMs"],
  ["preparing the scene", "pictureMs", "encodeMs"],
  ["encoding for the graphics chip", "encodeMs", "submitMs"],
  ["the rest", "submitMs", "endMs"],
];
const pageWork = (drawn: readonly Picture[]): string[] => [
  `page's work per picture: ${spread(drawn.map(({ startMs, endMs }) => endMs - startMs))}`,
  ...PARTS.map(([name, from, to]) => `  ${name}: ${spread(drawn.map(picture => picture[to] - picture[from]))}`),
];

export function describeEvenness(report: Report, frames: readonly Frame[], refreshMs: number, wantedPerSecond: number): Evenness {
  const even = evenness(frames, refreshMs, wantedPerSecond), drawn = pictures(frames);
  const { stepsMs, refreshes, lateBy, offMs } = even;
  const total = (numbers: number[]): number => numbers.reduce((sum, number) => sum + number, 0);
  const stayed = [...refreshes.slice(0, 5).map((number, index) => [String(index + 1), number] as const), ["more", total(refreshes.slice(5))] as const];
  report.more(
    even.stoodMs.length > 0 && `the browser stood still and didn't call the page for ${even.stoodMs.map(ms).join(", ")}; that stays out of what follows, up to the graphics per picture`,
    `pictures a second: ${even.picturesPerSecond.toFixed(1)}, wanted ${Number.isFinite(wantedPerSecond) ? wantedPerSecond : "every refresh"}, on a screen with ${(1000 / refreshMs).toFixed(0)} refreshes`,
    `from one picture to the next: ${spread(stepsMs)}, quickest 5% under ${ms(quantile(stepsMs, .05))}`,
    `refreshes that a picture stayed: ${stayed.filter(([, number]) => number).map(([name, number]) => `${name} for ${percent(number / total(refreshes))}`).join(", ")}`,
    `late pictures: ${percent(even.late)}; held up by the page's work ${lateBy.page}, by the graphics ${lateBy.chip}, by a browser that called late ${lateBy.browser}`,
    `refreshes the browser didn't call the page for: ${percent(even.uncalled)}; callbacks without a picture because the page hadn't heard of the end of three: ${percent(even.held)}`,
    `between hearing of finished pictures: ${spread(differences(drawn.map(({ doneMs }) => doneMs)))}`,
    `from the callback until the page heard that the chip had finished: ${spread(drawn.map(({ callbackMs, doneMs }) => doneMs - callbackMs))}`,
    `a picture's time against the time it was shown (estimated): off by ${ms(Math.sqrt(total(offMs.map(off => off * off)) / offMs.length))} on average (root mean square), worst ${ms(Math.max(...offMs.map(Math.abs)))}, over half a refresh for ${percent(offMs.filter(off => Math.abs(off) > refreshMs / 2).length / offMs.length)}; never shown ${percent(even.unseen)}`,
    `graphics per picture at most, with the browser's own work for the chip and the wait for the page's thread: ${spread(chipMs(drawn))} (a chip with time to spare slows its clock)`,
    ...pageWork(drawn),
  );
  return even;
}

/** A picture drawn flat out: how long each took with everything, the page's part of that, and the passes' sum where they were timed. */
export interface FlatOutTimes { msPerPicture: number; pageMs: number; passesMs?: number | undefined }
/** Where the page took as long as the pictures did, they tell nothing about the chip but that it needs no longer. */
export const heldByPage = ({ msPerPicture, pageMs }: FlatOutTimes): boolean => pageMs > .8 * msPerPicture;
/** How long the graphics chip needs for a picture at most. Chips that work in tiles do parts of passes at once, so the sum can be too much. */
export const chipMostMs = ({ msPerPicture, passesMs = Infinity }: FlatOutTimes): number => Math.min(msPerPicture, passesMs);
/** Whether the graphics are fast enough for a preset, where that can be told. */
function verdict(times: FlatOutTimes, wantedMs: number): "fast" | "slow" | undefined {
  const enoughMs = .85 * wantedMs;
  if (chipMostMs(times) < enoughMs) return "fast";
  return times.passesMs === undefined && (heldByPage(times) || times.pageMs > enoughMs) ? undefined : "slow";
}
/**
 * The same for several, the cheapest first. A cheaper one is fast enough where a
 * dearer one is, and a dearer one too slow where a cheaper one is.
 */
function verdicts(presets: Record<string, FlatOutTimes>, wantedMs: number): Record<string, "fast" | "slow" | "contradicting" | undefined> {
  const names = Object.keys(presets), alone = names.map(name => verdict(presets[name]!, wantedMs)), fastest = alone.lastIndexOf("fast"), slowest = alone.indexOf("slow", fastest + 1);
  return Object.fromEntries(names.map((name, index) => [name, index <= fastest ? alone[index] === "slow" ? "contradicting" : "fast" : slowest >= 0 && index >= slowest ? "slow" : undefined]));
}
/** Those that came out too slow though a dearer one is fast enough. */
export const contradicting = (presets: Record<string, FlatOutTimes>, wantedMs: number): string[] =>
  Object.entries(verdicts(presets, wantedMs)).filter(([, verdict]) => verdict === "contradicting").map(([name]) => name);

/** What the benchmark found out, for the sentences a player reads first. */
export interface Findings {
  hidden?: boolean;
  device?: { usual: boolean; compatible: boolean; webGpu: boolean; webTransport: boolean };
  /** Whether the browser can draw only the simple picture. Everything is about that one then, and otherwise about the realistic one. */
  simpleOnly?: boolean;
  /** Why the game itself would draw the simple picture: the player's settings, or a phone that it finds slow. */
  chosen?: "simple" | "slow" | undefined;
  realisticFailed?: boolean;
  /** The simple picture beside the realistic one. */
  simple?: Pick<Findings, "even" | "drawn" | "opening">;
  wantedMs?: number;
  even?: Evenness;
  /** The scene's size that evenness was measured at, and whether the game chose it by itself and stayed with it. */
  drawn?: { size: string; automatic: boolean; settled: boolean };
  /** What the graphics chip was busy for with a picture's passes while sailing, where it has a clock, and the size of those pictures. */
  passes?: { ms: number; size: string } | undefined;
  /** Each preset, the cheapest first, and the simple picture, with the size it was drawn at. */
  presets?: Record<string, FlatOutTimes & { size: string }>;
  /** `pageMs`, `downloadMs` and `engineMs` are how long each took. `downloadBytes` are those that came over the network. */
  opening?: { firstMs: number; againMs?: number; seaMs: number; pageMs: number; downloadMs: number; downloadBytes?: number | undefined; engineMs: number; shaders: ShaderTime; callbacksMs: number; handedMs: number };
  /** What `keeping` says. */
  shaders?: string;
  heat?: { firstMs: number; lastMs: number };
  connection?: { roundTripMs: number; unevenMs: number } | undefined;
}
const PRESETS: Record<string, string> = { low: "Performance", medium: "Balanced", high: "Quality", simple: "the simple picture" };
const megabytesAtRate = (bytes: number, ms: number): string => `${(bytes / 1e6).toFixed(1)} MB at ${(bytes * 8 / 1000 / ms).toFixed(1)} Mbit/s`;
const seconds = (value: number): string => `${(value / 1000).toFixed(value < 9950 ? 1 : 0)} s`;
const list = (names: readonly string[]): string => names.join(", ").replace(/, ([^,]*)$/, " and $1");

/** What is known of the graphics chip while the judged pictures were drawn. */
interface Chip { speed: "slow" | "fast" | undefined; needs: string; unsure: string }
const pixels = (size: string): number => size.split(" × ").reduce((product, side) => product * Number(side), 1);
/**
 * A picture's cost for the chip lies between one that doesn't depend on its
 * pixels and one that grows with them, so passes timed at another size give bounds.
 */
function judgeChip(passes: { ms: number; size: string }, size: string, wantedMs: number): Chip {
  const ratio = pixels(size) / pixels(passes.size);
  const [leastMs, mostMs] = [passes.ms * Math.min(1, ratio), passes.ms * Math.max(1, ratio)], [least, most] = [Math.round(leastMs), Math.round(mostMs)];
  return {
    speed: leastMs > wantedMs ? "slow" : mostMs < .8 * wantedMs ? "fast" : undefined,
    needs: least === most ? `${most} ms` : `${least} to ${most} ms`,
    unsure: ` The chip was busy for ${Math.round(passes.ms)} ms with a picture${least === most ? ", but one with time to spare slows its clock" : ` at another resolution, ${passes.size}`}, which doesn’t tell them apart.`,
  };
}

/** What holds late pictures up, as far as the page can know. */
function cause({ late, stepsMs, lateBy, pageMs, held }: Evenness, wantedMs: number, chip: Chip | undefined): string {
  const work = `needs ${Math.round(pageMs)} ms for a typical picture`, budget = `${Math.round(wantedMs)} ms`;
  const either = "the graphics: the chip, or the browser’s own work for it.", browser = `the browser’s own work for the graphics chip, which itself needs only ${chip?.needs}`;
  if (pageMs > wantedMs) {
    if (chip?.speed === "slow") return `Both the processor and the graphics chip are too slow for more: the processor ${work}, the chip ${chip.needs}, and there are ${budget}.`;
    // Work that fills the time between pictures explains it, up to the wait for the next refresh.
    if (pageMs < .6 * median(stepsMs) && held > .5) {
      return `The processor ${work}, and there are ${budget}. But the longer wait is for ${chip?.speed ? `${browser}.` : either}`;
    }
    return `They wait for the processor, which ${work}, and there are ${budget}. ${chip?.speed ? `The graphics chip needs only ${chip.needs}.` : "Whether the graphics would keep up can’t be told behind it."}`;
  }
  const many = Math.max(1, late * stepsMs.length / 4), byPage = lateBy.page > many, byChip = lateBy.chip > many;
  if (byPage && byChip) return "Some wait for the processor and others for the graphics.";
  if (byPage) return `They wait for the processor, which ${work} but now and then more than the ${budget} there are.`;
  if (!byChip) return "Neither the processor nor the graphics seem to be the reason. The browser asked for those pictures too late, and doesn’t say why.";
  if (!chip) return `They wait for ${either} The long run can tell them apart where the browser has a clock for that.`;
  if (!chip.speed) return `They wait for ${either}${chip.unsure}`;
  return chip.speed === "slow" ? `They wait for the graphics chip, which needs ${chip.needs} for a picture.` : `They wait for ${browser} for a picture.`;
}

function describePace(game: string, { even, drawn, wantedMs = 1000 / 60, passes }: Findings & { even: Evenness }): string {
  const { stepsMs, late, stoodMs } = even, usualMs = stepsMs.filter(ms => ms <= Math.max(250, 4 * median(stepsMs))), froze = usualMs.length < stepsMs.length;
  const stood = stoodMs.length ? ` The browser stood still ${stoodMs.length === 1 ? "once" : `${stoodMs.length} times`}, for ${seconds(stoodMs.reduce((sum, ms) => sum + ms, 0))}${stoodMs.length === 1 ? "" : " in all"}: it didn’t call the page, and doesn’t say why.` : "";
  const aside = `${froze ? ` The longest wait for a picture was ${seconds(Math.max(...stepsMs))}.` : ""}${stood}`;
  if (usualMs.length < 10) return `${game} drew too few pictures to tell how fast it is. Run this again.${aside}`;
  const size = !drawn ? "" : !drawn.automatic ? ` at ${drawn.size}` : drawn.settled ? ` at ${drawn.size}, the resolution it chose by itself` : ` at ${drawn.size}, still looking for the right resolution`;
  // The mean would mix a freeze into the usual pace.
  const start = `${game} ${froze || stood ? "usually " : ""}draws ${Math.round(1000 / mean(usualMs))} pictures a second`;
  if (late < .03) return `${start}${froze || stood ? "" : " evenly"}${size}.${aside}`;
  const shortMs = quantile(usualMs, .1), longMs = quantile(usualMs, .9);
  const pace = late < .15 ? `${percent(late)} of them come late.` : longMs - shortMs < 8 ? `That is even, but ${Math.round(1000 / wantedMs)} are wanted.`
    : `That is uneven: some stay for ${Math.round(shortMs)} ms and others for ${Math.round(longMs)}.`;
  return `${start}${size}. ${pace} ${cause(even, wantedMs, passes && drawn && judgeChip(passes, drawn.size, wantedMs))}${aside}`;
}

function describePresets(presets: Record<string, FlatOutTimes>, wantedMs: number, size: string): string {
  const found = Object.entries(verdicts(presets, wantedMs)), having = (wanted: (typeof found)[0][1]): string[] => found.filter(([, verdict]) => verdict === wanted).map(([name]) => PRESETS[name] ?? name);
  const fast = having("fast"), slow = having("slow");
  const timed = Object.values(presets).every(({ passesMs }) => passesMs !== undefined);
  const parts = [
    fast.length && `fast enough for ${list(fast)}`,
    slow.length && `too slow for ${list(slow)}`,
  ].filter(Boolean);
  const untold = (names: string[], why: string): string | false => names.length > 0 && `Whether the graphics chip is fast enough for ${list(names)} can’t be told, because ${why}.`;
  return [
    parts.length && `For ${Math.round(1000 / wantedMs)} pictures a second at ${size}, ${timed ? "the graphics chip is" : "the graphics are"} ${parts.join(" and ")}.`,
    untold(having(undefined), "the processor takes longer"),
    untold(having("contradicting"), "the times contradict each other"),
  ].filter(Boolean).join(" ");
}

/** What took the time, the longest first. */
function describeOpening(title: string, { firstMs, againMs, seaMs, pageMs, downloadMs, downloadBytes, engineMs, shaders, callbacksMs, handedMs }: NonNullable<Findings["opening"]>): string {
  const { aloneMs, besidePageMs, pageMs: workMs } = shaders;
  const parts: [ms: number, what: string][] = [
    [pageMs, "for loading the page"],
    [downloadMs, `for the download${downloadBytes ? ` (${megabytesAtRate(downloadBytes, downloadMs)})` : ""}`],
    [engineMs, "for starting the engine"],
    [aloneMs, "for nothing but shaders"],
    [workMs + callbacksMs, `for the page’s own work, such as the world’s map${besidePageMs < 200 ? "" : ` (for ${seconds(besidePageMs)} of that the browser may have built shaders as well)`}`],
    [firstMs - handedMs, "for the first picture to come, once handed to the browser"],
  ];
  const otherMs = firstMs - parts.reduce((sum, [ms]) => sum + ms, 0);
  if (otherMs > 500) parts.push([otherMs, "for the rest, such as waiting for the server"]);
  const named = parts.filter(([ms]) => ms >= 200).sort(([one], [other]) => other - one).map(([ms, what]) => `${seconds(ms)} ${what}`);
  return `${title} took ${seconds(firstMs)}${named.length ? `: ${named.join(", ")}` : ""}. “Drawing the sea” was ${seconds(seaMs)} of it.${againMs === undefined ? "" : ` Right after, it took ${seconds(againMs)}.`}`;
}

export function summarize(findings: Findings): string[] {
  const { hidden, device, simpleOnly, chosen, realisticFailed, simple: simplePicture, wantedMs = 1000 / 60, even, presets, opening, shaders, heat, connection } = findings;
  const lines: string[] = [];
  if (hidden) lines.push("The page was in the background, or the screen off, for a while, so don’t trust the numbers. Run it again and leave it in front.");
  if (device && !device.usual && !device.compatible) lines.push(device.webGpu ? "This browser gives the game no graphics chip, so it can’t run here." : "This browser has no WebGPU, so the game can’t run here.");
  if (simpleOnly) lines.push("This browser can draw only the simple picture, so nothing else was measured.");
  if (device && !device.webTransport) lines.push("This browser has no WebTransport, so it can’t join a match.");
  if (chosen) lines.push(`${chosen === "simple" ? "The settings say Simple, so the game draws the simple picture here." : "The game finds this phone too slow for the realistic picture, so it draws the simple one unless the settings say otherwise."} This page tries the realistic one all the same.`);
  if (realisticFailed) lines.push("The realistic picture couldn’t start here. The report says what failed.");
  const both = Boolean(chosen || simplePicture);
  if (even) lines.push(describePace(both ? "In the realistic picture the game" : "The game", { ...findings, even }));
  if (simplePicture?.even) lines.push(describePace("In the simple picture the game", { wantedMs, ...simplePicture, even: simplePicture.even }));
  // The simple picture is drawn at a size of its own.
  const { simple, ...full } = presets ?? {}, [preset] = Object.values(full);
  if (preset) lines.push(describePresets(full, wantedMs, `${preset.size}, which Automatic resolution doesn’t keep to`));
  if (simple) lines.push(describePresets({ simple }, wantedMs, simple.size));
  if (opening && Number.isFinite(opening.firstMs)) lines.push(describeOpening(`Opening the game${both ? " in the realistic picture" : ""}`, opening));
  if (simplePicture?.opening && Number.isFinite(simplePicture.opening.firstMs)) lines.push(describeOpening(`Opening it in the simple picture${opening ? " before that" : ""}`, simplePicture.opening));
  if (shaders) lines.push(shaders);
  if (heat) lines.push(heat.lastMs > 1.15 * heat.firstMs ? `After some minutes of sailing, a picture took ${percent(heat.lastMs / heat.firstMs - 1)} longer. The device got hot, or was busy with something else.` : "The device stayed as fast after some minutes of sailing.");
  if (connection) {
    const { roundTripMs, unevenMs } = connection;
    lines.push(`${Number.isFinite(roundTripMs) ? `The server answers in ${Math.round(roundTripMs)} ms. ` : ""}What it sends arrives ${unevenMs > 30 ? "unevenly" : "evenly"}.`);
  }
  return lines;
}
