let sampler;

self.onmessage = async ({ data: { id, operation, rows, input } }) => {
  try {
    // Install the message handler before the WASM module suspends for initialization.
    const { sample_stick_map, sample_stick_replay } = await (sampler ??= import("browser/playground"));
    const values = rows.map(({ controller, wind_from_deg, true_wind_m_s, through_water_m_s }) => {
      const args = [controller, Number(wind_from_deg), Number(true_wind_m_s), Number(through_water_m_s)];
      return operation === "map" ? sample_stick_map(...args) : sample_stick_replay(...args, input);
    });
    self.postMessage({ id, values }, values.map(value => value.buffer));
  } catch (error) {
    self.postMessage({ id, error: error.message });
  }
};
