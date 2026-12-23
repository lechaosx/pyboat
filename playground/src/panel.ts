import { isTyping, type DrivingBoat } from "./boat";
import { Comparison } from "./comparison";
import { mapGroups } from "./diagnostics";
import { droneCameraShowing, droneViewHeightLimitsM, droneViewHeightM, type DroneCamera } from "./drone-camera";
import { lookDifferences, lookOf, presetOf, type DetailPresets, type Look } from "./link";
import { sunHeight, type Readings } from "./readings";
import { knownScenes, type KnownScene } from "./scenes";
import { atLocalDay, atLocalMinutes, localDate, worldDaySeconds, worldYearDays } from "./world-date";

export type State = Look & {
  seed: string;
  cameraX: number;
  cameraY: number;
  cameraHeightM: number;
  fieldOfViewDegrees: number;
  worldTimeScale: number;
  worldTimeSeconds: number;
};

export type Cost = {
  framesPerSecond: number;
  ticksPerSecond: number;
  gpuMs?: { total: number; parts: Array<[name: string, milliseconds: number]> } | undefined;
  note: string;
};

export type PanelHost = {
  state: State;
  details: DetailPresets;
  gameCameraHeightM: number;
  worldSizeM: number;
  boat: DrivingBoat;
  open(scene: KnownScene): void;
  /** Goes to the nearest place that meets `condition`, unless a month holds none. */
  find(condition: string): "found" | "here" | "none";
  link(): string;
  readings(worldTimeSeconds: number, x: number, y: number): Readings;
  /** Day at the prime meridian and the Moon's age, both from 0 to 1. */
  phases(worldTimeSeconds: number): { day: number; moon: number };
};

// The year's eclipses, and places that see them: open water in the default world.
const eclipses = {
  "blood-moon": { worldTimeSeconds: 91 * worldDaySeconds - 4 * 60, cameraX: 27_000, cameraY: 4_000 },
  "solar-eclipse": { worldTimeSeconds: 105 * worldDaySeconds - 2 * 60, cameraX: 1_700, cameraY: -20_300 },
};
const syncIntervalMs = 250;
const pressable = "button, select, summary, a, input:is([type=checkbox], [type=range])";

const element = <T extends HTMLElement>(selector: string) => document.querySelector<T>(selector)!;

function setText(target: HTMLElement, text: string): void {
  if (target.textContent !== text) target.textContent = text;
}

function rows(target: HTMLElement, values: Array<[string, string]>): void {
  target.replaceChildren(...values.flatMap(([name, value]) => {
    const label = document.createElement("span");
    label.textContent = name;
    const output = document.createElement("b");
    output.textContent = value;
    return [label, output];
  }));
}

/** The page's controls: they change `host.state` and follow what else changes it. */
export class Panel {
  private readonly host: PanelHost;
  private readonly syncs: Array<() => void> = [];
  private readonly clock = element("#clock");
  private readonly play = element<HTMLButtonElement>("#play");
  private readonly speed = element<HTMLSelectElement>("#speed");
  private readonly readingsDetails = element<HTMLDetailsElement>("#readings-details");
  private readonly epochDays: number;
  private resumedSpeed = 1;
  private syncedAt = -Infinity;
  private dayBarKey = "";
  // The look not shown now, and which of the two it is.
  private otherLook: { name: "a" | "b"; look: Look } | undefined;
  private toastTimer = 0;

  constructor(host: PanelHost) {
    this.host = host;
    this.epochDays = host.phases(0).day;
    const { state, boat } = host;
    element("#sail").replaceWith(boat.element);
    this.buildScenes();
    this.buildTime();

    const quality = element("#quality");
    for (const button of quality.querySelectorAll("button")) {
      button.addEventListener("click", () => {
        Object.assign(state, host.details[button.value as keyof DetailPresets]);
        this.sync();
      });
    }
    this.syncs.push(() => {
      const preset = presetOf(state, host.details);
      for (const button of quality.querySelectorAll("button")) {
        button.setAttribute("aria-pressed", String(button.value === preset));
      }
    });
    this.buildLooks();
    this.select("#waves", () => state.waves, (value) => { state.waves = value; });
    this.select("#material", () => state.material, (value) => { state.material = value; });
    this.select("#caustics", () => state.caustics, (value) => { state.caustics = value; });
    this.numberSelect("#render-scale", "renderScale", (scale) => `${Math.round(scale * 100)}% of output`);
    this.numberSelect("#fps", "fps", (fps) => `${fps} FPS`);
    const autoResolution = element<HTMLInputElement>("#auto-resolution");
    autoResolution.addEventListener("change", () => { state.autoResolution = autoResolution.checked; });
    this.syncs.push(() => { autoResolution.checked = state.autoResolution; });

    this.input("#view-height", () => String(Number(droneViewHeightM(this.camera()).toPrecision(4))), (text) => {
      const { min, max } = droneViewHeightLimitsM;
      if (Number(text) >= min) this.show(droneCameraShowing(this.camera(), Math.min(max, Number(text))));
    });
    this.input("#camera-height", () => String(Number(state.cameraHeightM.toPrecision(4))), (text) => {
      if (Number(text) >= 1) this.raise(Number(text));
    });
    element("#game-camera").addEventListener("click", () => this.raise(host.gameCameraHeightM));

    this.input("#seed", () => state.seed, (text) => {
      try { BigInt(text.trim() || "none"); } catch { return; }
      state.seed = text.trim();
    });
    this.input("#place", () => `${state.cameraX.toFixed(0)}, ${state.cameraY.toFixed(0)}`, (text) => {
      const [x, y] = (text.match(/[-−]?\d+(\.\d+)?/g) ?? []).map((value) => Number(value.replace("−", "-")));
      if (x === undefined || y === undefined) return;
      boat.leave();
      state.cameraX = x;
      state.cameraY = y;
    });
    element("#another-world").addEventListener("click", () => {
      state.seed = `0x${crypto.getRandomValues(new Uint32Array(1))[0]!.toString(16)}`;
      this.sync();
    });

    const diagnostic = element<HTMLSelectElement>("#diagnostic");
    diagnostic.append(new Option("The game’s picture", "scene"), ...mapGroups.map(({ label, maps }) => {
      const group = document.createElement("optgroup");
      group.label = label;
      group.append(...maps.map(([id, name]) => new Option(name, id)));
      return group;
    }));
    this.select("#diagnostic", () => state.diagnostic, (value) => {
      state.diagnostic = value;
      state.check = "none";
    });
    this.select("#check", () => state.check, (value) => {
      state.check = value;
      state.diagnostic = "scene";
    });

    for (const button of document.querySelectorAll(".copy-link")) {
      button.addEventListener("click", () => this.copyLink());
    }
    element("#toast-close").addEventListener("click", () => { element("#toast").hidden = true; });
    this.buildLayout();
    this.sync();
  }

  /** Follows what changed since the last time, at a pace that can be read. */
  follow(now: number): void {
    if (now - this.syncedAt < syncIntervalMs) return;
    this.syncedAt = now;
    this.sync();
  }

  sync(): void {
    for (const sync of this.syncs) sync();
  }

  showCost({ framesPerSecond, ticksPerSecond, gpuMs, note }: Cost): void {
    element("#cost").hidden = false;
    const milliseconds = (value: number) => `${value.toFixed(1)} ms`;
    const rate = `${framesPerSecond.toFixed(0)} FPS`;
    setText(element("#cost-open"), gpuMs ? `${rate}, ${milliseconds(gpuMs.total)}` : rate);
    rows(element("#cost-rows"), [
      ...(gpuMs ? [
        ...gpuMs.parts.map(([name, value]): [string, string] => [name, milliseconds(value)]),
        ["Share of a 60 FPS frame", `${(gpuMs.total * 60 / 10).toFixed(0)}%`] as [string, string],
      ] : []),
      ["Simulation", `${ticksPerSecond.toFixed(0)} steps/s`],
    ]);
    setText(element("#cost-note"), note);
  }

  /** Shows a message for a while, or until it is closed. */
  toast(message: string, lasting = false): void {
    const toast = element("#toast");
    setText(element("#toast-text"), message);
    element("#toast-close").hidden = !lasting;
    toast.hidden = false;
    clearTimeout(this.toastTimer);
    if (!lasting) this.toastTimer = window.setTimeout(() => { toast.hidden = true; }, 4000);
  }

  private camera(): DroneCamera {
    const { cameraHeightM, fieldOfViewDegrees } = this.host.state;
    return { heightM: cameraHeightM, fieldOfViewDegrees };
  }

  private show(camera: DroneCamera): void {
    this.host.state.cameraHeightM = camera.heightM;
    this.host.state.fieldOfViewDegrees = camera.fieldOfViewDegrees;
    this.sync();
  }

  private raise(heightM: number): void {
    this.show(droneCameraShowing({ ...this.camera(), heightM }, droneViewHeightM(this.camera())));
  }

  private select<T extends string>(selector: string, get: () => T, set: (value: T) => void, describe: (value: T) => string = String): void {
    const select = element<HTMLSelectElement>(selector);
    select.addEventListener("change", () => {
      set(select.value as T);
      this.sync();
    });
    this.syncs.push(() => {
      const value = get();
      if (select.value === value) return;
      // A link may hold a value the list doesn't offer.
      if (![...select.options].some((option) => option.value === value)) select.append(new Option(describe(value), value));
      select.value = value;
    });
  }

  private numberSelect(selector: string, key: "renderScale" | "fps", describe: (value: number) => string): void {
    const { state } = this.host;
    this.select(
      selector,
      () => String(state[key]),
      (value) => { state[key] = Number(value); },
      (value) => describe(Number(value)),
    );
  }

  private input(selector: string, get: () => string, set: (text: string) => void): void {
    const input = element<HTMLInputElement>(selector);
    const sync = () => {
      if (document.activeElement !== input && input.value !== get()) input.value = get();
    };
    input.addEventListener("change", () => {
      set(input.value);
      input.value = get();
      this.sync();
    });
    input.addEventListener("blur", sync);
    this.syncs.push(sync);
  }

  private buildScenes(): void {
    element("#scenes").append(...knownScenes.map((scene) => {
      const button = document.createElement("button");
      button.type = "button";
      button.title = scene.title;
      const image = document.createElement("img");
      image.src = scene.image;
      image.alt = "";
      const name = document.createElement("span");
      name.textContent = scene.name;
      button.append(image, name);
      button.addEventListener("click", () => {
        this.host.open(scene);
        this.sync();
      });
      return button;
    }));
    for (const button of element("#find").querySelectorAll("button")) {
      button.addEventListener("click", () => {
        this.toast("Searching…");
        // The search holds up the page, so the message has to be drawn first.
        requestAnimationFrame(() => setTimeout(() => {
          const name = button.textContent!.toLowerCase();
          this.toast({
            found: `The nearest ${name}`,
            here: `This is the nearest ${name}`,
            none: `No ${name} within a month from here`,
          }[this.host.find(button.value)]);
          this.sync();
        }));
      });
    }
  }

  private offsetDays(): number {
    return this.epochDays + this.host.state.cameraX / this.host.worldSizeM;
  }

  private buildTime(): void {
    const { state, boat } = this.host;
    const minutes = element<HTMLInputElement>("#day-minutes");
    const day = element<HTMLInputElement>("#year-day");
    minutes.addEventListener("input", () => {
      state.worldTimeSeconds = atLocalMinutes(state.worldTimeSeconds, this.offsetDays(), minutes.valueAsNumber);
      this.sync();
    });
    day.addEventListener("input", () => {
      state.worldTimeSeconds = atLocalDay(state.worldTimeSeconds, this.offsetDays(), day.valueAsNumber);
      this.sync();
    });
    for (const [id, eclipse] of Object.entries(eclipses)) {
      const button = element(`#${id}`);
      const mark = document.createElement("i");
      mark.style.left = `${eclipse.worldTimeSeconds / worldDaySeconds / worldYearDays * 100}%`;
      mark.style.background = getComputedStyle(button).borderLeftColor;
      element("#year-bar").prepend(mark);
      button.addEventListener("click", () => {
        boat.leave();
        Object.assign(state, eclipse, { worldTimeScale: 1 });
        this.sync();
      });
    }
    this.play.addEventListener("click", () => this.togglePause());
    this.speed.addEventListener("change", () => {
      this.resumedSpeed = Number(this.speed.value);
      if (state.worldTimeScale > 0) state.worldTimeScale = this.resumedSpeed;
    });
    const dated = element<HTMLButtonElement>("#date");
    dated.addEventListener("click", () => {
      dated.setAttribute("aria-expanded", String(this.clock.classList.toggle("dated")));
    });
    this.syncs.push(() => {
      const paused = state.worldTimeScale === 0;
      if (!paused) this.resumedSpeed = state.worldTimeScale;
      setText(this.play, paused ? "▶" : "❚❚");
      this.play.setAttribute("aria-label", paused ? "Play" : "Pause");
      const speed = String(this.resumedSpeed);
      if (![...this.speed.options].some((option) => option.value === speed)) {
        this.speed.append(new Option(`${speed} times faster`, speed));
      }
      this.speed.value = speed;
      this.speed.disabled = Boolean(boat.driver);
      this.speed.title = boat.driver ? "A boat sails in real time" : "";

      const date = localDate(state.worldTimeSeconds, this.offsetDays());
      const minute = Math.floor(date.minutes);
      minutes.value = String(minute);
      day.value = String(date.day);
      const timeOfDay = `${String(Math.floor(minute / 60)).padStart(2, "0")}:${String(minute % 60).padStart(2, "0")}`;
      minutes.ariaValueText = timeOfDay;
      setText(element("#time-of-day"), `${timeOfDay} local`);
      // Day 1 is a solstice, and the weather's seasons begin three weeks before theirs.
      const season = ["winter", "spring", "summer", "autumn"][
        (Math.floor((date.day + 20) / worldYearDays * 4) + (state.cameraY < 0 ? 2 : 0)) % 4
      ];
      day.ariaValueText = `Day ${date.day}, ${season}`;
      setText(element("#day-of-year"), day.ariaValueText);
      const moon = (1 - Math.cos(2 * Math.PI * this.host.phases(state.worldTimeSeconds).moon)) / 2;
      setText(element("#moon"), `Moon ${(moon * 100).toFixed(0)}%`);
      const readings = this.host.readings(state.worldTimeSeconds, state.cameraX, state.cameraY);
      setText(element("#sun-height"), sunHeight(readings.sunHeightDegrees));
      if (this.readingsDetails.open) rows(element("#readings"), readings.rows);
      this.paintBars(date.day);
    });
  }

  /** The day in the Sun's colours and the year in its seasons', for this latitude. */
  private paintBars(day: number): void {
    const { state } = this.host;
    const key = `${day} ${Math.round(state.cameraY / 1000)}`;
    if (key === this.dayBarKey) return;
    this.dayBarKey = key;
    const steps = 32;
    const colours = Array.from({ length: steps + 1 }, (_, step) => {
      const time = atLocalMinutes(state.worldTimeSeconds, this.offsetDays(), Math.min(1439, step / steps * 1440));
      const { sunHeightDegrees } = this.host.readings(time, state.cameraX, state.cameraY);
      return sunHeightDegrees < -12 ? "#0c1624" : sunHeightDegrees < -3 ? "#2b3350"
        : sunHeightDegrees < 4 ? "#c98a52" : sunHeightDegrees < 20 ? "#8fa9ad" : "#7fb4cc";
    });
    element("#day-bar").style.background = `linear-gradient(90deg, ${colours.join()})`;
    const seasons = ["#7f98a8", "#7d9b63", "#c9a552", "#a36a45"];
    if (state.cameraY < 0) seasons.unshift(...seasons.splice(2));
    element("#year-bar").style.background = `linear-gradient(90deg, ${[...seasons, seasons[0]].join()})`;
  }

  private buildLooks(): void {
    const { state, details } = this.host;
    const looks = element("#looks");
    const keep = element("#keep-look");
    keep.addEventListener("click", () => {
      this.otherLook = { name: "a", look: lookOf(state) };
      this.sync();
    });
    looks.addEventListener("click", (event) => {
      if (event.target instanceof HTMLButtonElement && event.target.value === this.otherLook?.name) this.flipLook();
    });
    this.syncs.push(() => {
      if (!this.otherLook) return;
      const { name, look } = this.otherLook;
      looks.hidden = false;
      for (const button of looks.querySelectorAll("button")) {
        button.setAttribute("aria-pressed", String(button.value !== name));
      }
      setText(keep, "Keep the present look as A instead");
      const differences = lookDifferences(look, state, details);
      setText(element("#look-hint"), `Differs in: ${differences.join(", ") || "nothing yet"}. Space flips A and B.`);
    });
  }

  private flipLook(): void {
    if (!this.otherLook) return;
    const { name, look } = this.otherLook;
    this.otherLook = { name: name === "a" ? "b" : "a", look: lookOf(this.host.state) };
    Object.assign(this.host.state, look);
    this.sync();
  }

  private togglePause(): void {
    const { state, boat } = this.host;
    if (boat.driver) boat.setPaused(!boat.paused);
    else state.worldTimeScale = state.worldTimeScale > 0 ? 0 : this.resumedSpeed;
    this.sync();
  }

  private buildLayout(): void {
    const panel = element("#panel");
    const comparison = new Comparison(this.host.boat);
    this.syncs.push(() => comparison.follow());
    // The keyboard's focus would fall back to the page with the button it was on.
    const opener = element("#compare-open");
    opener.addEventListener("click", () => {
      openTab(undefined);
      comparison.open();
      if (!usingPointer && !opener.checkVisibility()) element("#compare-a").focus();
    });
    element("#compare-close").addEventListener("click", () => {
      if (!usingPointer) [opener, sailTab].find((button) => button.checkVisibility())?.focus();
    });
    const asked = new URLSearchParams(location.search).get("compare");
    if (asked === "replay" || asked === "forces") comparison.open(asked);
    const tabs = [...document.querySelectorAll<HTMLButtonElement>("#tabs button")];
    const sailTab = tabs.find(({ value }) => value === "sail")!;
    const openTab = (name: string | undefined) => {
      if (name) panel.dataset["tab"] = name;
      else delete panel.dataset["tab"];
      for (const tab of tabs) tab.setAttribute("aria-pressed", String(tab.value === name));
    };
    for (const tab of tabs) {
      tab.setAttribute("aria-pressed", "false");
      tab.addEventListener("click", () => {
        comparison.close();
        openTab(panel.dataset["tab"] === tab.value ? undefined : tab.value);
      });
    }
    // What a pointer pressed gives up the focus, so that Space flips the looks
    // instead of pressing it again.
    let usingPointer = false;
    window.addEventListener("pointerdown", () => { usingPointer = true; }, true);
    window.addEventListener("keydown", () => { usingPointer = false; }, true);
    for (const type of ["click", "change"]) {
      document.addEventListener(type, ({ target }) => {
        const pressed = target instanceof Element && target.closest<HTMLElement>(pressable);
        if (usingPointer && pressed && (type === "change" || !(pressed instanceof HTMLSelectElement))) pressed.blur();
      });
    }
    const show = element("#show");
    const toggleControls = () => { show.hidden = !document.body.classList.toggle("bare"); };
    element("#hide").addEventListener("click", toggleControls);
    show.addEventListener("click", toggleControls);
    const cost = element("#cost-open");
    cost.addEventListener("click", () => {
      const details = element("#cost-details");
      details.hidden = !details.hidden;
      cost.setAttribute("aria-expanded", String(!details.hidden));
    });
    window.addEventListener("keydown", (event) => {
      if (event.repeat || event.ctrlKey || event.metaKey || event.altKey || isTyping(event.target)) return;
      if (event.code === "KeyH") toggleControls();
      else if (event.code === "KeyP") this.togglePause();
      else if (event.code === "Space" && !(event.target instanceof Element && event.target.closest(pressable))) this.flipLook();
      else return;
      event.preventDefault();
    });
  }

  private copyLink(): void {
    const link = new URL(this.host.link(), location.href).href;
    // Browsers offer the clipboard only to secure pages, and may refuse it there.
    navigator.clipboard?.writeText(link).then(
      () => this.toast(`Copied ${link}`),
      () => this.toast(link, true),
    ) ?? this.toast(link, true);
  }
}
