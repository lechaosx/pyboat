import type { Build } from "./probes";

export interface Span { startMs: number; endMs: number }
const lengthOf = (spans: readonly Span[]): number => spans.reduce((sum, { startMs, endMs }) => sum + endMs - startMs, 0);
function union(spans: readonly Span[]): Span[] {
  const joined: Span[] = [];
  for (const { startMs, endMs } of [...spans].sort((one, other) => one.startMs - other.startMs)) {
    const last = joined.at(-1);
    if (last && startMs <= last.endMs) last.endMs = Math.max(last.endMs, endMs);
    else joined.push({ startMs, endMs });
  }
  return joined;
}
const overlapMs = (one: readonly Span[], other: readonly Span[]): number => lengthOf(union(one)) + lengthOf(union(other)) - lengthOf(union([...one, ...other]));
const finished = (builds: readonly Build[]): (Build & Span)[] => builds.filter((build): build is Build & Span => build.endMs !== undefined);

export interface ShaderTime {
  /** While programs were built and the page's thread was free. */
  aloneMs: number;
  /** While programs were built, or finished and unheard, and the page's thread was busy. */
  besidePageMs: number;
  /** All that kept the page's thread busy. */
  pageMs: number;
}
export function shaderTime(builds: readonly Build[], busy: readonly Span[]): ShaderTime {
  const spans = finished(builds), besidePageMs = overlapMs(spans, busy);
  return { aloneMs: lengthOf(union(spans)) - besidePageMs, besidePageMs, pageMs: lengthOf(union(busy)) };
}

/** How long each program took at least, by a name that no other has. */
export type Programs = Record<string, number>;
export function programs(builds: readonly Build[], busy: readonly Span[]): Programs {
  const times: Programs = {};
  for (const build of finished(builds)) {
    let name = build.name;
    for (let number = 2; name in times; number += 1) name = `${build.name} ${number}`;
    times[name] = lengthOf([build]) - overlapMs([build], busy);
  }
  return times;
}
const longest = (...visits: Programs[]): Programs => {
  const all: Programs = {};
  for (const visit of visits) for (const name in visit) all[name] = Math.max(all[name] ?? 0, visit[name]!);
  return all;
};

type Origin = "built anew" | "kept" | "built anew, and once more right after" | "not clear";
/** Only a program that ever took so long matters to a player, and can be told from one that waited. */
const LONG_MS = 1000;

/** What the page remembers of its last run with the same engine, trials and browser, which build the same programs. */
export interface EarlierRun {
  at: string;
  pictureMs: number;
  /** The longest each program ever took. */
  longest: Programs;
  /** The longest that each took when it was surely built. */
  built: Programs;
  /** Those not built since the page built others, which can push them out of the browser's store. */
  pushed: string[];
}

export interface Shaders {
  longest: Programs;
  built: Programs;
  pushed: string[];
  origin: Record<string, Origin>;
  /** Whether the browser keeps the game's shaders from one visit to the next, as far as the runs can tell. */
  line: string;
}
/**
 * Browsers don't tell which programs they had kept. One that took a small part
 * of the longest it ever did here was kept. One that took long, and right after
 * a small part of that, was built. One that took long both times may only have
 * been read slowly, unless a build is known to take no longer.
 * `fresh` are the times of a visit with programs the browser never saw.
 */
export function judgeShaders({ first, again, last, fresh = {} }: { first: Programs; again: Programs; last?: EarlierRun | undefined; fresh?: Programs }): Shaders {
  const all = longest(first, fresh, last?.longest ?? {}), known = longest(fresh, last?.built ?? {});
  const origin = Object.fromEntries(Object.entries(first).map(([name, ms]): [string, Origin] => {
    const againMs = again[name] ?? NaN;
    if (ms < Math.max(LONG_MS, all[name]!) / 4) return [name, all[name]! < LONG_MS ? "not clear" : "kept"];
    if (againMs < ms / 4) return [name, "built anew"];
    return [name, ms > LONG_MS && Math.min(ms, againMs) > .75 * (known[name] ?? NaN) ? "built anew, and once more right after" : "not clear"];
  }));
  const names = Object.keys(first), isAnew = (name: string): boolean => origin[name]!.startsWith("built anew");
  return {
    longest: all,
    built: longest(known, Object.fromEntries(names.filter(isAnew).map(name => [name, first[name]!]))),
    pushed: (last?.pushed ?? []).filter(name => !(name in origin) || !isAnew(name)),
    origin,
    line: describe(),
  };

  function describe(): string {
    const slow = names.filter(name => all[name]! > LONG_MS), anew = slow.filter(isAnew);
    const close = "close the browser fully, also from the list of recent apps, open this page first and run it again.";
    if (!slow.length) return `No shader program took over a second, so this time they aren’t what makes opening slow. Either the browser had kept them from before, or this device builds them quickly; the long run tells which. If the browser wasn’t closed since the last visit, ${close}`;
    const built = `The browser built ${anew.length} of the ${slow.length} slow shader programs anew, which took ${(anew.reduce((sum, name) => sum + first[name]!, 0) / 1000).toFixed(1)} s`;
    const twice = slow.filter(name => origin[name] === "built anew, and once more right after").length;
    if (twice) return `${built}, and ${twice} of them once more right after. So it doesn’t even keep them while it is open.`;
    if (!anew.length) {
      if (slow.every(name => origin[name] === "kept")) return `The browser still had the shaders, so this time they aren’t what makes opening slow. If it was fully closed since the last visit, it keeps them. If not, ${close}`;
      return `Whether the browser had kept the shaders can’t be told from their times.${slow.every(name => name in known) ? "" : " The long run finds out how long they take to build, and can then tell."}`;
    }
    const then = `To learn whether it keeps them, ${close}`;
    if (!last) return `${built}. That is expected if it never opened this version of the game before. If it did, it may not keep them. ${then}`;
    const dropped = anew.filter(name => !last.pushed.includes(name)).length;
    if (!dropped) return `${built}. Other programs that this page built since, in a long run or for other graphics, may have pushed them out. ${then}`;
    return `${built}, although it had ${dropped === anew.length ? "them" : `${dropped} of them`} in the last run. So it doesn’t keep those, and later visits can be as slow.`;
  }
}
