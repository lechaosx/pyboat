import {
  colorAt, formatReadout, indexAt, intentMetrics, metricsFor, paint, scaleFor, speedName, windName,
} from "./atlas-data.mjs";
import {
  axes, defaultPreset, fields, changeAxis, describe, fillAxis, fillPreset, presets, presetFor, serialize,
} from "../../../playground/src/controller-settings.ts";
import { controller_error } from "browser/playground";
import schemaUrl from "./schema.json?url&no-inline";
import { showReplays } from "./replays.mjs";
import { sample } from "./sampler-client.mjs";

const $ = id => document.getElementById(id);
const addButton = $("add-measurement");
const status = $("status");
const cache = new Map();
let sampling;
const measurements = [];
let scenarios = [];
let metrics;
let selected = { x: 0, y: 0 };

function setOptions(select, options, value) {
  select.replaceChildren(...options.map(([key, text]) => new Option(text, key)));
  if (options.some(([key]) => key === value)) select.value = value;
}

async function loadDataset() {
  const response = await fetch(schemaUrl);
  if (!response.ok) throw new Error("Couldn’t load the sampler schema");
  const schema = await response.json();
  const { width_px: width, height_px: height, half_width_px: halfWidth } = schema.grid;
  const pixels = Array.from({ length: width * height }, (_, i) => {
    const column = i % width;
    const x = column - halfWidth;
    const y = halfWidth - Math.floor(i / width);
    return { x_px: x, y_px: y, drive: y / halfWidth, turn: (halfWidth - column) / halfWidth };
  });
  return { schema, pixels, width, height, halfWidth };
}

async function sampleMap(data, row) {
  if (sampling) return;
  sampling = row;

  try {
    const [values] = await sample("map", [row]);
    if (values?.length !== data.pixels.length * row.fields.length) {
      throw new Error("The measurements do not match the sampler schema.");
    }

    cache.set(row.key, values);
    if (cache.size > 4) {
      const oldestUnused = [...cache.keys()].find(key => !scenarios.some(side => side.row.key === key));
      cache.delete(oldestUnused);
    }
  } catch (error) {
    sampling = undefined;
    if (!scenarios.some(side => side.row.key === row.key) ||
        measurements.every(({ field }) => field in intentMetrics)) {
      refreshMeasurements(data);
      return;
    }
    status.textContent = `Couldn’t compute controller maps. ${error.message}`;
    for (const { element, content } of measurements) {
      if (element.getAttribute("aria-busy") !== "true") continue;
      element.removeAttribute("aria-busy");
      content.hidden = true;
    }
    return;
  }
  sampling = undefined;
  refreshMeasurements(data);
}

function fieldValues(data, values, field) {
  if (field in intentMetrics) return Float32Array.from(data.pixels, pixel => pixel[field]);
  const fields = data.fields;
  const position = fields.indexOf(field);
  return Float32Array.from(data.pixels, (_, i) => values[i * fields.length + position]);
}

const selectorLabels = {

  wind_from_deg: "Wind from",
  true_wind_m_s: "True wind",
  through_water_m_s: "Through-water speed",
};

const selectorFormat = {

  wind_from_deg: windName,
  true_wind_m_s: value => `${value} m/s`,
  through_water_m_s: speedName,
};

function makePlot(name, data, container) {
  const card = $("card-template").content.firstElementChild.cloneNode(true);
  const grid = card.querySelector(".intent-grid");
  const canvas = card.querySelector("canvas");
  const crosshair = card.querySelector(".crosshair");
  card.querySelector("h3").textContent = name;
  grid.setAttribute("aria-label", `${name} intent map. Use arrow keys to inspect pixels or Home to return to center.`);
  container.append(card);

  function moveTo(event) {
    const rect = grid.getBoundingClientRect();
    const x = Math.floor((event.clientX - rect.left) / rect.width * data.width) - data.halfWidth;
    const y = data.halfWidth - Math.floor((event.clientY - rect.top) / rect.height * data.height);
    if (Math.abs(x) > data.halfWidth || Math.abs(y) > data.halfWidth) return;
    selected = { x, y };
    showProbe(data);
  }
  grid.addEventListener("pointermove", moveTo);
  grid.addEventListener("pointerdown", moveTo);
  grid.addEventListener("keydown", event => {
    const offset = { ArrowUp: [0, 1], ArrowDown: [0, -1], ArrowLeft: [-1, 0], ArrowRight: [1, 0], Home: [0, 0] }[event.key];
    if (!offset) return;
    event.preventDefault();
    const x = event.key === "Home" ? 0 : selected.x + offset[0];
    const y = event.key === "Home" ? 0 : selected.y + offset[1];
    if (Math.abs(x) <= data.halfWidth && Math.abs(y) <= data.halfWidth) {
      selected = { x, y };
      showProbe(data);
      $("probe-announcement").textContent =
        `${$("intent").textContent}. Selected value ${card.querySelector(".panel-reading").textContent}.`;
    }
  });
  return { card, canvas, crosshair, data, grid, name };
}

function setupComparison(data) {
  const shape = $("lab-shape");
  const setup = $("comparison-setup");
  const sides = ["A", "B"].map(name => ({
    name, controls: {}, settings: null, conditions: { wind_from_deg: "90", true_wind_m_s: "16", through_water_m_s: "2" },
  }));
  const links = {};
  const labels = {
    preset: "Preset", ...Object.fromEntries(fields.map(key => [key, axes[key][0]])), ...selectorLabels,
  };

  function update() {
    const hull = shape.value;
    const next = sides.map(({ name, controls, settings, conditions, description }) => {
      fillPreset(controls.preset, hull, settings);
      description.textContent = describe(hull, settings);
      for (const field of fields) {
        fillAxis(controls[field], field, settings, candidate => controller_error(serialize(hull, candidate)));
      }
      for (const [field, value] of Object.entries(conditions)) controls[field].value = value;
      const controller = serialize(hull, settings);
      const label = presets[hull][presetFor(hull, settings)]?.label ?? "Custom";
      return { name, row: { controller, label, hull, fields: data.fields, ...conditions,
        key: [controller, ...Object.values(conditions)].join("/") } };
    });
    const unlinked = [];
    for (const field of fields) {
      const link = links[field];
      const inactive = sides.find(side => side.controls[field].disabled);
      link.disabled = Boolean(inactive);
      link.parentElement.title = inactive ? inactive.name + " · " + inactive.controls[field].title : "";
      if (link.checked && (inactive || sides[0].settings[field] !== sides[1].settings[field])) {
        link.checked = false;
        unlinked.push(labels[field]);
      }
    }
    if (unlinked.length) $("link-hint").textContent = "Unlinked " + unlinked.join(", ") + ". Both controllers need compatible settings.";
    if (next.every(({ row }, i) => row.key === scenarios[i]?.row.key)) return;
    scenarios = next;
    showReplays(scenarios);
    refreshMeasurements(data);
  }

  function edit(index, field, value) {
    const side = sides[index], other = sides[1 - index];
    if (field in selectorLabels) {
      side.conditions[field] = value;
      if (links[field].checked) other.conditions[field] = value;
    } else {
      const proposed = field === "preset" ? presets[shape.value][value].settings : changeAxis(side.settings, field, value);
      if (links[field]?.checked) {
        const candidate = changeAxis(other.settings, field, value);
        const reason = controller_error(serialize(shape.value, candidate));
        if (reason) {
          $("link-hint").textContent = reason + " Unlink the setting or adjust the other controller first.";
          if (other.settings[field] !== side.settings[field]) links[field].checked = false;
          update();
          return;
        }
        other.settings = candidate;
      }
      side.settings = proposed;
    }
    $("link-hint").textContent = hint;
    update();
  }

  const hint = $("link-hint").textContent;
  for (const [field, title] of Object.entries(labels)) {
    const row = document.createElement("div");
    row.className = "setup-row";
    const fieldLabel = document.createElement("div");
    fieldLabel.className = "setup-field";
    fieldLabel.textContent = title;
    const label = document.createElement("label");
    label.className = "setup-link";
    if (field !== "preset") {
      const link = document.createElement("input");
      links[field] = link;
      link.type = "checkbox";
      link.setAttribute("aria-label", "Link " + title);
      link.setAttribute("aria-describedby", "link-hint");
      link.checked = field in selectorLabels;
      label.append(link);
      link.addEventListener("change", () => {
        if (link.checked) edit(0, field, sides[0].controls[field].value);
      });
    }
    const controls = sides.map((side, i) => {
      const select = document.createElement("select");
      select.setAttribute("aria-label", side.name + " " + title);
      side.controls[field] = select;
      select.addEventListener("change", () => edit(i, field, select.value));
      if (field in selectorLabels) {
        const choices = data.schema.conditions[field].map(String);
        setOptions(select, choices.map(key => [key, selectorFormat[field](key)]), side.conditions[field]);
      }
      if (field !== "preset") return select;
      const description = document.createElement("p");
      description.id = "controller-description-" + side.name.toLowerCase();
      description.setAttribute("aria-live", "polite");
      select.setAttribute("aria-describedby", description.id);
      side.description = description;
      const control = document.createElement("div");
      control.className = "setup-controller";
      control.append(select, description);
      return control;
    });
    row.append(fieldLabel, controls[0], label, controls[1]);
    setup.append(row);
  }

  function resetHull() {
    const hull = shape.value;
    const brig = hull === "Brig";
    data.fields = brig ? data.schema.brig_fields : data.schema.fields;
    metrics = metricsFor(hull);
    sides[0].settings = presets[hull][defaultPreset[hull]].settings;
    sides[1].settings = presets[hull][brig ? "transfer" : "strict"].settings;
    for (const axis of fields) links[axis].checked = false;
    const previous = measurements.map(m => m.field).filter(key => key in metrics);
    measurements.length = 0;
    $("measurement-rows").replaceChildren();
    const defaults = [brig ? "total_yaw_nm" : "main_canvas", "total_forward_n"];
    for (const key of new Set([...previous, ...defaults])) makeMeasurement(data, key);
    updateMeasurementOptions();
    $("link-hint").textContent = hint;
    update();
  }
  shape.addEventListener("change", resetHull);
  resetHull();
  setup.hidden = false;
  $("link-hint").hidden = false;
  $("comparison-results").hidden = false;
}

function nextMetric(used) {
  return ["total_yaw_nm", "total_forward_n", ...Object.keys(metrics)]
    .find(field => field in metrics && !used.has(field));
}

function makeMeasurement(data, field) {
  const element = $("measurement-template").content.firstElementChild.cloneNode(true);
  const control = element.querySelector("select");
  const remove = element.querySelector("button");
  const container = element.querySelector(".panels");
  const panels = ["A", "B", "B − A"].map(name => {
    const panel = makePlot(name, data, container);
    if (name !== "B − A") {
      const context = document.createElement("p");
      context.className = "card-context";
      panel.card.querySelector(".card-header").append(context);
      panel.context = context;
    }
    const reading = document.createElement("output");
    reading.className = "panel-reading";
    reading.setAttribute("aria-label", "Selected intent value");
    reading.setAttribute("aria-live", "off");
    const range = document.createElement("p");
    range.className = "panel-range";
    panel.card.append(reading, range);
    return { ...panel, reading, range };
  });
  const measurement = {
    element, control, remove, field, panels,
    sharedScale: element.querySelector(".shared-scale"),
    differenceScale: element.querySelector(".difference-scale"),
    content: element.querySelector(".measurement-content"),
  };
  measurements.push(measurement);
  $("measurement-rows").append(element);
  control.addEventListener("change", () => {
    measurement.field = control.value;
    updateMeasurementOptions();
    refreshMeasurements(data);
  });
  remove.addEventListener("click", () => {
    const index = measurements.indexOf(measurement);
    measurements.splice(index, 1);
    element.remove();
    updateMeasurementOptions();
    (measurements[index] ?? measurements[index - 1]).control.focus();
    refreshMeasurements(data);
  });
  return measurement;
}

function updateMeasurementOptions() {
  const used = new Set(measurements.map(({ field }) => field));
  for (const { element, field, control, remove } of measurements) {
    const options = Object.entries(metrics).filter(([key]) => key === field || !used.has(key));
    setOptions(control, options.map(([key, metric]) => [key, metric.label]), field);
    element.setAttribute("aria-label", metrics[field].label);
    remove.setAttribute("aria-label", `Remove ${metrics[field].label}`);
    remove.disabled = measurements.length === 1;
  }
  addButton.disabled = used.size === Object.keys(metrics).length;
}

function draw(panel, limit, metric) {
  panel.canvas.width = panel.data.width;
  panel.canvas.height = panel.data.height;
  const rgba = paint(panel.data, panel.values, limit, metric.sequential);
  const context = panel.canvas.getContext("2d");
  context.putImageData(new ImageData(rgba, panel.data.width, panel.data.height), 0, 0);
  if (!panel.range) return;
  let min = Infinity;
  let max = -Infinity;
  for (const value of panel.values) {
    if (Number.isFinite(value)) {
      min = Math.min(min, value);
      max = Math.max(max, value);
    }
  }
  panel.range.textContent = min === Infinity ? "No finite values" : `${formatReadout(min, metric.unit)} to ${formatReadout(max, metric.unit)}`;
}

function colorLegend(legend, metric, limit) {
  const colors = [0, .25, .5, .75, 1].map(fraction => `rgb(${colorAt(fraction, metric.sequential).join(",")})`);
  legend.querySelector(".ramp").style.background = `linear-gradient(to right, ${colors.join(", ")})`;
  const values = metric.sequential ? [0, limit / 2, limit] : [-limit, 0, limit];
  const labels = metric.sequential || !limit ? ["", "", ""] : [metric.negative, "", metric.positive];
  legend.querySelector(".ticks").replaceChildren(...values.map((value, i) => {
    const span = document.createElement("span");
    span.textContent = limit === 0 && i !== 1 ? "" : `${formatReadout(value, metric.unit)}${labels[i] ? ` · ${labels[i]}` : ""}`;
    return span;
  }));
}

function showProbe(data) {
  const { x, y } = selected;
  const index = indexAt(data, x, y);
  const { drive, turn } = data.pixels[index];
  const intents = `Forward ${formatReadout(drive, "")} · Turn ${formatReadout(turn, "")}`;
  $("intent").textContent = intents;
  const visible = [];
  for (const { field, panels, rendered } of measurements) {
    if (rendered?.scenarios !== scenarios || rendered.field !== field) continue;
    for (const { reading, values } of panels) {
      const value = values[index];
      reading.textContent = Number.isFinite(value) ? formatReadout(value, metrics[field].unit)
        : field.endsWith("_target_deg") ? "Released or no angle command" : "Unavailable";
    }
    visible.push(...panels);
  }
  for (const { crosshair: marker } of visible) {
    marker.hidden = false;
    marker.style.left = `${(x + data.halfWidth + 0.5) / data.width * 100}%`;
    marker.style.top = `${(-y + data.halfWidth + 0.5) / data.height * 100}%`;
  }
}

function refreshMeasurements(data) {
  const settings = scenarios;
  const missing = settings.find(({ row }) => !cache.has(row.key));
  let needsMap = false;
  for (const measurement of measurements) {
    const { field, panels, sharedScale, differenceScale, element, content, rendered } = measurement;
    content.hidden = false;
    if (rendered?.scenarios === settings && rendered.field === field) {
      element.removeAttribute("aria-busy");
      continue;
    }
    if (missing && !(field in intentMetrics)) {
      needsMap = true;
      element.setAttribute("aria-busy", "true");
      continue;
    }

    const metric = metrics[field];
    const values = settings.map(({ row }) => fieldValues(data, cache.get(row.key), field));
    const limit = scaleFor(metric, values);
    for (const [i, { row }] of settings.entries()) {
      const panel = panels[i];
      panel.context.textContent = row.label;
      panel.values = values[i];
      draw(panel, limit, metric);
    }
    const difference = panels[2];
    difference.values = Float64Array.from(values[1], (value, index) => value - values[0][index]);
    const deltaMetric = { unit: metric.unit, negative: "B lower", positive: "B higher" };
    const deltaLimit = scaleFor(deltaMetric, [difference.values]);
    draw(difference, deltaLimit, deltaMetric);
    colorLegend(sharedScale, metric, limit);
    colorLegend(differenceScale, deltaMetric, deltaLimit);
    for (const { grid, name } of panels) {
      grid.setAttribute("aria-label", `${name} ${metric.label} intent map. Use arrow keys to inspect pixels or Home to return to center.`);
    }
    measurement.rendered = { field, scenarios: settings };
    element.removeAttribute("aria-busy");
  }
  showProbe(data);
  status.textContent = needsMap ? "Computing controller maps…" : "";
  if (needsMap) sampleMap(data, missing.row);
}

try {
  const data = await loadDataset();
  $("sampler-schema").href = schemaUrl;
  setupComparison(data);
  addButton.addEventListener("click", () => {
    const field = nextMetric(new Set(measurements.map(({ field }) => field)));
    const measurement = makeMeasurement(data, field);
    updateMeasurementOptions();
    measurement.control.focus();
    refreshMeasurements(data);
  });
} catch (error) {
  status.textContent = error.message;
}
