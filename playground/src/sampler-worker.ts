export type SampleRequest = {
  id: number;
  controllers: string[];
  windFromDegrees: number;
  windMS: number;
  speedMS: number;
  /** The input a replay holds; without one, every input is sampled at once. */
  input?: string;
};
export type SampleReply = { id: number; values?: Array<Float32Array | Float64Array>; error?: string };

self.onmessage = async ({ data }: MessageEvent<SampleRequest>) => {
  const { id, controllers, windFromDegrees, windMS, speedMS, input } = data;
  let reply: SampleReply;
  try {
    // Imported here so that messages sent while the WASM starts aren't lost.
    const { sample_stick_map, sample_stick_replay } = await import("browser/playground");
    reply = {
      id,
      values: controllers.map((controller) => input === undefined
        ? sample_stick_map(controller, windFromDegrees, windMS, speedMS)
        : sample_stick_replay(controller, windFromDegrees, windMS, speedMS, input)),
    };
  } catch (error) {
    reply = { id, error: error instanceof Error ? error.message : String(error) };
  }
  self.postMessage(reply);
};
