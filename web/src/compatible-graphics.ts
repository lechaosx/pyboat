/**
 * Whether the browser offers only WebGPU's compatibility mode, as Chrome 146 and
 * newer do on many phones without a recent Vulkan driver. Only the simple picture
 * keeps to its rules. If so, whoever asks for an adapter from then on gets one of
 * that mode, because wgpu can't ask for it (https://github.com/gfx-rs/wgpu/issues/8124).
 */
export async function onlyCompatibleGraphics(gpu: GPU): Promise<boolean> {
  try {
    if (await gpu.requestAdapter()) return false;
    const requestCompatible = gpu.requestAdapter.bind(gpu, { featureLevel: "compatibility" } as GPURequestAdapterOptions);
    const adapter = await requestCompatible();
    // A browser whose graphics process fails during the first request answers it
    // with none, and the second with an adapter that can do everything.
    if (!adapter || adapter.features.has("core-features-and-limits")) return false;
    gpu.requestAdapter = requestCompatible;
    return true;
  } catch {
    // The engine asks again and reports what is wrong.
    return false;
  }
}
