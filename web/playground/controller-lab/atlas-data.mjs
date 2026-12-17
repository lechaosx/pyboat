export const intentMetrics = {
  drive: { label: "Forward intent", unit: "", negative: "Reverse", positive: "Forward", limit: 1 },
  turn: { label: "Turn intent", unit: "", negative: "Right", positive: "Left", limit: 1 },
};

export const dinghyMetrics = {
  ...intentMetrics,
  total_forward_n: { label: "Net forward force", unit: "N", negative: "Sternward", positive: "Bowward" },
  total_lateral_n: { label: "Net lateral force", unit: "N", negative: "Starboard", positive: "Port" },
  total_yaw_nm: { label: "Net yaw moment", unit: "N·m", negative: "To starboard", positive: "To port" },
  sail_forward_n: { label: "Sail forward force", unit: "N", negative: "Sternward", positive: "Bowward" },
  sail_lateral_n: { label: "Sail lateral force", unit: "N", negative: "Starboard", positive: "Port" },
  sail_yaw_nm: { label: "Sail yaw moment", unit: "N·m", negative: "To starboard", positive: "To port" },
  rudder_target_deg: { label: "Rudder command", unit: "°", negative: "Negative rotation", positive: "Positive rotation" },
  rudder_load_pose_deg: { label: "Rudder load pose", unit: "°", negative: "Negative rotation", positive: "Positive rotation" },
  main_target_deg: { label: "Boom trim command", unit: "°", negative: "Negative rotation", positive: "Positive rotation" },
  main_motor_deg: { label: "Boom actuator target", unit: "°", negative: "Negative rotation", positive: "Positive rotation" },
  main_load_pose_deg: { label: "Boom load pose", unit: "°", negative: "Negative rotation", positive: "Positive rotation" },
  main_canvas: { label: "Target canvas", unit: "fraction", sequential: true, limit: 1 },
};

export const brigSails = { fore_yard: "Fore yard", main_yard: "Main yard", jib: "Jib", spanker: "Spanker" };

export function metricsFor(shape) {
  if (shape === "Dinghy") return dinghyMetrics;
  const metrics = Object.fromEntries(Object.entries(dinghyMetrics).filter(([field]) => !field.startsWith("main_")));
  for (const [prefix, sail] of Object.entries(brigSails)) {
    metrics[prefix + "_target_deg"] = { ...dinghyMetrics.main_target_deg, label: sail + " trim command" };
    metrics[prefix + "_load_pose_deg"] = { ...dinghyMetrics.main_load_pose_deg, label: sail + " load pose" };
    metrics[prefix + "_canvas"] = { ...dinghyMetrics.main_canvas, label: sail + " target canvas" };
  }
  return metrics;
}

export const signed = value => String(value).replace(/^-/, "−");

export function windName(value) {
  const bearing = Number(value);
  if (bearing === 0) return "0° · Headwind";
  if (Math.abs(bearing) === 180) return "180° · Following";
  const point = { 45: "bow", 90: "beam", 135: "quarter" }[Math.abs(bearing)];
  return `${bearing > 0 ? "+" : "−"}${Math.abs(bearing)}° · ${bearing > 0 ? "Port" : "Starboard"} ${point ?? ""}`.trim();
}

export function speedName(value) {
  return `${signed(value)} m/s${Number(value) < 0 ? " · astern" : Number(value) > 0 ? " · ahead" : " · at rest"}`;
}

export function indexAt(data, x, y) {
  return (data.halfWidth - y) * data.width + x + data.halfWidth;
}

export function scaleFor(metric, arrays) {
  if (metric.limit !== undefined) return metric.limit;
  let maximum = 0;
  for (const values of arrays) {
    for (const value of values ?? []) {
      if (Number.isFinite(value)) maximum = Math.max(maximum, Math.abs(value));
    }
  }
  if (!maximum) return 0;
  const exponent = 10 ** Math.floor(Math.log10(maximum));
  return [1, 2, 2.5, 5, 10].find(factor => maximum <= factor * exponent) * exponent;
}

const diverging = [[28, 72, 152], [121, 165, 211], [246, 245, 234], [220, 152, 64], [154, 52, 16]];
const sequential = [[246, 245, 234], [158, 194, 187], [76, 151, 149], [14, 97, 111], [8, 52, 77]];
export const missingColors = [[43, 48, 62], [104, 111, 130]];

export function colorAt(fraction, oneSided) {
  const stops = oneSided ? sequential : diverging;
  const position = Math.min(1, Math.max(0, fraction)) * (stops.length - 1);
  const index = Math.min(stops.length - 2, Math.floor(position));
  return stops[index].map((c, channel) => Math.round(c + (stops[index + 1][channel] - c) * (position - index)));
}

export function paint(data, values, limit, oneSided) {
  const rgba = new Uint8ClampedArray(data.width * data.height * 4);
  const palette = Array.from({ length: 1025 }, (_, i) => colorAt(i / 1024, oneSided));
  for (const [i, pixel] of data.pixels.entries()) {
    const value = values[i];
    const scaled = limit ? value / limit : 0;
    const fraction = oneSided ? scaled : (1 + scaled) / 2;
    const paletteIndex = Math.round(Math.min(1, Math.max(0, fraction)) * 1024);
    const color = Number.isFinite(value) ? palette[paletteIndex] : missingColors[(pixel.x_px + pixel.y_px) & 1];
    const offset = 4 * i;
    rgba.set(color, offset);
    rgba[offset + 3] = 255;
  }
  return rgba;
}

export function formatValue(value, unit, decimals = 5) {
  if (!Number.isFinite(value)) return "—";
  const number = value.toLocaleString("en-US", { maximumFractionDigits: decimals }).replace(/^-/, "−");
  return `${number}${unit && unit !== "°" ? ` ${unit}` : unit}`;
}

export function formatReadout(value, unit) {
  if (value === 0) return formatValue(0, unit);
  const magnitude = Math.abs(value);
  if ((unit === "N" || unit === "N·m") && magnitude >= 1_000) {
    return formatValue(value / 1_000, `k${unit}`, 3);
  }
  const decimals = unit === "" ? 6 : 3;
  if (magnitude < 0.5 * 10 ** -decimals) {
    return `${value.toExponential(2).replaceAll("-", "−")}${unit && unit !== "°" ? ` ${unit}` : unit}`;
  }
  return formatValue(value, unit, decimals);
}
