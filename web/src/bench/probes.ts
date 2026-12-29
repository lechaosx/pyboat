/**
 * Watches from outside what the game's engine asks of WebGPU, so that the page
 * measures the very engine that players run. Install it before the engine loads,
 * because the engine keeps some of these functions.
 */
import type { Frame } from "./frames";

export interface Build { name: string; startMs: number; endMs?: number }
export interface PassTime { name: string; ms: number }

/** Only what `measure` turns on costs a frame more than a few microseconds. */
export const probes = {
  adapterMs: [] as number[],
  deviceMs: [] as number[],
  builds: [] as Build[],
  /** Bytes the engine asked for and hasn't given back itself. */
  graphicsBytes: 0,
  /** Asks for a device that can time passes. The browser then doesn't find the shaders it built for the game. */
  withTimestamps: false,
  timePasses: false,
  /** Each finished frame's passes. */
  passTimes: [] as PassTime[][],
  /** Changes every shader's program in nothing but a number that nobody reads, so that the browser can't have kept it. */
  freshShaders: false,
  frame: undefined as Partial<Frame> | undefined,
  /** Settles when the chip has finished what was submitted last. */
  submitted: undefined as Promise<void> | undefined,
};

type Method = (...parameters: any[]) => any;
type MethodOf<T, K extends keyof T> = Extract<T[K], Method>;
/** Puts `around` in the place of a method; it gets the object and the method itself. */
function wrap<T, K extends keyof T>(
  type: { prototype: T }, name: K,
  around: (self: T, original: MethodOf<T, K>, ...parameters: Parameters<MethodOf<T, K>>) => ReturnType<MethodOf<T, K>>,
): void {
  const original = type.prototype[name] as MethodOf<T, K>;
  type.prototype[name] = function (this: T, ...parameters: Parameters<MethodOf<T, K>>) { return around(this, original, ...parameters); } as T[K];
}

// Not in TypeScript's own declarations.
declare const GPUBufferUsage: Record<"QUERY_RESOLVE" | "COPY_SRC" | "COPY_DST" | "MAP_READ", number>;
declare const GPUMapMode: Record<"READ", number>;

const now = (): number => performance.now();

function textureBytes({ size, format, mipLevelCount = 1, sampleCount = 1 }: GPUTextureDescriptor): number {
  const [width = 1, height = 1, layers = 1] = Symbol.iterator in size ? [...size] : [size.width, size.height, size.depthOrArrayLayers];
  const channels = /^(rgba|bgra|rg|r)(8|16|32)/.exec(format);
  const texel = channels ? channels[1]!.length * Number(channels[2]) / 8 : format === "depth16unorm" ? 2 : 4;
  let bytes = 0;
  for (let level = 0; level < mipLevelCount; level += 1) bytes += Math.max(1, width >> level) * Math.max(1, height >> level) * layers * texel * sampleCount;
  return bytes;
}

const PASSES_TIMED = 64;
interface Stopwatch { set: GPUQuerySet; resolved: GPUBuffer; read: GPUBuffer; names: string[]; busy: boolean }

export function installProbes(): void {
  wrap(GPU, "requestAdapter", async (self, ask, options) => {
    const startMs = now(), adapter = await ask.call(self, options);
    probes.adapterMs = [startMs, now()];
    return adapter;
  });
  wrap(GPUAdapter, "requestDevice", async (self, ask, descriptor) => {
    const startMs = now();
    const device = await ask.call(self, probes.withTimestamps ? { ...descriptor, requiredFeatures: [...descriptor?.requiredFeatures ?? [], "timestamp-query"] } : descriptor);
    probes.deviceMs = [startMs, now()];
    return device;
  });
  wrap(GPUDevice, "createShaderModule", (self, create, descriptor) => {
    if (!probes.freshShaders) return create.call(self, descriptor);
    const number = Math.floor(Math.random() * 2 ** 32);
    const code = descriptor.code.replace(/@(?:vertex|fragment|compute)\b[^{;]*\{/g, `$& bench_unread = ${number}u;`);
    return create.call(self, { ...descriptor, code: `${code}\nvar<private> bench_unread: u32;` });
  });
  const build = <D extends GPUObjectDescriptorBase, P>(name: string, descriptor: D, start: () => Promise<P>): Promise<P> => {
    const made: Build = { name: descriptor.label && descriptor.label !== name ? `${descriptor.label} (${name})` : name, startMs: now() };
    probes.builds.push(made);
    const pipeline = start();
    void pipeline.then(() => { made.endMs = now(); }, () => {});
    return pipeline;
  };
  wrap(GPUDevice, "createRenderPipelineAsync", (self, create, descriptor) => build(descriptor.fragment?.entryPoint ?? "depth", descriptor, () => create.call(self, descriptor)));
  wrap(GPUDevice, "createComputePipelineAsync", (self, create, descriptor) => build(descriptor.compute.entryPoint ?? "compute", descriptor, () => create.call(self, descriptor)));

  const sizes = new WeakMap<object, number>();
  const count = <T extends object>(made: T, bytes: number): T => {
    sizes.set(made, bytes);
    probes.graphicsBytes += bytes;
    return made;
  };
  wrap(GPUDevice, "createBuffer", (self, create, descriptor) => count(create.call(self, descriptor), descriptor.size));
  wrap(GPUDevice, "createTexture", (self, create, descriptor) => count(create.call(self, descriptor), textureBytes(descriptor)));
  for (const type of [GPUBuffer, GPUTexture] as { prototype: GPUBuffer | GPUTexture }[]) wrap(type, "destroy", (self, destroy) => {
    probes.graphicsBytes -= sizes.get(self) ?? 0;
    sizes.delete(self);
    destroy.call(self);
  });

  wrap(GPUCanvasContext, "getCurrentTexture", (self, get) => {
    if (probes.frame) probes.frame.pictureMs ??= now();
    return get.call(self);
  });
  const devices = new WeakMap<GPUCommandEncoder, GPUDevice>();
  wrap(GPUDevice, "createCommandEncoder", (self, create, descriptor) => {
    if (probes.frame?.pictureMs !== undefined) probes.frame.encodeMs ??= now();
    const encoder = create.call(self, descriptor);
    devices.set(encoder, self);
    return encoder;
  });

  const stopwatches: Stopwatch[] = [];
  const running = new WeakMap<GPUCommandEncoder | GPUCommandBuffer, Stopwatch>();
  const stopwatch = (encoder: GPUCommandEncoder): Stopwatch | undefined => {
    if (!probes.timePasses) return;
    let free = running.get(encoder) ?? stopwatches.find(({ busy }) => !busy);
    if (!free && stopwatches.length < 4) {
      const device = devices.get(encoder)!, size = PASSES_TIMED * 16;
      free = {
        set: device.createQuerySet({ type: "timestamp", count: 2 * PASSES_TIMED }),
        resolved: device.createBuffer({ size, usage: GPUBufferUsage.QUERY_RESOLVE | GPUBufferUsage.COPY_SRC }),
        read: device.createBuffer({ size, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ }),
        names: [], busy: false,
      };
      stopwatches.push(free);
    }
    if (!free || free.names.length === PASSES_TIMED) return;
    if (!running.has(encoder)) Object.assign(free, { busy: true, names: [] });
    running.set(encoder, free);
    return free;
  };
  for (const name of ["beginRenderPass", "beginComputePass"] as const) wrap(GPUCommandEncoder, name, (self, begin: Method, descriptor?: GPUComputePassDescriptor | GPURenderPassDescriptor) => {
    const watch = stopwatch(self);
    if (watch) {
      const first = 2 * (watch.names.push(descriptor?.label || "unnamed") - 1);
      descriptor = { ...descriptor, timestampWrites: { querySet: watch.set, beginningOfPassWriteIndex: first, endOfPassWriteIndex: first + 1 } };
    }
    return begin.call(self, descriptor);
  });

  wrap(GPUCommandEncoder, "finish", (self, finish, descriptor) => {
    const watch = running.get(self);
    if (watch) {
      self.resolveQuerySet(watch.set, 0, 2 * watch.names.length, watch.resolved, 0);
      self.copyBufferToBuffer(watch.resolved, 0, watch.read, 0, 16 * watch.names.length);
    }
    const commands = finish.call(self, descriptor);
    if (watch) running.set(commands, watch);
    return commands;
  });
  wrap(GPUQueue, "submit", (self, submit, commands) => {
    const list = [...commands];
    submit.call(self, list);
    const frame = probes.frame;
    if (frame?.encodeMs === undefined || !list.length) return;
    frame.submitMs = now();
    probes.submitted = self.onSubmittedWorkDone().then(() => { frame.doneMs = now(); });
    for (const watch of list.flatMap(commands => running.get(commands) ?? [])) {
      void watch.read.mapAsync(GPUMapMode.READ).then(() => {
        const times = new BigUint64Array(watch.read.getMappedRange());
        // Some drivers sometimes write nothing or an end before its beginning.
        probes.passTimes.push(watch.names.map((name, index) => ({ name, ms: Math.max(0, Number(times[2 * index + 1]! - times[2 * index]!) / 1e6) })));
        watch.read.unmap();
        watch.busy = false;
      });
    }
  });
}
