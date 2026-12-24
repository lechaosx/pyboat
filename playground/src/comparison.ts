import type { State } from "./panel";
import { defaultPreset, describe, presets, serialize, type Settings, type Shape } from "./controller-settings";
import type { DrivingBoat } from "./boat";
import type { Conditions, SampleReply, SampleRequest } from "./sampler-worker";
import { read, sails, StickMaps, type Push } from "./stick-maps";

const colours = ["#d5b47b", "#86bfe6"] as const;
const replaySamples = 97;
type Trace = { name: string; unit: string; scale: number };
function traces(shape: Shape): Trace[] {
  return [
    { name: "Heading, + to port", unit: "°", scale: 1 },
    { name: "Speed ahead", unit: "m/s", scale: 1 },
    { name: "Drift, + to port", unit: "m", scale: 1 },
    ...sails[shape].flatMap(([, name]) => [
      { name: `${name} angle`, unit: "°", scale: 1 },
      { name: `${name} open`, unit: "%", scale: 100 },
    ]),
  ];
}

const views = ["sail", "replay"] as const;
type View = typeof views[number];
// Which conditions each view asks for.
const conditions: Record<View, string[]> = {
  sail: ["course", "restart", "conditions"],
  replay: ["input", "bearing", "wind", "speed"],
};
const byHand = ["bearing", "wind", "speed"];
// Conditions that follow the boats are sampled again no sooner than this.
const samplePauseMs = 250;

/** In words: "8 m/s from 40° to port, at 1.5 m/s". */
function describeConditions({ windFromDegrees, windMS, speedMS }: Conditions): string {
  const side = windFromDegrees > 0 ? " to port" : " to starboard";
  const from = windFromDegrees === 0 ? "ahead" : Math.abs(windFromDegrees) === 180 ? "astern" : `${Math.abs(windFromDegrees)}°${side}`;
  return `wind ${windMS} m/s from ${from}, boat ${describeSpeed(speedMS)}`;
}
const describeSpeed = (speedMS: number): string => `${Math.abs(speedMS)} m/s${speedMS < 0 ? " astern" : ""}`;

// A track gets a point every 15 ticks and remembers about 2.5 minutes.
const trackTicks = 15;
const trackPoints = 600;
type Point = [x: number, y: number];
const hullOutline = "M-.5-.09C-.36-.15-.22-.18-.06-.18.14-.18.3-.1.5 0 .3.1.14.18-.06.18-.22.18-.36.15-.5.09Z";

/**
 * Two ways of steering side by side: two boats on one set of controls with what
 * each way makes of every push of the stick, or the same input in still water.
 */
export class Comparison {
  /** Called when the comparison has closed. */
  closed = (): void => {};
  private readonly drawer = document.querySelector<HTMLElement>("#compare")!;
  private readonly tracks = document.querySelector<SVGElement>("#tracks")!;
  private readonly boat: DrivingBoat;
  private readonly state: State;
  // The place and time to come back to after sailing both.
  private before: Pick<State, "cameraX" | "cameraY" | "cameraHeightM" | "fieldOfViewDegrees" | "worldTimeSeconds" | "worldTimeScale" | "diagnostic"> | undefined;
  private sailed: [Point[], Point[]] = [[], []];
  private trackedTick = 0;
  private lost = false;
  private readonly sides: [HTMLSelectElement, HTMLSelectElement];
  private readonly results: HTMLElement;
  private readonly mapsPanel: HTMLDetailsElement;
  private readonly maps: StickMaps;
  private mapped = "";
  private mapsDueMs = 0;
  private readonly message: HTMLElement;
  private view: View = "sail";
  private shape: Shape | undefined;
  private worker: Worker | undefined;
  private request = 0;
  private sampled = "";
  private busy = false;
  private backHeld = false;

  constructor(boat: DrivingBoat, state: State) {
    this.boat = boat;
    this.state = state;
    this.sides = [this.find("#compare-a"), this.find("#compare-b")];
    this.mapsPanel = this.find("#stick-maps");
    this.maps = new StickMaps(this.find("#stick-maps-grid"), this.find("#stick-maps-hint"));
    this.results = this.find("#compare-results");
    this.message = this.find("#compare-message");
    for (const select of this.drawer.querySelectorAll(".sides select, .conditions :is(select, input)")) {
      select.addEventListener("change", () => {
        if (this.view === "sail" && ["compare-conditions", ...byHand.map((name) => `compare-${name}`)].includes(select.id)) this.showConditions();
        else this.sample();
      });
    }
    for (const slider of this.drawer.querySelectorAll(".conditions input")) slider.addEventListener("input", () => this.showConditions());
    this.find("#compare-restart").addEventListener("click", () => this.sample());
    this.tracks.querySelector("path")!.setAttribute("d", hullOutline);
    for (const button of this.drawer.querySelectorAll<HTMLButtonElement>(".segments button")) {
      button.addEventListener("click", () => this.open(button.value as typeof this.view));
    }
    this.find("#compare-close").addEventListener("click", () => this.close());
    window.addEventListener("keydown", (event) => {
      if (event.key !== "Escape" || this.drawer.hidden) return;
      event.preventDefault();
      this.close();
    });
    // The comparison is an entry of its own in the browser's history, so Back
    // closes it. A link straight to it gets the plain playground beneath.
    window.addEventListener("popstate", () => this.showAsked());
    if (this.asked() && !history.state?.comparing) {
      const link = location.href, plain = new URL(link);
      plain.searchParams.delete("compare");
      history.replaceState(null, "", plain);
      history.pushState({ comparing: true }, "", link);
    }
    this.showAsked();
  }

  private asked(): View | undefined {
    const asked = new URLSearchParams(location.search).get("compare");
    // Links made when the forces had a view of their own.
    return asked === "forces" ? "sail" : views.find((view) => view === asked);
  }

  private showAsked(): void {
    const asked = this.asked();
    if (asked) this.show(asked);
    else this.hide();
  }

  open(view: View): void {
    const link = new URL(location.href);
    link.searchParams.set("compare", view);
    if (this.drawer.hidden) history.pushState({ comparing: true }, "", link);
    else history.replaceState(history.state, "", link);
    this.show(view);
  }

  close(): void {
    if (this.drawer.hidden) return;
    this.hide();
    history.back();
  }

  private show(view: View): void {
    if (view !== "sail") this.stopSailing();
    this.view = view;
    // An answer still on its way is for the other view.
    this.request += 1;
    this.busy = false;
    this.mapped = "";
    this.drawer.hidden = false;
    for (const button of this.drawer.querySelectorAll<HTMLButtonElement>(".segments button")) {
      button.setAttribute("aria-pressed", String(button.value === view));
    }
    this.mapsPanel.hidden = view !== "sail";
    this.showConditions();
    this.message.textContent = "";
    this.results.replaceChildren();
    this.sampled = "";
    this.follow();
  }

  private showConditions(): void {
    const set = this.find<HTMLSelectElement>("#compare-conditions").value === "set";
    const shown = [...conditions[this.view], ...(this.view === "sail" && set ? byHand : [])];
    for (const name of new Set(Object.values(conditions).flat())) {
      const control = this.find(`#compare-${name}`);
      (control.closest("label") ?? control).hidden = !shown.includes(name);
    }
    const { windMS, speedMS } = this.setConditions();
    this.find("output[for=compare-wind]").textContent = `${windMS} m/s`;
    this.find("output[for=compare-speed]").textContent = describeSpeed(speedMS);
  }

  private hide(): void {
    if (this.drawer.hidden) return;
    this.stopSailing();
    this.drawer.hidden = true;
    this.closed();
  }

  private stopSailing(): void {
    if (!this.before) return;
    this.boat.endPair();
    Object.assign(this.state, this.before);
    this.before = undefined;
    this.tracks.toggleAttribute("hidden", true);
  }

  private sailBoth(): void {
    const { cameraX, cameraY, cameraHeightM, fieldOfViewDegrees, worldTimeSeconds, worldTimeScale, diagnostic } = this.state;
    this.before ??= { cameraX, cameraY, cameraHeightM, fieldOfViewDegrees, worldTimeSeconds, worldTimeScale, diagnostic };
    const course = Number(this.find<HTMLSelectElement>("#compare-course").value);
    const problem = this.boat.sailPair([this.settings(0), this.settings(1)], course);
    this.sailed = [[], []];
    this.trackedTick = -Infinity;
    this.message.textContent = problem ?? "One set of controls steers both boats: W, A, S and D, a gamepad, or a drag on the water. They pass through each other.";
    this.tracks.toggleAttribute("hidden", Boolean(problem));
  }

  /** Draws where both boats sailed, and the second one, over the sea. */
  trace(toScreen: (x: number, y: number) => Point, pixelsPerM: number): void {
    const { driver, rival } = this.boat;
    if (!driver || !rival) return;
    const states = [driver.state(), rival.state()] as const;
    const tick = states[0][9]!;
    const due = tick >= this.trackedTick + trackTicks;
    if (due) this.trackedTick = tick;
    const lines = this.tracks.querySelectorAll("polyline"), marks = this.tracks.querySelectorAll(".mark");
    const lengthPx = driver.length_m() * pixelsPerM;
    this.lost = states.some(([x, y]) => {
      const [left, top] = toScreen(x!, y!);
      return left < 0 || top < 0 || left > this.tracks.clientWidth || top > this.tracks.clientHeight;
    });
    for (const [side, state] of states.entries()) {
      const here: Point = [state[0]!, state[1]!];
      const track = this.sailed[side]!;
      if (due) track.push(here);
      if (track.length > trackPoints) track.shift();
      lines[side]!.setAttribute("points", [...track, here].map(([x, y]) => toScreen(x, y).map((value) => value.toFixed(1)).join()).join(" "));
      const [x, y] = toScreen(...here);
      marks[side]!.setAttribute("transform", `translate(${x + (side ? 1 : -1) * (lengthPx * 0.3 + 14)} ${y})`);
      if (side === 0) continue;
      const degrees = (radians: number) => -radians * 180 / Math.PI;
      this.tracks.querySelector("#rival")!.setAttribute("transform", `translate(${x} ${y}) rotate(${degrees(state[2]!)}) scale(${lengthPx})`);
      const boom = this.tracks.querySelector("line")!;
      boom.toggleAttribute("hidden", this.shape === "Brig");
      boom.setAttribute("transform", `translate(.13 0) rotate(${degrees(state[7]!)})`);
    }
  }

  private readBoth(): void {
    const { driver, rival } = this.boat;
    if (!driver || !rival) return;
    const states = [driver.state(), rival.state()] as const;
    const [a, b] = states;
    const row = (name: string, value: (state: Float64Array) => number, unit: string) => `<tr><th>${name}</th>${
      states.map((state) => `<td>${read(value(state), unit)}</td>`).join("")}</tr>`;
    const inDegrees = 180 / Math.PI;
    this.results.className = "pair";
    this.results.innerHTML = `<table><thead><tr><td></td><th><b class="key a">A</b></th><th><b class="key b">B</b></th></tr></thead><tbody>
      ${row("Speed", (state) => state[3]!, "m/s")}
      ${row("Turning, + to port", (state) => state[4]! * inDegrees, "°/s")}
      ${this.shape === "Dinghy" ? row("Sail angle", (state) => state[7]! * inDegrees, "°") : ""}
      ${row("Sail open", (state) => state[11]! * 100, "%")}
      ${row("Rudder angle", (state) => state[8]! * inDegrees, "°")}
    </tbody></table><p class="hint">${read(Math.hypot(a[0]! - b[0]!, a[1]! - b[1]!), "m")} apart${this.lost ? ", too far to show both. Start both again to bring them together." : ""}</p>`;
  }

  /** Keeps up with the boat and the steering chosen for sailing. */
  follow(): void {
    const back = navigator.getGamepads().some((pad) => pad?.buttons[1]?.pressed);
    if (back && !this.backHeld) this.close();
    this.backHeld = back;
    if (this.drawer.hidden) return;
    const { shape } = this.boat.steering;
    if (shape !== this.shape) this.offer(shape);
    if (this.view === "sail" && document.querySelector("#preview")!.ariaBusy === "true") {
      this.message.textContent = "The boats set off when the sea is drawn.";
      return;
    }
    if (this.controllers().join() !== this.sampled) this.sample();
    if (this.view === "sail") {
      this.readBoth();
      if (this.mapsPanel.open) this.mapPushes();
    }
  }

  /** Keeps the maps up with the steering, the wind and both boats. */
  private mapPushes(): void {
    const { driver, rival } = this.boat;
    if (!driver || !rival) return;
    this.maps.follow([driver, rival].map((boat) => {
      const state = boat.state();
      return [state[5]!, state[6]!] as const;
    }) as [Push, Push]);
    const nowMs = performance.now();
    if (this.busy || nowMs < this.mapsDueMs) return;
    const set = this.find<HTMLSelectElement>("#compare-conditions").value === "set";
    const now = set ? [this.setConditions(), this.setConditions()] : [this.boat.conditions(driver), this.boat.conditions(rival)];
    const controllers = this.controllers();
    const mapped = JSON.stringify([controllers, now]);
    if (mapped === this.mapped) return;
    this.mapped = mapped;
    this.mapsDueMs = nowMs + samplePauseMs;
    this.find("#stick-maps-conditions").textContent = set ? `Both: ${describeConditions(now[0]!)}` : now.map((side, index) => `${"AB"[index]}: ${describeConditions(side)}`).join(" · ");
    this.ask({ controllers, conditions: now });
  }

  private setConditions(): Conditions {
    const number = (name: string) => Number(this.find<HTMLSelectElement | HTMLInputElement>(`#compare-${name}`).value);
    return { windFromDegrees: number("bearing"), windMS: number("wind"), speedMS: number("speed") };
  }

  private offer(shape: Shape): void {
    this.shape = shape;
    const ids = Object.keys(presets[shape]);
    for (const [side, select] of this.sides.entries()) {
      select.replaceChildren(
        ...Object.entries(presets[shape]).map(([id, { label }]) => new Option(label, id)),
        new Option("As set under Sail", "sail"),
      );
      select.value = side === 0 ? defaultPreset[shape] : ids.find((id) => id !== defaultPreset[shape])!;
    }
  }

  private find<T extends HTMLElement>(selector: string): T {
    return this.drawer.querySelector<T>(selector)!;
  }

  private settings(side: 0 | 1): Settings {
    const { shape, sailor } = this.boat.steering;
    return presets[shape][this.sides[side].value]?.settings ?? sailor;
  }

  private controllers(): string[] {
    return ([0, 1] as const).map((side) => serialize(this.shape!, this.settings(side)));
  }

  private sample(): void {
    const controllers = this.controllers();
    this.sampled = controllers.join();
    const shape = this.shape!;
    for (const side of [0, 1] as const) {
      this.find(`#compare-${"ab"[side]}-hint`).textContent = describe(shape, this.settings(side));
    }
    if (this.view === "sail") {
      this.sailBoth();
      return;
    }
    // They were sampled for other settings.
    this.message.textContent = "Working it out…";
    this.results.classList.add("stale");
    this.ask({
      controllers,
      conditions: [this.setConditions(), this.setConditions()],
      input: this.find<HTMLSelectElement>("#compare-input").value,
    });
  }

  private ask(request: Omit<SampleRequest, "id">): void {
    if (!this.worker) {
      this.worker = new Worker(new URL("./sampler-worker.ts", import.meta.url), { type: "module" });
      this.worker.onmessage = ({ data }: MessageEvent<SampleReply>) => this.receive(data);
      this.worker.onerror = (event) => { this.message.textContent = `Couldn’t compare: ${event.message}`; };
    }
    this.busy = true;
    this.worker.postMessage({ id: ++this.request, ...request });
  }

  private receive({ id, values, error }: SampleReply): void {
    if (id !== this.request) return;
    this.busy = false;
    if (this.view === "sail") {
      if (values) this.maps.show(this.shape!, values);
      else this.find("#stick-maps-conditions").textContent = `Couldn’t compare: ${error}`;
      return;
    }
    this.message.textContent = error ? `Couldn’t compare: ${error}` : "";
    if (!values) return;
    this.results.classList.remove("stale");
    this.drawReplay(values);
  }

  private figure(name: string): { figure: HTMLElement; reading: HTMLElement } {
    const figure = document.createElement("figure");
    figure.innerHTML = "<figcaption><span></span><output></output></figcaption>";
    figure.querySelector("span")!.textContent = name;
    return { figure, reading: figure.querySelector("output")! };
  }

  private drawReplay(sampled: ArrayLike<number>[]): void {
    const shown = traces(this.shape!);
    const stride = shown.length + 1;
    const [width, height] = [300, 100];
    const end = sampled[0]![(replaySamples - 1) * stride]!;
    const followers: Array<(sample: number) => void> = [];
    this.results.className = "plots";
    this.results.replaceChildren(...shown.map(({ name, unit, scale }, index) => {
      const lines = sampled.map((values) =>
        Array.from({ length: replaySamples }, (_, sample) => values[sample * stride + index + 1]! * scale));
      const all = [...lines.flat(), 0];
      const [low, high] = [Math.min(...all), Math.max(...all)];
      const y = (value: number) => 4 + (high - value) * (height - 8) / (high - low || 1);
      const { figure, reading } = this.figure(name);
      figure.insertAdjacentHTML("beforeend", `<svg viewBox="0 0 ${width} ${height}" preserveAspectRatio="none" role="img" aria-label="${name}">
        <line x1="0" x2="${width}" y1="${y(0)}" y2="${y(0)}"/>
        ${lines.map((line, side) => `<polyline stroke="${colours[side]}" points="${line.map((value, sample) => `${sample * width / (replaySamples - 1)},${y(value).toFixed(1)}`).join(" ")}"/>`).join("")}
        <line class="cursor" y1="0" y2="${height}"/></svg>`);
      const cursor = figure.querySelector(".cursor")!;
      followers.push((sample) => {
        for (const end of ["x1", "x2"]) cursor.setAttribute(end, String(sample * width / (replaySamples - 1)));
        reading.innerHTML = lines.map((line, side) => `<b style="color:${colours[side]}">${read(line[sample]!, side ? unit : "")}</b>`).join(" ");
      });
      const svg = figure.querySelector("svg")!;
      const point = (event: PointerEvent) => {
        const rect = svg.getBoundingClientRect();
        const fraction = Math.min(1, Math.max(0, (event.clientX - rect.left) / rect.width));
        show(Math.round(fraction * (replaySamples - 1)));
      };
      svg.addEventListener("pointermove", point);
      svg.addEventListener("pointerdown", point);
      return figure;
    }));
    const time = document.createElement("input");
    time.type = "range";
    time.max = String(replaySamples - 1);
    time.ariaLabel = "Moment shown";
    time.addEventListener("input", () => show(time.valueAsNumber));
    const hint = document.createElement("p");
    hint.className = "hint";
    this.results.prepend(time, hint);
    const show = (sample: number) => {
      for (const follow of followers) follow(sample);
      time.value = String(sample);
      time.ariaValueText = `${(sample * end / (replaySamples - 1)).toFixed(1)} s`;
      hint.textContent = `At ${time.ariaValueText} of ${end.toFixed(0)}. Move the slider or point at a graph for another moment.`;
    };
    show(replaySamples - 1);
  }
}
