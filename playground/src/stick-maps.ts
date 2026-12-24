import type { Shape } from "./controller-settings";

// `sample_stick_map` covers every push of the stick on a square this many
// samples wide, ahead at the top and to port on the left.
const mapWidth = 129;
const middle = (mapWidth - 1) / 2;
const arrows: Record<string, readonly [right: number, down: number]> = {
  ArrowUp: [0, -1], ArrowDown: [0, 1], ArrowLeft: [-1, 0], ArrowRight: [1, 0],
};
// How far an arrow key moves on a map; 16 presses reach a full push.
const arrowCells = 4;

export const sails: Record<Shape, Array<[id: string, name: string]>> = {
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
    { field: "total_forward_n", name: "Push ahead", unit: "N", scale: 1 },
    { field: "total_yaw_nm", name: "Turning force, + to port", unit: "N·m", scale: 1 },
    ...sails[shape].map(([sail, name]) => ({ field: `${sail}_target_deg`, name: `${name} angle`, unit: "°", scale: 1 })),
    ...sails[shape].map(([sail, name]) => ({ field: `${sail}_canvas`, name: `${name} open`, unit: "%", scale: 100 })),
    { field: "rudder_target_deg", name: "Rudder angle", unit: "°", scale: 1 },
    { field: "total_lateral_n", name: "Push sideways, + to port", unit: "N", scale: 1 },
  ];
}
const shownAtFirst: Record<Shape, string[]> = {
  Dinghy: ["total_forward_n", "total_yaw_nm", "main_target_deg", "main_canvas", "rudder_target_deg"],
  Brig: ["total_forward_n", "total_yaw_nm", "fore_yard_target_deg", "main_yard_target_deg", "rudder_target_deg"],
};

export function read(value: number, unit: string): string {
  if (!Number.isFinite(value)) return "let go";
  const digits = Math.abs(value) < 10 && unit !== "%" ? 1 : 0;
  return `${value.toLocaleString("en", { maximumFractionDigits: digits, signDisplay: "negative" }).replace("-", "−")} ${unit}`;
}

type Rgb = readonly [number, number, number];
const oneSided: readonly Rgb[] = [[16, 30, 42], [98, 108, 112], [238, 233, 223]];
const twoSided: readonly Rgb[] = [[120, 214, 170], [44, 104, 92], [16, 30, 42], [118, 62, 104], [236, 156, 206]];
const letGo: Rgb = [96, 104, 112];

function colour(stops: readonly Rgb[], fraction: number): Rgb {
  const position = Math.min(1, Math.max(0, fraction)) * (stops.length - 1);
  const index = Math.min(stops.length - 2, Math.floor(position));
  const [from, to] = [stops[index]!, stops[index + 1]!];
  const mix = (channel: 0 | 1 | 2) => from[channel] + (to[channel] - from[channel]) * (position - index);
  return [mix(0), mix(1), mix(2)];
}

/** The round number at or above it, so that a scale rests while the wind varies. */
function roundLimit(largest: number): number {
  const power = 10 ** Math.floor(Math.log10(largest || 1));
  return [1, 2, 5, 10].find((step) => largest <= step * power)! * power;
}

/** A push of the stick, from -1 to 1, ahead and to port. */
export type Push = readonly [forward: number, turn: number];
const cell = (position: number) => Math.min(mapWidth - 1, Math.max(0, Math.round(position)));
const cellOf = ([forward, turn]: Push): [column: number, row: number] => [cell(middle * (1 - turn)), cell(middle * (1 - forward))];

function describePush([forward, turn]: Push): string {
  const share = (value: number, positive: string, negative: string) =>
    Math.abs(value) < 0.005 ? "" : `${Math.abs(value * 100).toFixed(0)}% ${value > 0 ? positive : negative}`;
  return [share(forward, "ahead", "astern"), share(turn, "to port", "to starboard")].filter(Boolean).join(", ") || "let go";
}

/**
 * What two ways of steering make of every push of the stick: for each
 * measurement a square for A and one for B, on one scale of colour.
 */
export class StickMaps {
  private readonly grid: HTMLElement;
  private readonly hint: HTMLElement;
  private shape: Shape | undefined;
  private values: ArrayLike<number>[] = [];
  private measures: Array<{ metric: Metric; draw: () => void; readers: Array<(push: Push) => void> }> = [];
  private live: [Push, Push] = [[0, 0], [0, 0]];
  private pointed: Push | undefined;

  constructor(grid: HTMLElement, hint: HTMLElement) {
    this.grid = grid;
    this.hint = hint;
  }

  /** Takes the samples of A and B. */
  show(shape: Shape, values: ArrayLike<number>[]): void {
    this.values = values;
    if (shape !== this.shape) {
      this.shape = shape;
      this.measures = [];
      this.grid.replaceChildren(...shownAtFirst[shape].map((field) => this.measure(shape, field)));
    }
    for (const { draw } of this.measures) draw();
    this.point();
  }

  /** Marks how both boats are being steered now. */
  follow(live: [Push, Push]): void {
    this.live = live;
    if (!this.pointed) this.point();
  }

  private point(): void {
    for (const { readers } of this.measures) {
      for (const [side, reader] of readers.entries()) reader(this.pointed ?? this.live[side]!);
    }
    const hint = this.pointed ? `Shown: ${describePush(this.pointed)}.` : "The ring is where you steer now, with ahead at the top. Point at a square to read another push.";
    if (this.hint.textContent !== hint) this.hint.textContent = hint;
  }

  private measure(shape: Shape, field: string): HTMLElement {
    const all = metrics(shape);
    const figure = document.createElement("figure");
    figure.innerHTML = `<select aria-label="Measurement"></select>
      <div class="scale"><span></span><i></i><span></span></div>`;
    const select = figure.querySelector("select")!;
    select.append(...all.map(({ field, name }) => new Option(name, field)));
    select.value = field;
    const [low, high] = figure.querySelectorAll<HTMLElement>(".scale span");
    const ramp = figure.querySelector<HTMLElement>(".scale i")!;
    const sides = ["A", "B"].map((name) => this.square(figure, name));
    const measure = {
      metric: all.find((metric) => metric.field === field)!,
      draw: () => {
        const { metric } = measure;
        const stride = mapFields[shape].length, offset = mapFields[shape].indexOf(metric.field);
        let limit = 100;
        if (metric.unit !== "%") {
          let largest = 0;
          for (const values of this.values) {
            for (let at = offset; at < values.length; at += stride) if (Math.abs(values[at]!) > largest) largest = Math.abs(values[at]!);
          }
          limit = roundLimit(largest * metric.scale);
        }
        const share = metric.unit === "%" ? (value: number) => value / limit : (value: number) => 0.5 + value / limit / 2;
        const stops = metric.unit === "%" ? oneSided : twoSided;
        ramp.style.background = `linear-gradient(to right, ${stops.map((rgb) => `rgb(${rgb.join()})`).join()})`;
        low!.textContent = read(metric.unit === "%" ? 0 : -limit, metric.unit);
        high!.textContent = read(limit, metric.unit);
        for (const [side, { canvas }] of sides.entries()) {
          canvas.ariaLabel = `${metric.name}, ${"AB"[side]}, for every push of the stick. The arrow keys choose a push.`;
          const image = new ImageData(mapWidth, mapWidth);
          for (let push = 0; push < mapWidth ** 2; push += 1) {
            const value = this.values[side]![push * stride + offset]! * metric.scale;
            image.data.set(Number.isFinite(value) ? colour(stops, share(value)) : letGo, 4 * push);
            image.data[4 * push + 3] = 255;
          }
          canvas.getContext("2d")!.putImageData(image, 0, 0);
        }
      },
      readers: sides.map(({ marker, reading }, side) => (push: Push) => {
        const { metric } = measure;
        const [column, row] = cellOf(push);
        const at = (row * mapWidth + column) * mapFields[shape].length + mapFields[shape].indexOf(metric.field);
        const text = read(this.values[side]![at]! * metric.scale, metric.unit);
        if (reading.textContent !== text) reading.textContent = text;
        marker.style.translate = `${(column / (mapWidth - 1)) * 100}cqw ${(row / (mapWidth - 1)) * 100}cqh`;
      }),
    };
    select.addEventListener("change", () => {
      measure.metric = all.find((metric) => metric.field === select.value)!;
      measure.draw();
      this.point();
    });
    this.measures.push(measure);
    return figure;
  }

  private square(figure: HTMLElement, name: string): { canvas: HTMLCanvasElement; marker: HTMLElement; reading: HTMLElement } {
    const side = document.createElement("div");
    side.innerHTML = `<p><b class="key ${name.toLowerCase()}">${name}</b><output></output></p><div class="square"><canvas width="${mapWidth}" height="${mapWidth}" tabindex="0" role="application"></canvas><i></i></div>`;
    figure.append(side);
    const canvas = side.querySelector("canvas")!;
    const show = (push: Push | undefined) => {
      this.pointed = push;
      this.point();
    };
    const point = (event: PointerEvent) => {
      const rect = canvas.getBoundingClientRect();
      const share = (value: number) => Math.min(1, Math.max(-1, 1 - 2 * value));
      show([share((event.clientY - rect.top) / rect.height), share((event.clientX - rect.left) / rect.width)]);
    };
    canvas.addEventListener("pointermove", point);
    canvas.addEventListener("pointerdown", point);
    canvas.addEventListener("pointerleave", () => show(undefined));
    canvas.addEventListener("blur", () => show(undefined));
    canvas.addEventListener("keydown", (event) => {
      const arrow = arrows[event.key];
      if (!arrow || event.ctrlKey || event.metaKey || event.altKey) return;
      event.preventDefault();
      const [column, row] = cellOf(this.pointed ?? [0, 0]);
      show([
        1 - cell(row + arrow[1] * arrowCells) / middle,
        1 - cell(column + arrow[0] * arrowCells) / middle,
      ]);
    });
    return { canvas, marker: side.querySelector("i")!, reading: side.querySelector("output")! };
  }
}
