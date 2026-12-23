import type { Caustics } from "./bed-light.ts";
import { defaultPreset, presets, sailorId, sailorSettings, type Settings, type Shape } from "./controller-settings.ts";
import { mapShaders, type DiagnosticSelection } from "./diagnostics.ts";
import { droneViewHeightLimitsM } from "./drone-camera.ts";
import { maximumProceduralTimeSeconds } from "./world-date.ts";

export const levels = ["low", "medium", "high"] as const;
export type Level = typeof levels[number];
export const causticsLevels: readonly Caustics[] = ["off", "soft", "detailed"];
export type Detail = { waves: Level; material: Level; caustics: Caustics };

export const checks = ["none", "direct", "grids", "coverage"] as const;

/** How the picture is drawn, whatever it shows. */
export type Look = Detail & {
  renderScale: number;
  autoResolution: boolean;
  fps: number;
  diagnostic: DiagnosticSelection;
  check: typeof checks[number];
};

export type BoatStart = { shape: Shape; sailor: Settings; course: number };

export type Scene = Look & {
  seed: string;
  x: number;
  y: number;
  /** Metres of sea the picture's height shows. */
  view: number;
  /** The camera's height above the sea in metres. */
  height: number;
  time: number;
  /** World seconds each second, 0 when paused. */
  clock: number;
  boat?: BoatStart;
};

export type DetailPresets = Record<Level, Detail>;

export function presetOf(detail: Detail, details: DetailPresets): Level | undefined {
  return levels.find((level) => {
    const preset = details[level];
    return preset.waves === detail.waves && preset.material === detail.material && preset.caustics === detail.caustics;
  });
}

const lookNames: Record<Exclude<keyof Look, keyof Detail>, string> = {
  renderScale: "resolution",
  autoResolution: "lower resolution when slow",
  fps: "frame limit",
  diagnostic: "map",
  check: "renderer check",
};
const detailNames: Record<keyof Detail, string> = { waves: "waves", material: "ground", caustics: "caustics" };

export function lookOf(scene: Look): Look {
  const { waves, material, caustics, renderScale, autoResolution, fps, diagnostic, check } = scene;
  return { waves, material, caustics, renderScale, autoResolution, fps, diagnostic, check };
}

/** What two looks differ in, in the words of the controls. */
export function lookDifferences(a: Look, b: Look, details: DetailPresets): string[] {
  const differing = <K extends keyof Look>(names: Record<K, string>) =>
    (Object.keys(names) as K[]).filter((key) => a[key] !== b[key]).map((key) => names[key]);
  const detail = differing(detailNames);
  const presets = detail.length > 0 && presetOf(a, details) && presetOf(b, details);
  return [...(presets ? ["visual detail"] : detail), ...differing(lookNames)];
}

/** The query that opens `scene`. Its graphics names are the game's own. */
export function sceneQuery(scene: Scene, defaults: Scene, details: DetailPresets): string {
  const query = new URLSearchParams({
    seed: scene.seed,
    x: String(round(scene.x, 2)),
    y: String(round(scene.y, 2)),
    view: String(Number(scene.view.toPrecision(5))),
    time: String(round(scene.time, 2)),
  });
  const height = Number(scene.height.toPrecision(5));
  if (height !== Number(defaults.height.toPrecision(5))) query.set("height", String(height));
  const quality = presetOf(scene, details);
  if (quality) query.set("quality", quality);
  else for (const key of ["waves", "material", "caustics"] as const) query.set(key, scene[key]);
  for (const key of ["clock", "renderScale", "fps", "diagnostic", "check"] as const) {
    if (scene[key] !== defaults[key]) query.set(key, String(scene[key]));
  }
  if (scene.autoResolution) query.set("autoResolution", "1");
  if (scene.boat) {
    query.set("boat", scene.boat.shape);
    query.set("sailor", sailorId(scene.boat.shape, scene.boat.sailor));
    query.set("course", String(scene.boat.course));
  }
  return `?${query}`;
}

/**
 * The scene `search` describes; `defaults` fill in what is missing or
 * unreadable, but their boat sails only where `search` names no other place.
 */
export function sceneFromQuery(search: string, defaults: Scene, details: DetailPresets): Scene {
  const query = new URLSearchParams(search);
  const number = (name: string, fallback: number, minimum = -Infinity, maximum = Infinity): number => {
    const value = Number(query.get(name) || NaN);
    return Number.isFinite(value) ? Math.min(maximum, Math.max(minimum, value)) : fallback;
  };
  const choice = <T extends string>(name: string, values: readonly T[], fallback: T): T =>
    values.find((value) => value === query.get(name)) ?? fallback;
  const detail = details[choice("quality", levels, presetOf(defaults, details) ?? "high")];
  const shape = choice<Shape | "">("boat", Object.keys(presets) as Shape[], "");
  const boat = shape
    ? {
      shape,
      sailor: sailorSettings(shape, query.get("sailor") ?? "") ?? presets[shape][defaultPreset[shape]]!.settings,
      course: number("course", 0, -180, 180),
    }
    : ["seed", "x", "y"].some((name) => query.has(name)) ? undefined : defaults.boat;
  return {
    seed: readableSeed(query.get("seed")) ?? defaults.seed,
    x: number("x", defaults.x),
    y: number("y", defaults.y),
    view: number("view", defaults.view, droneViewHeightLimitsM.min, droneViewHeightLimitsM.max),
    height: number("height", defaults.height, 0.1, 1e7),
    time: number("time", defaults.time, 0, maximumProceduralTimeSeconds),
    clock: number("clock", defaults.clock, 0, 100_000),
    waves: choice("waves", levels, detail.waves),
    material: choice("material", levels, detail.material),
    caustics: choice("caustics", causticsLevels, detail.caustics),
    renderScale: number("renderScale", defaults.renderScale, 0.5, 1),
    autoResolution: query.get("autoResolution") === "1",
    fps: number("fps", defaults.fps, 0, 1000),
    diagnostic: choice("diagnostic", Object.keys(mapShaders) as DiagnosticSelection[], defaults.diagnostic),
    check: choice("check", checks, defaults.check),
    ...(boat && { boat }),
  };
}

function readableSeed(seed: string | null): string | undefined {
  if (!seed) return undefined;
  try { BigInt(seed); return seed; } catch { return undefined; }
}

function round(value: number, digits: number): number {
  return Number(value.toFixed(digits));
}
