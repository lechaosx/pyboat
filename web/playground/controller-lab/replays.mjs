import { brigSails, formatValue, signed } from "./atlas-data.mjs";
import { presets, serialize } from "../../../playground/src/controller-settings.ts";
import { sample } from "./sampler-client.mjs";

const $ = id => document.getElementById(id);
const scenario = $("replay-scenario");
const run = $("replay-run");
const input = $("replay-input");
const cursor = $("replay-cursor");
const charts = $("replay-charts");
const scrubber = $("replay-scrub");
const status = $("replay-status");
const svgNS = "http://www.w3.org/2000/svg";
const inputLabels = {
  stick_left: "World stick · left (−1, 0)",
  stick_partial_up_left: "World stick · forward-left (−0.75, +0.5)",
  keyboard_left: "Keyboard · full left",
  keyboard_full_ahead_left: "Keyboard · full ahead and full left",
  keyboard_ahead_then_astern_at_10s: "Keyboard · ahead, full astern at 10 s",
};
const seriesColors = ["#155489", "#a84b17"];
const motionMetrics = [
  { label: "Heading change", unit: "°", positive: "positive to port" },
  { label: "Forward speed", unit: "m/s", positive: "positive toward bow" },
  { label: "Sideways drift", unit: "m", positive: "positive to port of the starting heading" },

];
function traceMetricsFor(hull) {
  const sails = hull === "Brig" ? Object.values(brigSails) : ["Boom"];
  return [...motionMetrics, ...sails.flatMap(name => [
    { label: name + " angle", unit: "°", positive: "positive rotation" },
    { label: name === "Boom" ? "Exposed canvas" : name + " canvas", unit: "fraction", positive: "one is full sail" },
  ])];
}

let panels = [];
let requested;
let running = false;
let rendered = [];

function svg(tag, attributes = {}, text) {
  const element = document.createElementNS(svgNS, tag);
  for (const [key, value] of Object.entries(attributes)) element.setAttribute(key, value);
  if (text !== undefined) element.textContent = text;
  return element;
}

function traceDomain(runs, index, unit) {
  const end = runs[0].points.at(-1).time;
  const values = runs.flatMap(({ points }) => points.map(point => point.values[index]));
  const lower = Math.min(0, ...values);
  const upper = Math.max(0, ...values);
  const spread = Math.max(unit === "°" ? 0.1 : 0.001, upper - lower);
  const magnitude = 10 ** Math.floor(Math.log10(spread / 4));
  const step = [1, 2, 2.5, 5, 10].find(factor => spread / 4 <= factor * magnitude) * magnitude;
  const min = Math.floor(lower / step) * step;
  const max = Math.max(min + step, Math.ceil(upper / step) * step);
  return { end, min, max, step };
}

function plot(runs, metric, index) {
  const graph = svg("svg", { viewBox: "0 0 570 222", role: "img", "aria-label": `${metric.label} over elapsed seconds, ${metric.positive}` });
  const { x, y, width, height } = { x: 65, y: 42, width: 485, height: 141 };
  const { end, min, max, step } = traceDomain(runs, index, metric.unit);
  const gx = time => x + time * width / end;
  const gy = value => y + (max - value) * height / (max - min);
  graph.append(svg("text", { x: 17, y: 23, "font-size": 15, fill: "#132933", "font-weight": 650 }, `${metric.label} (${metric.unit})`));
  for (let i = 0; i <= 4; i++) {
    const time = i * end / 4;
    graph.append(svg("line", { x1: gx(time), x2: gx(time), y1: y, y2: y + height, stroke: "#e4e9e6" }));
    graph.append(svg("text", { x: gx(time), y: y + height + 20, "text-anchor": "middle", "font-size": 11, fill: "#50636a" }, `${formatValue(time, "")} s`));
  }
  const ticks = Math.round((max - min) / step);
  const decimals = Math.max(3, 1 - Math.floor(Math.log10(step)));
  for (let i = 0; i <= ticks; i++) {
    const value = min + i * step;
    const zero = Math.abs(value) < 1e-10;
    graph.append(svg("line", { x1: x, x2: x + width, y1: gy(value), y2: gy(value), stroke: zero ? "#9ba9a5" : "#e4e9e6" }));
    graph.append(svg("text", { x: x - 8, y: gy(value) + 4, "text-anchor": "end", "font-size": 11, fill: "#50636a" }, formatValue(value, "", decimals)));
  }
  for (const { points, color } of runs) {
    graph.append(svg("polyline", {
      points: points.map(point => `${gx(point.time)},${gy(point.values[index])}`).join(" "),
      fill: "none", stroke: color, "stroke-width": 2.15, "stroke-linejoin": "round",
    }));
  }
  const scrub = svg("line", { y1: y, y2: y + height, stroke: "#344c57", "stroke-dasharray": "3 2" });
  const marks = runs.map(({ color }) => svg("circle", { r: 4, fill: color, stroke: "white", "stroke-width": 1 }));
  graph.append(scrub, ...marks);
  const figure = document.createElement("figure");
  const caption = document.createElement("figcaption");
  figure.append(graph, caption);
  charts.append(figure);
  return { runs, gx, gy, scrub, marks, caption, index, unit: metric.unit };
}

function scrubToTime() {
  const i = Number(cursor.value);
  const time = rendered[0].runs[0].points[i].time;
  $("replay-time").textContent = `${time} s`;
  cursor.setAttribute("aria-valuetext", `${time} ${time === 1 ? "second" : "seconds"}`);
  for (const { runs, gx, gy, scrub, marks, caption, index, unit } of rendered) {
    scrub.setAttribute("x1", gx(time));
    scrub.setAttribute("x2", gx(time));
    caption.replaceChildren(...runs.map(({ points, color, name, controllerLabel }, j) => {
      const sample = points[i];
      const value = sample.values[index];
      marks[j].setAttribute("cx", gx(sample.time));
      marks[j].setAttribute("cy", gy(value));
      const reading = document.createElement("span");
      reading.style.color = color;
      reading.textContent = `${j ? " / " : ""}${[name, controllerLabel, formatValue(value, unit, 2)].filter(Boolean).join(" ")}`;
      return reading;
    }));
  }
}

function resetReplay() {
  requested = undefined;
  rendered = [];
  charts.replaceChildren();
  scrubber.hidden = true;
  status.textContent = "";
  cursor.value = "0";
}

function chooseInputs() {
  resetReplay();
  const preset = scenario.value === "dinghy-beam-left";
  $("replay-input-control").hidden = preset;
  input.disabled = !panels.length;
  run.disabled = !preset && !panels.length;
  if (preset) return;

  const choices = Object.entries(inputLabels);
  const previous = input.value;
  input.replaceChildren(...choices.map(([key, label]) => new Option(label, key)));
  if (choices.some(([key]) => key === previous)) input.value = previous;
}

export function showReplays(nextPanels) {
  if (panels[0]?.row.hull !== nextPanels[0].row.hull) {
    scenario.value = "comparison";
    scenario.options[1].textContent = nextPanels[0].row.hull + " · port beam, full left";
  }
  panels = nextPanels;
  if (scenario.value === "comparison") chooseInputs();
}

function replaySetup() {
  if (scenario.value === "comparison") return { configurations: panels, key: input.value };

  const hull = panels[0].row.hull;
  const configurations = ["angle-canvas", hull === "Brig" ? "priority" : "strict"].map(id => {
    const { label, settings } = presets[hull][id];
    return { name: "", row: { hull, label, controller: serialize(hull, settings),
      wind_from_deg: 90, true_wind_m_s: 6, through_water_m_s: 0 } };
  });
  return { configurations, key: "stick_left" };
}

function conditionsText(configurations) {
  const descriptions = configurations.map(({ row }) => {
    const { wind_from_deg: bearing, true_wind_m_s: wind, through_water_m_s: speed } = row;
    const degrees = `${Number(bearing) > 0 ? "+" : ""}${signed(bearing)}°`;
    return `${wind} m/s wind from ${degrees}, start at ${signed(speed)} m/s`;
  });
  if (descriptions.every(description => description === descriptions[0])) return descriptions[0];
  return descriptions.map((description, i) => `${configurations[i].name} · ${description}`).join(" / ");
}

function plotReplay(configurations, key, values) {
  const traceMetrics = traceMetricsFor(configurations[0].row.hull);
  const width = traceMetrics.length + 1;
  if (values.length !== configurations.length || values.some(trace =>
    trace.length !== 97 * width || !trace.every(Number.isFinite))) {
    throw new Error("The time samples do not match the replay.");
  }
  const runs = configurations.map(({ name, row }, i) => ({
    name,
    controllerLabel: row.label,
    color: seriesColors[i],
    points: Array.from({ length: values[i].length / width }, (_, point) => {
      const offset = point * width;
      return { time: values[i][offset], values: values[i].subarray(offset + 1, offset + width) };
    }),
  }));
  rendered = traceMetrics.map((metric, i) => plot(runs, metric, i));
  cursor.max = String(runs[0].points.length - 1);
  scrubber.hidden = false;
  scrubToTime();
  status.textContent = `${conditionsText(configurations)}. ${inputLabels[key]}.`;
}

async function runReplay() {
  if (running) return;
  running = true;
  while (requested) {
    const request = requested;
    const { configurations, key } = request;
    try {
      const values = await sample("replay", configurations.map(({ row }) => row), key);
      if (requested === request) plotReplay(configurations, key, values);
    } catch (error) {
      if (requested === request) status.textContent = `Couldn’t run the replay. ${error.message}`;
    }
    if (requested === request) {
      requested = undefined;
      run.disabled = false;
    }
  }
  running = false;
}

run.addEventListener("click", () => {
  resetReplay();
  requested = replaySetup();
  run.disabled = true;
  status.textContent = "Running replay…";
  runReplay();
});
scenario.addEventListener("change", chooseInputs);
input.addEventListener("change", () => {
  resetReplay();
  run.disabled = false;
});
cursor.addEventListener("input", scrubToTime);
