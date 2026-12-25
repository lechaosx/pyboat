export type Shape = "Dinghy" | "Brig";

export const axes = {
  drive: ["Sail", {
    AngleCanvas: "Turned, then folded", Simple: "Pulled in, loose when let go", ForceTrim: "Fully open, angle to match",
    Feather: "Edge-on when let go", Release: "Loose when let go", WindRelease: "Loose for longer",
    ShedDrive: "Loose or pulled in", Shared: "All sails together",
  }],
  helm: ["Rudder", { Direct: "As far as you ask", LoadAware: "Allows for the water’s push", FlowRelative: "Measured from the flow" }],
  cap: ["Sail opened", { None: "As much as needed", Strict: "As much as they can hold", Tapered: "Less, the harder it pulls" }],
  side: ["Side of the sail", {
    Original: "As the wind sets it", HoldBacking: "Kept astern into the wind", RetainBacking: "Kept whenever going astern",
    Directional: "The one that pushes most", Penalized: "The one that wastes least",
  }],
  switching: ["Changing sides", {
    None: "When it is better", Physical: "Stay where the sail is", Remembered: "Stay with the last choice",
    Travel: "Worth the way from here", MemoryCost: "Worth it from last choice",
  }],
  horizon: ["Looks ahead", { "1": "1 second", "4": "4 seconds", "16": "16 seconds" }],
  gate: ["Sails help to turn", {
    Off: "Never", Zero: "When you only turn", Naive: "Less, the more speed you ask",
    Quadrant: "When you mostly turn", Always: "Whenever you turn",
  }],
  assist: ["How they help", {
    Blend: "Between speed and turn", Transfer: "One mast more, one less",
    Bounded: "Keeping the speed", TurnTrim: "Set for the turn",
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

const priority = preset("Sails help to turn", "When you ask for more turn than speed, the sails help the rudder.", { gate: "Quadrant" });

export const presets: Record<Shape, Record<string, ReturnType<typeof preset>>> = {
  Dinghy: {
    simple: preset("In the game today", "Let go and the sail swings loose, or is pulled in to the middle if the wind comes from behind. If a loose sail still pushes, the rudder is let go too, and the boat turns towards the wind and stops. Otherwise the rudder turns exactly as far as you ask.", { drive: "Simple" }),
    "angle-canvas": preset("Turned, then folded", "The sailor turns the sail to push as hard as you ask, and folds some of it away when turning it isn’t enough. Let go and the sail swings loose, or is folded away where it would still push."),
    strict: preset("As much as they can hold", "Like “Turned, then folded”, but in a strong wind the sailor opens only as much sail as they can hold.", { cap: "Strict" }),
    tapered: preset("Less, the harder it pulls", "Like “Turned, then folded”, but the harder the wind pulls at the sail, the more of it the sailor folds away.", { cap: "Tapered" }),
    "strict-hold-side": preset("Can hold, kept into the wind", "Like “As much as they can hold”. Going backwards almost straight into the wind, the sail stays on the side where it is.", { cap: "Strict", side: "HoldBacking" }),
    "strict-retained-side": preset("Can hold, kept going astern", "Like “As much as they can hold”. Going backwards, the sail changes sides only when the other side is the only one that still pushes.", { cap: "Strict", side: "RetainBacking" }),
    force: preset("Fully open, angle to match", "The sail stays fully open, and the sailor looks for the angle that pushes as hard as you ask.", { drive: "ForceTrim" }),
    feather: preset("Edge-on when let go", "Let go and the sailor keeps the sail edge-on to the wind, so it hardly pushes.", { drive: "Feather" }),
    release: preset("Loose when let go", "Let go and the sail swings loose with the wind, as far as the ropes let it.", { drive: "Release" }),
    wind: preset("Loose for longer", "Like “Loose when let go”, but with a light push on the stick the sail stays loose for longer.", { drive: "WindRelease" }),
    sheet: preset("Loose or pulled in", "Let go and the sail swings loose, or is pulled in to the middle when it pushes the boat less there.", { drive: "ShedDrive" }),
    priority,
  },
  Brig: {
    "angle-canvas": preset("Only the rudder turns", "Every sail works for the speed you ask for. Only the rudder turns the ship."),
    shared: preset("All sails together", "All sails open and fold away together.", { drive: "Shared" }),
    transfer: preset("Sails turn, speed kept", "To turn, the sails on one mast push harder and those on the other less, which keeps the speed about the same.", { gate: "Always", assist: "Transfer" }),
    "turn-only": preset("Sails help if you only turn", "When you turn without asking for speed, the sails help the rudder.", { gate: "Zero", assist: "TurnTrim" }),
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
  if (settings.switching === "Travel" || settings.switching === "MemoryCost") notes.push("The further ahead the sailor looks, the more a stronger push counts and the less the time to swing the sail over.");
  if (settings.assist === "Bounded") notes.push("The sails help to turn as far as the push ahead changes by at most 5% of its full strength.");
  if (settings.side === "Penalized") notes.push("A side counts for less if it also pushes the boat sideways, or ahead or astern while you only turn.");
  if (settings.gate === "Quadrant") notes.push(priority.description);
  return notes.join(" ") || "Your own mix of the parts below.";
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
    const reason = candidate[field] !== key ? "Another part has to change first." : invalid(candidate);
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
    switching: "First choose the side that pushes most or wastes least.",
    horizon: "First change sides only when it is worth the way.",
    assist: "First let the sails help to turn.",
    cap: "The brig’s sails, and one that stays fully open, have no such limit.",
    gate: "Sails that open together, or stay fully open, can’t help to turn.",
  }[field as string] ?? "Unavailable with this configuration." : "";
}
