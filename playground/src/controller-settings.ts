export type Shape = "Dinghy" | "Brig";

export const axes = {
  drive: ["Sail drive", {
    AngleCanvas: "Angle then canvas", Simple: "Simple · centerline", ForceTrim: "Force trim",
    Feather: "Feather at neutral", Release: "Release at neutral", WindRelease: "Wind-relative release",
    ShedDrive: "Release or sheet in", Shared: "Shared canvas",
  }],
  helm: ["Helm", { Direct: "Direct", LoadAware: "Load-aware", FlowRelative: "Flow-relative" }],
  cap: ["Canvas cap", { None: "None", Strict: "Strict", Tapered: "Tapered" }],
  side: ["Sail side", {
    Original: "Original trim", HoldBacking: "Hold near headwind", RetainBacking: "Remember while backing",
    Directional: "Maximize requested force or turn", Penalized: "Penalize incidental force",
  }],
  switching: ["Switching", {
    None: "No preference", Physical: "Favor actual side", Remembered: "Favor selected side",
    Travel: "Travel cost from actual position", MemoryCost: "Cost from selected side",
  }],
  horizon: ["Cost horizon", { "1": "1 second", "4": "4 seconds", "16": "16 seconds" }],
  gate: ["Turn assist", {
    Off: "Off", Zero: "Zero drive only", Naive: "Blend across mixed inputs",
    Quadrant: "Side quadrants", Always: "Always with turn",
  }],
  assist: ["Turn strategy", {
    Blend: "Blend trim and canvas", Transfer: "Transfer drive between yards",
    Bounded: "Bounded drive change", TurnTrim: "Turn trim at zero drive",
  }],
} as const;
// The steering a boat starts with. The game has no brig.
export const defaultPreset: Record<Shape, string> = { Dinghy: "simple", Brig: "angle-canvas" };
export type Axis = keyof typeof axes;
export const fields = Object.keys(axes) as Axis[];
export type Settings = Record<Axis, string>;

const base: Settings = {
  drive: "AngleCanvas", helm: "Direct", cap: "None", side: "Original",
  switching: "None", horizon: "4", gate: "Off", assist: "Blend",
};

function preset(label: string, description: string, settings: Partial<Settings> = {}) {
  return { label, description, settings: { ...base, ...settings } };
}

const priority = preset("Turn-priority", "Use the sails to help turn when turn intent exceeds drive.", { gate: "Quadrant" });

export const presets: Record<Shape, Record<string, ReturnType<typeof preset>>> = {
  Dinghy: {
    simple: preset("In the game today", "Hold the boom on the centerline at neutral. Turn intent directly sets rudder angle.", { drive: "Simple" }),
    "angle-canvas": preset("Angle then canvas", "Change sail angle first and gather cloth when angle alone cannot give the requested drive."),
    strict: preset("Strict canvas cap", "Gather enough cloth to move or hold the loaded boom.", { cap: "Strict" }),
    tapered: preset("Tapered canvas cap", "Gather progressively as the sailor pushes harder against the loaded boom.", { cap: "Tapered" }),
    "strict-hold-side": preset("Strict cap + hold side", "Prefer the current boom side when backing close to headwind.", { cap: "Strict", side: "HoldBacking" }),
    "strict-retained-side": preset("Strict cap + retained side", "Keep the chosen side while backing until only the other side can drive astern.", { cap: "Strict", side: "RetainBacking" }),
    force: preset("Force trim", "Choose a reachable trim for the requested forward or reverse force.", { drive: "ForceTrim" }),
    feather: preset("Feather at neutral", "Actively hold the closest wind-aligned trim at neutral.", { drive: "Feather" }),
    release: preset("Release at neutral", "Interpolate from the free boom angle within the rig limits.", { drive: "Release" }),
    wind: preset("Wind-relative release", "Interpolate from the wind direction before applying the rig limits.", { drive: "WindRelease" }),
    sheet: preset("Release or sheet in", "Pull the boom in at neutral when doing so reduces unwanted load.", { drive: "ShedDrive" }),
    priority,
  },
  Brig: {
    "angle-canvas": preset("Direct helm", "Trim each sail independently for drive. The rudder handles turning."),
    shared: preset("Shared canvas", "Set one exposed fraction for the whole rig.", { drive: "Shared" }),
    transfer: preset("Drive-preserving assist", "Shift drive between the square sails to turn while preserving modeled drive.", { gate: "Always", assist: "Transfer" }),
    "turn-only": preset("Turn-only assist", "At zero drive, use the square sails to turn with the rudder.", { gate: "Zero", assist: "TurnTrim" }),
    priority,
  },
};

export function serialize(shape: Shape, settings: Settings): string {
  return [shape, settings.drive, settings.helm, settings.cap, settings.side, settings.switching,
    settings.gate, settings.assist, settings.horizon].join("/");
}

export function presetFor(shape: Shape, settings: Settings): string {
  return Object.entries(presets[shape]).find(([, p]) => fields.every(key => p.settings[key] === settings[key]))?.[0] ?? "custom";
}

// A preset's name, or the custom settings themselves.
export function sailorId(shape: Shape, settings: Settings): string {
  const id = presetFor(shape, settings);
  return id === "custom" ? fields.map(field => settings[field]).join(".") : id;
}

export function sailorSettings(shape: Shape, id: string): Settings | undefined {
  const values = id.split(".");
  if (values.length !== fields.length) return presets[shape][id]?.settings;
  return fields.every((field, index) => values[index]! in axes[field][1])
    ? Object.fromEntries(fields.map((field, index) => [field, values[index]])) as Settings
    : undefined;
}

export function changeAxis(settings: Settings, field: Axis, value: string): Settings {
  const next = { ...settings, [field]: value };
  if (!["Directional", "Penalized"].includes(next.side)) next.switching = "None";
  if (next.gate === "Off" || (field === "gate" && value !== "Zero" && next.assist === "TurnTrim")) next.assist = "Blend";
  if (!["Travel", "MemoryCost"].includes(next.switching)) next.horizon = base.horizon;
  return next;
}

export function describe(shape: Shape, settings: Settings): string {
  const named = presets[shape][presetFor(shape, settings)];
  if (named) return named.description;
  const notes = [];
  if (settings.switching === "Travel" || settings.switching === "MemoryCost") notes.push("A longer horizon gives more weight to sustained force and less to travel time.");
  if (settings.assist === "Bounded") notes.push("Try five trims within a drive change of up to 5% of full drive, scaled by assistance.");
  if (settings.side === "Penalized") notes.push("Penalize sideways force while driving and fore–aft force while turning.");
  if (settings.gate === "Quadrant") notes.push(priority.description);
  return notes.join(" ") || "Custom settings. Change an axis or restore a preset.";
}

export function fillPreset(select: HTMLSelectElement, shape: Shape, settings: Settings) {
  const custom = new Option("Custom", "custom");
  custom.disabled = true;
  select.replaceChildren(...Object.entries(presets[shape]).map(([id, p]) => new Option(p.label, id)), custom);
  select.value = presetFor(shape, settings);
}

export function fillAxis(select: HTMLSelectElement, field: Axis, settings: Settings,
  invalid: (next: Settings) => string | undefined) {
  const options = Object.entries(axes[field][1]).map(([key, text]) => {
    const option = new Option(text, key);
    const candidate = changeAxis(settings, field, key);
    const reason = candidate[field] !== key ? "Enable the prerequisite setting first." : invalid(candidate);
    option.disabled = Boolean(reason);
    if (reason) option.title = reason;
    return option;
  });
  select.replaceChildren(...options);
  select.value = settings[field];
  const inactive = field === "assist" && settings.gate === "Off"
    || field === "horizon" && !["Travel", "MemoryCost"].includes(settings.switching);
  select.disabled = inactive || options.every(option => option.disabled || option.selected);
  select.title = select.disabled ? {
    switching: "Choose a side score to compare switching preferences.",
    horizon: "Choose a cost-based switching preference.",
    assist: "Enable turn assistance to choose a strategy.",
    cap: "Canvas caps require an adjustable dinghy boom.",
    gate: "Choose independent sail trim to use turn assistance.",
  }[field as string] ?? "Unavailable with this configuration." : "";
}
