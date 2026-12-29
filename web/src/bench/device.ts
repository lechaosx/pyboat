import type { Report } from "./report";

/**
 * What WebGPU promises on every adapter without compatibility mode, and what the
 * game's engine asks for.
 */
const NEEDED: Partial<Record<keyof GPUSupportedLimits, number>> = {
  maxTextureDimension2D: 8192, maxTextureArrayLayers: 256, maxBindGroups: 4, maxBindingsPerBindGroup: 1000,
  maxSampledTexturesPerShaderStage: 16, maxSamplersPerShaderStage: 16, maxStorageBuffersPerShaderStage: 8, maxStorageTexturesPerShaderStage: 4,
  maxUniformBuffersPerShaderStage: 12, maxUniformBufferBindingSize: 65536, maxStorageBufferBindingSize: 134217728, maxBufferSize: 268435456,
  maxVertexBuffers: 8, maxVertexAttributes: 16, maxInterStageShaderVariables: 16, maxColorAttachments: 8, maxColorAttachmentBytesPerSample: 32,
  maxComputeWorkgroupStorageSize: 16384, maxComputeInvocationsPerWorkgroup: 256, maxComputeWorkgroupSizeX: 256, maxComputeWorkgroupSizeY: 256,
  maxComputeWorkgroupSizeZ: 64, maxComputeWorkgroupsPerDimension: 65535,
};

type Unlisted = Record<string, never> & {
  deviceMemory?: number;
  connection?: { type?: string; effectiveType?: string; rtt?: number; downlink?: number; saveData?: boolean };
  userAgentData?: { getHighEntropyValues(names: string[]): Promise<Record<string, unknown>> };
  getBattery?(): Promise<{ level: number; charging: boolean }>;
};
const unlisted = navigator as unknown as Unlisted;

export async function battery(): Promise<string> {
  try {
    const { level, charging } = await unlisted.getBattery!();
    return `${Math.round(level * 100)}%${charging ? ", charging" : ""}`;
  } catch { return "not told"; }
}

function describe(adapter: GPUAdapter): string[] {
  const { vendor, architecture, device, description, subgroupMinSize, subgroupMaxSize } = adapter.info;
  const limits: string[] = [], short: string[] = [];
  for (const name in adapter.limits) {
    const value = adapter.limits[name as keyof GPUSupportedLimits] as unknown;
    if (typeof value !== "number") continue;
    limits.push(`${name} ${value}`);
    const needed = NEEDED[name as keyof GPUSupportedLimits];
    if (needed !== undefined && value < needed) short.push(`${name} ${value} of ${needed}`);
  }
  return [
    `  ${[vendor, architecture, device, description].filter(Boolean).join(" · ") || "unnamed"}; subgroups ${subgroupMinSize}–${subgroupMaxSize}`,
    `  below what the game asks for: ${short.join(", ") || "nothing"}`,
    `  features: ${[...adapter.features].join(", ") || "none"}`,
    `  limits: ${limits.join(", ")}`,
  ];
}

/** What WebGL calls the graphics chip, which says why WebGPU has none. */
function webgl(): string {
  const canvas = document.createElement("canvas");
  for (const name of ["webgl2", "webgl"] as const) {
    const context = canvas.getContext(name) as WebGLRenderingContext | null;
    if (!context) continue;
    const names = context.getExtension("WEBGL_debug_renderer_info");
    const renderer = context.getParameter(names?.UNMASKED_RENDERER_WEBGL ?? context.RENDERER) as string;
    context.getExtension("WEBGL_lose_context")?.loseContext();
    return `${name}, ${renderer}`;
  }
  return "none";
}

export interface Adapters { usual?: GPUAdapter | undefined; compatible?: GPUAdapter | undefined }

/** Reports what the browser tells about the device, and returns the adapter the game would get or, without one, the next best. */
export async function describeDevice(report: Report): Promise<Adapters> {
  const media = (query: string): boolean => matchMedia(`(${query})`).matches;
  const details = await unlisted.userAgentData?.getHighEntropyValues(["model", "platform", "platformVersion", "architecture", "bitness", "fullVersionList"]).catch(() => undefined);
  const { connection } = unlisted, store = await navigator.storage?.estimate().catch(() => undefined);
  report.section("Device",
    `browser: ${navigator.userAgent}`,
    details && `as it describes itself: ${JSON.stringify(details)}`,
    `processor threads: ${navigator.hardwareConcurrency}, memory: ${unlisted.deviceMemory ?? "not told"} GB (rounded down, at most 8 to 32; Brave makes both up)`,
    `screen: ${screen.width} × ${screen.height} at ${devicePixelRatio} pixels each, window ${innerWidth} × ${innerHeight}, touch ${media("pointer: coarse")}, HDR ${media("dynamic-range: high")}`,
    `battery: ${await battery()}`,
    `network: ${connection ? JSON.stringify({ type: connection.type, effectiveType: connection.effectiveType, rtt: connection.rtt, downlink: connection.downlink, saveData: connection.saveData }) : "not told"}`,
    store && `kept by this site: ${megabytes(store.usage ?? 0)} of ${megabytes(store.quota ?? 0)} (without the browser's own store of downloads and shaders)`,
    `secure page: ${isSecureContext}, WebGPU: ${"gpu" in navigator}, WebTransport: ${"WebTransport" in window}, WebGL: ${webgl()}`,
  );

  if (!navigator.gpu) {
    report.section("Graphics adapter", "this browser has no WebGPU");
    return {};
  }
  const lines: (string | undefined)[] = [];
  const ask = async (title: string, options?: GPURequestAdapterOptions & { featureLevel?: string }): Promise<GPUAdapter | undefined> => {
    const fromMs = performance.now();
    const adapter = await navigator.gpu.requestAdapter(options).catch((error: unknown) => { lines.push(`${title}: ${error}`); });
    lines.push(`${title}: ${adapter ? "yes" : "none"}, after ${Math.round(performance.now() - fromMs)} ms`, ...adapter ? describe(adapter) : []);
    return adapter ?? undefined;
  };
  let usual = await ask("as the game asks"), compatible: GPUAdapter | undefined;
  if (!usual) {
    await new Promise(done => setTimeout(done, 1000));
    usual = await ask("the same a second later");
  }
  if (!usual) {
    await ask("low power", { powerPreference: "low-power" });
    compatible = await ask("compatibility mode", { featureLevel: "compatibility" });
    await ask("software", { forceFallbackAdapter: true });
  }
  report.section("Graphics adapter", ...lines);
  return { usual, compatible };
}

export const megabytes = (bytes: number): string => `${(bytes / 1e6).toFixed(bytes < 1e7 ? 1 : 0)} MB`;
