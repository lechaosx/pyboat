export type Shape = "Dinghy" | "Brig";

export const axes = {
  drive: ["Sail drive", {
    AngleCanvas: "Angle then canvas", Simple: "Simple · centerline", ForceTrim: "Force trim",
    Feather: "Feather at neutral", Release: "Release at neutral", WindRelease: "Wind-relative release",
    ShedDrive: "Release or sheet in", Shared: "Shared canvas",
  }],
  neutral: ["Neutral", { Standard: "Standard", Smooth: "Smooth sheet effort" }],
  cloth: ["Neutral canvas", { Auto: "Follow trim", Gather: "Gather at neutral" }],
  reverse: ["Reverse", { Trim: "Normal trim", Peak: "Peak angle · scale canvas" }],
  path: ["Backing path", { Direct: "Direct", Guarded: "Gather through forward drive" }],
  limit: ["Backing limit", { None: "None", PeakTorque: "Limit by peak boom torque" }],
  sheets: ["Backing sheets", { Eased: "Ease angle near neutral", Direct: "Keep target angle" }],
  helm: ["Helm", { Direct: "Direct", LoadAware: "Load-aware", FlowRelative: "Flow-relative" }],
  cap: ["Canvas cap", { None: "None", Strict: "Strict", Tapered: "Tapered" }],
  side: ["Sail side", {
    Original: "Original trim", NearBacking: "Back before peak drive", HoldBacking: "Hold near headwind", RetainBacking: "Remember while backing",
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
    Bounded: "Bounded drive change", TurnTrim: "Fractional yard trim",
    Quartic: "Quartic · forward turns",
    Forward: "Research · forward only",
    Projected: "Research · 7/8 reverse",
    Astern: "Research · astern",
  }],
} as const;
export type Axis = keyof typeof axes;
export const fields = Object.keys(axes) as Axis[];
export type Settings = Record<Axis, string>;

const base: Settings = {
  drive: "AngleCanvas", neutral: "Standard", reverse: "Trim", cloth: "Auto", path: "Direct", limit: "None", sheets: "Eased",
  helm: "Direct", cap: "None", side: "Original",
  switching: "None", horizon: "4", gate: "Off", assist: "Blend",
};

function preset(label: string, description: string, settings: Partial<Settings> = {}) {
  return { label, description, settings: { ...base, ...settings } };
}

const priority = preset("Turn-priority", "Use the sails to help turn when turn intent exceeds drive.", { gate: "Quadrant" });

const smooth = preset("Smooth neutral", "Ease sheet effort and canvas through zero drive.", { neutral: "Smooth" });
const quartic = preset("Quartic assist", "Brace the main progressively as the fore loses drive. Ease sails that oppose a forward turn.", { gate: "Always", assist: "Quartic" });
const assisted = { ...quartic.settings, neutral: "Smooth" };
const path = { neutral: "Smooth", path: "Guarded", side: "NearBacking", limit: "PeakTorque" };

function research(settings: Partial<Settings>) {
  const common = { ...settings, neutral: "Smooth", path: "Guarded", gate: "Always" };
  return {
    "research-forward": preset("Research · forward only", "Use sail assistance on forward turns. Back with guarded trim alone.", { ...common, assist: "Forward" }),
    "research-projected": preset("Research · 7/8 reverse", "Keep the same forward assistance. On turn-dominant reverse inputs, adjust sail angles within 7/8 of the estimated backing margin.", { ...common, assist: "Projected" }),
    "research-astern": preset("Research · astern", "Keep forward assistance. When reversing through the water, ease sails and reduce cloth that fights the turn. This can slow backing.", { ...common, assist: "Astern" }),
  };
}

export const presets: Record<Shape, Record<string, ReturnType<typeof preset>>> = {
  Dinghy: {
    "angle-canvas": preset("Angle then canvas", "Change sail angle first and gather cloth when angle alone cannot give the requested drive."),
    smooth,
    path: preset("Path-aware reverse", "Brake on the current side when possible. Gather before crossing peak drive.", path),
    peak: preset("Peak backing", "Gather at neutral. Aim for peak backing and set cloth in proportion to reverse input.", { ...path, reverse: "Peak", cloth: "Gather", sheets: "Direct" }),
    strict: preset("Strict canvas cap", "Gather enough cloth to move or hold the loaded boom.", { cap: "Strict" }),
    tapered: preset("Tapered canvas cap", "Gather progressively as the sailor pushes harder against the loaded boom.", { cap: "Tapered" }),
    "strict-hold-side": preset("Strict cap + hold side", "Prefer the current boom side when backing close to headwind.", { cap: "Strict", side: "HoldBacking" }),
    "strict-retained-side": preset("Strict cap + retained side", "Keep the chosen side while backing until only the other side can drive astern.", { cap: "Strict", side: "RetainBacking" }),
    simple: preset("Simple · live game", "Hold the boom on the centerline at neutral. Turn intent directly sets rudder angle.", { drive: "Simple" }),
    force: preset("Force trim", "Choose a reachable trim for the requested forward or reverse force.", { drive: "ForceTrim" }),
    feather: preset("Feather at neutral", "Actively hold the closest wind-aligned trim at neutral.", { drive: "Feather" }),
    release: preset("Release at neutral", "Interpolate from the free boom angle within the rig limits.", { drive: "Release" }),
    wind: preset("Wind-relative release", "Interpolate from the wind direction before applying the rig limits.", { drive: "WindRelease" }),
    sheet: preset("Release or sheet in", "Pull the boom in at neutral when doing so reduces unwanted load.", { drive: "ShedDrive" }),
    priority,
    ...research(path),
  },
  Brig: {
    "angle-canvas": preset("Direct helm", "Trim each sail independently for drive. The rudder handles turning."),
    quartic,
    smooth,
    "smooth-quartic": preset("Smooth neutral + quartic", "Ease sheet effort and canvas through zero drive. Use quartic assist on forward turns.", assisted),
    path: preset("Path-aware reverse + quartic", "Gather before bracing through peak drive. Use smooth neutral and quartic assist.", { ...assisted, path: "Guarded" }),
    "direct-sheets": preset("Direct sheets + quartic", "Keep path-aware reverse and send the jib and spanker straight to their backing angles even at light effort.", { ...assisted, path: "Guarded", sheets: "Direct" }),
    shared: preset("Shared canvas", "Set one exposed fraction for the whole rig.", { drive: "Shared" }),
    transfer: preset("Drive-preserving assist", "Shift drive between the square sails to turn while preserving modeled drive.", { gate: "Always", assist: "Transfer" }),
    "turn-only": preset("Turn-only assist", "At zero drive, use the square sails to turn with the rudder.", { gate: "Zero", assist: "TurnTrim" }),
    priority,
    ...research({}),
  },
};

export function serialize(shape: Shape, settings: Settings): string {
  return [shape, settings.drive, settings.helm, settings.cap, settings.side, settings.switching,
    settings.gate, settings.assist, settings.horizon, settings.neutral, settings.reverse,
    settings.cloth, settings.path, settings.limit, settings.sheets].join("/");
}

export function presetFor(shape: Shape, settings: Settings): string {
  return Object.entries(presets[shape]).find(([, p]) => fields.every(key => p.settings[key] === settings[key]))?.[0] ?? "custom";
}

export function changeAxis(settings: Settings, field: Axis, value: string): Settings {
  const next = { ...settings, [field]: value };
  if (next.neutral === "Standard") next.sheets = "Eased";
  if (!["Directional", "Penalized"].includes(next.side)) next.switching = "None";
  if (next.gate === "Off") next.assist = "Blend";
  if (!["Travel", "MemoryCost"].includes(next.switching)) next.horizon = base.horizon;
  return next;
}

export function describe(shape: Shape, settings: Settings): string {
  const named = presets[shape][presetFor(shape, settings)];
  if (named) return named.description;
  const notes = [];
  if (settings.drive === "Shared" && settings.gate !== "Off") notes.push("Turn assist adjusts yard angles while keeping canvas shared.");
  if (settings.reverse === "Peak") notes.push("Aim for peak backing and scale canvas with reverse input.");
  if (settings.assist === "Quartic") notes.push(quartic.description);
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
    reverse: "Peak backing requires a dinghy boom.",
    limit: "Peak torque limiting requires a dinghy boom.",
    sheets: "Choose smooth neutral to compare backing sheet angles.",
    path: "Gathering on the backing path requires individual canvas.",
    switching: "Choose a side score to compare switching preferences.",
    horizon: "Choose a cost-based switching preference.",
    assist: "Enable turn assistance to choose a strategy.",
    cap: "Canvas caps require an adjustable dinghy boom.",
    gate: "Choose independent sail trim to use turn assistance.",
  }[field as string] ?? "Unavailable with this configuration." : "";
}
