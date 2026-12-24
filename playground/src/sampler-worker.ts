/** Whole degrees from the bow, to port positive, and whole metres per second. */
export type Conditions = { windFromDegrees: number; windMS: number; speedMS: number };
export type SampleRequest = {
  id: number;
  controllers: string[];
  /** Those of each controller. */
  conditions: Conditions[];
  /** The input a replay holds; without one, every input is sampled at once. */
  input?: string;
};
export type SampleReply = { id: number; values?: Array<Float32Array | Float64Array>; error?: string };

self.onmessage = async ({ data }: MessageEvent<SampleRequest>) => {
  const { id, controllers, conditions, input } = data;
  let reply: SampleReply;
  try {
    // Imported here so that messages sent while the WASM starts aren't lost.
    const { sample_stick_map, sample_stick_replay } = await import("browser/playground");
    reply = {
      id,
      values: controllers.map((controller, side) => {
        const { windFromDegrees, windMS, speedMS } = conditions[side]!;
        return input === undefined
          ? sample_stick_map(controller, windFromDegrees, windMS, speedMS)
          : sample_stick_replay(controller, windFromDegrees, windMS, speedMS, input);
      }),
    };
  } catch (error) {
    reply = { id, error: error instanceof Error ? error.message : String(error) };
  }
  self.postMessage(reply);
};
