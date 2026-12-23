import { sample_playground_environment } from "browser/playground";

type Vector = [number, number];

export type Readings = { sunHeightDegrees: number; rows: Array<[name: string, value: string]> };

const compass = ["east", "north-east", "north", "north-west", "west", "south-west", "south", "south-east"];

function speed([x, y]: Vector): string {
  return `${Math.hypot(x, y).toFixed(1)} m/s`;
}

function bearing([x, y]: Vector): string {
  return compass[(Math.round(Math.atan2(y, x) / (Math.PI / 4)) + 8) % 8]!;
}

function above(degrees: number): string {
  return `${Math.abs(degrees).toFixed(0)}° ${degrees < 0 ? "below" : "up"}`;
}

export const sunHeight = (degrees: number) => `Sun ${above(degrees)}`;

export function readingsAt(
  worldSizeM: number, seed: bigint, tick: bigint, tickFraction: number, x: number, y: number,
): Readings {
  const sample = sample_playground_environment(worldSizeM, worldSizeM, seed, tick, tickFraction, x, y);
  const degrees = (sine: number) => Math.asin(sine) * 180 / Math.PI;
  const wind: Vector = [sample.wind_x_m_s, sample.wind_y_m_s];
  const current: Vector = [sample.current_x_m_s, sample.current_y_m_s];
  const readings: Readings = {
    sunHeightDegrees: degrees(sample.sun_z),
    rows: [
      ["Wind", `${speed(wind)} from the ${bearing([-wind[0], -wind[1]])}`],
      ["Water depth", sample.water_depth_m > 0 ? `${sample.water_depth_m.toFixed(1)} m` : "dry"],
      ["Waves", `${sample.significant_wave_height_m.toFixed(1)} m`],
      ["Tide", `${sample.water_height_m < 0 ? "−" : "+"}${Math.abs(sample.water_height_m).toFixed(1)} m`],
      ["Current", `${speed(current)} to the ${bearing(current)}`],
      ["Air / water", `${sample.surface_air_temperature_c.toFixed(0)} / ${sample.water_temperature_c.toFixed(0)} °C`],
      ["Rain", sample.rain_rate_mm_h > 0 ? `${sample.rain_rate_mm_h.toPrecision(2)} mm/h` : "none"],
      ["Sun", above(degrees(sample.sun_z))],
      ["Moon", above(degrees(sample.moon_z))],
    ],
  };
  sample.free();
  return readings;
}
