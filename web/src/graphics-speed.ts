/**
 * How long the test picture may take, in ms, before a phone counts as too slow for the
 * realistic one. An estimate from a single laptop chip: the test takes it 4 ms, the
 * realistic picture with the least detail and pixels on a phone's screen 6 ms, and
 * `TOO_SLOW_FRAME_MS` in graphics.rs allows a frame 35 ms.
 */
const SLOW_PROBE_MS = 23;

// Holds the result in ms, then the browser that measured it.
const storageKey = "graphics-probe";

// Noise like the scene's, whose cost is mostly such arithmetic too.
const code = `
@vertex fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
  return vec4<f32>(vec2<f32>(vec2<u32>(index & 1u, index >> 1u)) * 4.0 - 1.0, 0.0, 1.0);
}
fn random(cell: vec2<i32>) -> f32 {
  var bits = (bitcast<u32>(cell.x) * 0x9e3779b9u) ^ (bitcast<u32>(cell.y) * 0x85ebca6bu);
  bits = (bits ^ (bits >> 15u)) * 0x2c1b3c6du;
  return f32((bits ^ (bits >> 12u)) & 0xffffu) / 65535.0;
}
@fragment fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
  var place = position.xy / 7.0;
  var sum = 0.0;
  for (var octave = 0; octave < 96; octave++) {
    let cell = vec2<i32>(floor(place));
    let f = fract(place) * fract(place) * (3.0 - 2.0 * fract(place));
    sum += mix(mix(random(cell), random(cell + vec2<i32>(1, 0)), f.x),
      mix(random(cell + vec2<i32>(0, 1)), random(cell + vec2<i32>(1, 1)), f.x), f.y);
    place = place * 1.07 + sum;
  }
  return vec4<f32>(fract(sum));
}`;

/** The fastest of some equal pictures, for a chip needs a moment to reach its full clock. */
async function probeMs(gpu: GPU): Promise<number> {
  const device = await (await gpu.requestAdapter())!.requestDevice();
  try {
    const module = device.createShaderModule({ code });
    const pipeline = await device.createRenderPipelineAsync({
      layout: "auto",
      vertex: { module },
      fragment: { module, targets: [{ format: "rgba8unorm" }] },
    });
    const RENDER_ATTACHMENT = 0x10; // TypeScript has only the type of GPUTextureUsage.
    const view = device.createTexture({ size: [512, 512], format: "rgba8unorm", usage: RENDER_ATTACHMENT }).createView();
    let fastestMs = Infinity;
    const startMs = performance.now();
    for (let picture = 0; picture < 3 || performance.now() - startMs < 200; picture += 1) {
      const encoder = device.createCommandEncoder();
      const pass = encoder.beginRenderPass({ colorAttachments: [{ view, loadOp: "clear", storeOp: "store" }] });
      pass.setPipeline(pipeline);
      pass.draw(3);
      pass.end();
      const submittedMs = performance.now();
      device.queue.submit([encoder.finish()]);
      await device.queue.onSubmittedWorkDone();
      fastestMs = Math.min(fastestMs, performance.now() - submittedMs);
    }
    return fastestMs;
  } finally {
    device.destroy();
  }
}

function remember(ms: number): void {
  try { localStorage.setItem(storageKey, `${ms} ${navigator.userAgent}`); } catch { /* The next visit measures again. */ }
}

/** Remembers a phone that turned out too slow for the realistic picture, whatever the probe said. */
export const rememberSlowGraphics = (): void => remember(Infinity);

/** What this browser measured before, in ms. */
function savedProbeMs(): number | undefined {
  try {
    const saved = localStorage.getItem(storageKey);
    if (saved?.endsWith(` ${navigator.userAgent}`)) return Number.parseFloat(saved);
  } catch { /* It is measured each visit. */ }
  return undefined;
}

/** Lets the next visit measure again. */
export function forgetGraphicsSpeed(): void {
  try { localStorage.removeItem(storageKey); } catch { /* Nothing was remembered. */ }
}

/**
 * Whether this phone is too slow for the realistic picture. It is measured on the first
 * visit, and again with every newer browser, which may be faster, with a small test: to
 * try the picture itself the browser would have to build its programs, which takes a slow
 * phone most of a minute.
 */
export async function hasSlowGraphics(gpu: GPU): Promise<boolean> {
  const savedMs = savedProbeMs();
  if (savedMs !== undefined) return savedMs > SLOW_PROBE_MS;
  try {
    const ms = await probeMs(gpu);
    remember(ms);
    return ms > SLOW_PROBE_MS;
  } catch {
    // The engine asks again and reports what is wrong.
    return false;
  }
}

/** What the test says now, and what the game goes by on a phone, for the benchmark's report. */
export async function describeGraphicsSpeed(gpu: GPU): Promise<{ slow: boolean; line: string }> {
  const ms = await probeMs(gpu), savedMs = savedProbeMs();
  const kept = savedMs === undefined ? "" : savedMs === Infinity ? "; the game found it too slow while playing" : `; the game measured ${savedMs.toFixed(1)} ms`;
  const slow = (savedMs ?? ms) > SLOW_PROBE_MS;
  return { slow, line: `${ms.toFixed(1)} ms${kept}; a phone would be ${slow ? "too slow" : "fast enough"} for the realistic picture (limit ${SLOW_PROBE_MS} ms)` };
}
