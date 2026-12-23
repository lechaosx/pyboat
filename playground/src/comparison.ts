import { defaultPreset, describe, presets, serialize, type Settings, type Shape } from "./controller-settings";
import type { DrivingBoat } from "./boat";
import type { SampleReply, SampleRequest } from "./sampler-worker";

const colours = ["#d5b47b", "#86bfe6"] as const;
const replaySamples = 97;
// `sample_stick_map` covers every push of the stick on a square this many
// samples wide, ahead at the top and to port on the left.
const mapWidth = 129;
const arrows: Record<string, readonly [right: number, down: number]> = {
  ArrowUp: [0, -1], ArrowDown: [0, 1], ArrowLeft: [-1, 0], ArrowRight: [1, 0],
};
// How far an arrow key moves on a map; 16 presses reach a full push.
const arrowCells = 4;

const sails: Record<Shape, Array<[id: string, name: string]>> = {
  Dinghy: [["main", "Sail"]],
  Brig: [["fore_yard", "Fore yard"], ["main_yard", "Main yard"], ["jib", "Jib"], ["spanker", "Spanker"]],
};
// The order of the values `sample_stick_map` gives for each push.
const mapFields: Record<Shape, string[]> = {
  Dinghy: ["target_deg", "motor_deg", "load_pose_deg", "canvas"].map((field) => `main_${field}`),
  Brig: sails.Brig.flatMap(([sail]) => ["target_deg", "load_pose_deg", "canvas"].map((field) => `${sail}_${field}`)),
};
for (const own of Object.values(mapFields)) {
  own.unshift(
    "sail_forward_n", "sail_lateral_n", "sail_yaw_nm",
    "total_forward_n", "total_lateral_n", "total_yaw_nm",
    "rudder_target_deg", "rudder_load_pose_deg",
  );
}

type Metric = { field: string; name: string; unit: string; scale: number };
function metrics(shape: Shape): Metric[] {
  return [
    ...sails[shape].map(([sail, name]) => ({ field: `${sail}_canvas`, name: `${name} open`, unit: "%", scale: 100 })),
    { field: "total_yaw_nm", name: "Turning force", unit: "N·m", scale: 1 },
    { field: "total_forward_n", name: "Forward force", unit: "N", scale: 1 },
    { field: "total_lateral_n", name: "Sideways force", unit: "N", scale: 1 },
    ...sails[shape].map(([sail, name]) => ({ field: `${sail}_target_deg`, name: `${name} angle`, unit: "°", scale: 1 })),
    { field: "rudder_target_deg", name: "Rudder angle", unit: "°", scale: 1 },
  ];
}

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

function read(value: number, unit: string): string {
  if (!Number.isFinite(value)) return "let go";
  const digits = Math.abs(value) < 10 && unit !== "%" ? 1 : 0;
  return `${value.toLocaleString("en", { maximumFractionDigits: digits }).replace("-", "−")} ${unit}`;
}

type Rgb = readonly [number, number, number];
const oneSided: readonly Rgb[] = [[16, 30, 42], [70, 80, 72], [213, 180, 123]];
const twoSided: readonly Rgb[] = [[134, 191, 230], [52, 92, 122], [16, 30, 42], [122, 96, 56], [230, 200, 152]];
const letGo: Rgb = [66, 48, 74];

function colour(stops: readonly Rgb[], fraction: number): Rgb {
  const position = Math.min(1, Math.max(0, fraction)) * (stops.length - 1);
  const index = Math.min(stops.length - 2, Math.floor(position));
  const [from, to] = [stops[index]!, stops[index + 1]!];
  const mix = (channel: 0 | 1 | 2) => from[channel] + (to[channel] - from[channel]) * (position - index);
  return [mix(0), mix(1), mix(2)];
}

/** Two ways of steering side by side: the same input in still water, or their forces for every push. */
export class Comparison {
  private readonly drawer = document.querySelector<HTMLElement>("#compare")!;
  private readonly boat: DrivingBoat;
  private readonly sides: [HTMLSelectElement, HTMLSelectElement];
  private readonly metric: HTMLSelectElement;
  private readonly results: HTMLElement;
  private readonly message: HTMLElement;
  private view: "replay" | "forces" = "replay";
  private shape: Shape | undefined;
  private worker: Worker | undefined;
  private request = 0;
  private sampled = "";
  private values: Array<Float32Array | Float64Array> = [];

  constructor(boat: DrivingBoat) {
    this.boat = boat;
    this.sides = [this.find("#compare-a"), this.find("#compare-b")];
    this.metric = this.find("#compare-metric");
    this.results = this.find("#compare-results");
    this.message = this.find("#compare-message");
    for (const select of this.drawer.querySelectorAll("select")) {
      select.addEventListener("change", () => {
        if (select === this.metric) this.draw();
        else this.sample();
      });
    }
    for (const button of this.drawer.querySelectorAll<HTMLButtonElement>(".segments button")) {
      button.addEventListener("click", () => this.open(button.value as typeof this.view));
    }
    this.find("#compare-close").addEventListener("click", () => this.close());
  }

  open(view = this.view): void {
    this.view = view;
    this.drawer.hidden = false;
    for (const button of this.drawer.querySelectorAll<HTMLButtonElement>(".segments button")) {
      button.setAttribute("aria-pressed", String(button.value === view));
    }
    this.find("#compare-input").parentElement!.hidden = view !== "replay";
    this.metric.parentElement!.hidden = view !== "forces";
    this.sampled = "";
    this.follow();
  }

  close(): void {
    this.drawer.hidden = true;
  }

  /** Keeps up with the boat and the steering chosen for sailing. */
  follow(): void {
    if (this.drawer.hidden) return;
    const { shape } = this.boat.steering;
    if (shape !== this.shape) this.offer(shape);
    if (this.controllers().join() !== this.sampled) this.sample();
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
    this.metric.replaceChildren(...metrics(shape).map(({ field, name }) => new Option(name, field)));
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
    const number = (selector: string) => Number(this.find<HTMLSelectElement>(selector).value);
    for (const side of [0, 1] as const) {
      this.find(`#compare-${"ab"[side]}-hint`).textContent = describe(shape, this.settings(side));
    }
    const request: SampleRequest = {
      id: ++this.request,
      controllers,
      windFromDegrees: number("#compare-bearing"),
      windMS: number("#compare-wind"),
      speedMS: number("#compare-speed"),
      ...(this.view === "replay" && { input: this.find<HTMLSelectElement>("#compare-input").value }),
    };
    if (!this.worker) {
      this.worker = new Worker(new URL("./sampler-worker.ts", import.meta.url), { type: "module" });
      this.worker.onmessage = ({ data }: MessageEvent<SampleReply>) => this.receive(data);
      this.worker.onerror = (event) => { this.message.textContent = `Couldn’t compare: ${event.message}`; };
    }
    // They were sampled for another view or other settings.
    this.values = [];
    this.message.textContent = "Working it out…";
    this.results.classList.add("stale");
    this.worker.postMessage(request);
  }

  private receive({ id, values, error }: SampleReply): void {
    if (id !== this.request) return;
    this.message.textContent = error ? `Couldn’t compare: ${error}` : "";
    if (!values) return;
    this.values = values;
    this.results.classList.remove("stale");
    this.draw();
  }

  private draw(): void {
    if (this.values.length !== 2) return;
    if (this.view === "replay") this.drawReplay();
    else this.drawForces();
  }

  private figure(name: string): { figure: HTMLElement; reading: HTMLElement } {
    const figure = document.createElement("figure");
    figure.innerHTML = "<figcaption><span></span><output></output></figcaption>";
    figure.querySelector("span")!.textContent = name;
    return { figure, reading: figure.querySelector("output")! };
  }

  private drawReplay(): void {
    const shown = traces(this.shape!);
    const stride = shown.length + 1;
    const [width, height] = [300, 100];
    const end = this.values[0]![(replaySamples - 1) * stride]!;
    const followers: Array<(sample: number) => void> = [];
    this.results.className = "plots";
    this.results.replaceChildren(...shown.map(({ name, unit, scale }, index) => {
      const lines = this.values.map((values) =>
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

  private drawForces(): void {
    const shape = this.shape!;
    const { field, name: metric, unit, scale } = metrics(shape).find(({ field }) => field === this.metric.value)!;
    const stride = mapFields[shape].length;
    const offset = mapFields[shape].indexOf(field);
    const [a, b] = this.values.map((values) =>
      Array.from({ length: mapWidth ** 2 }, (_, push) => values[push * stride + offset]! * scale)) as [number[], number[]];
    const largest = (values: number[]) => values.reduce((most, value) => Number.isFinite(value) ? Math.max(most, Math.abs(value)) : most, 0) || 1;
    const shared = unit === "%" ? 100 : Math.max(largest(a), largest(b));
    const difference = b.map((value, push) => value - a[push]!);
    const readers: Array<(push: number) => void> = [];
    let shown = 0;
    const cell = (position: number) => Math.min(mapWidth - 1, Math.max(0, Math.floor(position)));
    this.results.className = "maps";
    this.results.replaceChildren(...([["A", a, shared], ["B", b, shared], ["B minus A", difference, largest(difference)]] as const).map(([name, values, limit]) => {
      const { figure, reading } = this.figure(name);
      const canvas = document.createElement("canvas");
      canvas.tabIndex = 0;
      canvas.role = "application";
      canvas.ariaLabel = `${metric}, ${name}, for every push of the stick. The arrow keys choose a push.`;
      canvas.width = canvas.height = mapWidth;
      const image = new ImageData(mapWidth, mapWidth);
      for (const [push, value] of values.entries()) {
        const rgb = !Number.isFinite(value) ? letGo
          : unit === "%" && values !== difference ? colour(oneSided, value / limit)
          : colour(twoSided, 0.5 + value / limit / 2);
        image.data.set([...rgb, 255], 4 * push);
      }
      canvas.getContext("2d")!.putImageData(image, 0, 0);
      readers.push((push) => { reading.textContent = read(values[push]!, unit); });
      const point = (event: PointerEvent) => {
        const rect = canvas.getBoundingClientRect();
        show(cell((event.clientX - rect.left) / rect.width * mapWidth), cell((event.clientY - rect.top) / rect.height * mapWidth));
      };
      canvas.addEventListener("keydown", (event) => {
        const arrow = arrows[event.key];
        if (!arrow || event.ctrlKey || event.metaKey || event.altKey) return;
        event.preventDefault();
        show(
          cell(shown % mapWidth + arrow[0] * arrowCells),
          cell(Math.floor(shown / mapWidth) + arrow[1] * arrowCells),
        );
      });
      canvas.addEventListener("pointermove", point);
      canvas.addEventListener("pointerdown", point);
      figure.append(canvas);
      return figure;
    }));
    const hint = document.createElement("p");
    hint.className = "hint";
    this.results.append(hint);
    const show = (column: number, row: number) => {
      shown = row * mapWidth + column;
      for (const reader of readers) reader(shown);
      const percent = (value: number, positive: string, negative: string) =>
        value === 0 ? "" : `${Math.abs(value * 100).toFixed(0)}% ${value > 0 ? positive : negative}`;
      const half = (mapWidth - 1) / 2;
      const ahead = percent((half - row) / half, "ahead", "astern");
      const turn = percent((half - column) / half, "left", "right");
      hint.textContent = `Every push of the stick at once, ahead at the top. Shown: ${[ahead, turn].filter(Boolean).join(", ") || "let go"}.`;
    };
    show((mapWidth - 1) / 2, (mapWidth - 1) / 2);
  }
}
