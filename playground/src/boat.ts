import {
  controller_error, PlaygroundBoatDriver, PlaygroundBoatImage, playground_boat_image_count,
  playground_boat_shader_source, playground_boat_composite_shader_source, playground_boat_shadow_shader_source,
  playground_boat_shadow_coverage_shader_source,
  playground_lantern_layout, playground_wake_field_shader_source, sample_playground_environment,
} from "browser/playground";

import {
  axes, defaultPreset, fields, changeAxis, describe, fillAxis, fillPreset, presets, serialize, type Shape, type Settings,
} from "./controller-settings.ts";
import type { BoatStart } from "./link.ts";
import type { Conditions } from "./sampler-worker.ts";

export const lanternLayoutEntries: GPUBindGroupLayoutEntry[] = [
  { binding: 17, visibility: 2, buffer: { type: "read-only-storage" } },
  { binding: 18, visibility: 2, texture: { sampleType: "depth" } },
  { binding: 19, visibility: 2, buffer: { type: "read-only-storage" } },
  { binding: 20, visibility: 2, sampler: { type: "comparison" } },
];

/** The boats' light by coverage, the window it covers and its luminance. */
export const boatPictureEntries: GPUBindGroupLayoutEntry[] = [
  { binding: 0, visibility: 2, texture: { sampleType: "float" } },
  { binding: 1, visibility: 2, buffer: { type: "uniform" } },
  { binding: 2, visibility: 2, texture: { sampleType: "float" } },
];

export type BoatWorld = { width: number; height: number; seed: bigint; tick: bigint };
export type BoatView = { x: number; y: number; height: number; cameraHeight: number; outputWidth: number; outputHeight: number; sceneHeight: number; time: number };

/** Whether keys pressed there write text instead of steering. */
export function isTyping(target: EventTarget | null): boolean {
  return target instanceof Element && Boolean(target.closest("textarea, input:not([type=checkbox], [type=range])"));
}

export class DrivingBoat {
  driver: PlaygroundBoatDriver | undefined;
  /** A second boat on the same input, while two ways of steering are compared. */
  rival: PlaygroundBoatDriver | undefined;
  /** What sailed before the comparison and goes on after it. */
  private kept: Pick<DrivingBoat, "driver" | "following" | "paused"> & { world: BoatWorld | undefined; start: DrivingBoat["start"]; course: string } | undefined;
  readonly element = document.createElement("section");
  readonly message: HTMLElement;
  /** Whether the picture stays with the boat. */
  following = false;
  paused = false;
  private readonly readout: HTMLElement;
  private readonly sailor: HTMLSelectElement;
  private readonly shapes: HTMLButtonElement[];
  private readonly axes = new Map(fields.map(field => [field, document.createElement("select")]));
  private hull: Shape = "Dinghy";
  private settings: Settings = presets.Dinghy[defaultPreset.Dinghy]!.settings;
  private readonly heading: HTMLSelectElement;
  private readonly policyHelp: HTMLElement;
  private readonly go: HTMLButtonElement;
  private readonly restart: HTMLButtonElement;
  private readonly remove: HTMLButtonElement;
  private readonly keys = new Set<string>();
  private pointer: { id: number; x: number; y: number; dx: number; dy: number } | undefined;
  private readonly stick = document.createElement("div");
  private world: BoatWorld | undefined;
  private start: { world: BoatWorld; center: [number, number]; heading: number } | undefined;

  private readonly getWorld: () => BoatWorld;
  private readonly getCenter: () => [number, number];
  private readonly spawned: (position: [number, number], tick: bigint, lengthM: number) => void;
  private readonly playback: (active: boolean, paused: boolean) => void;
  constructor(
    canvas: HTMLCanvasElement,
    getWorld: () => BoatWorld,
    getCenter: () => [number, number],
    spawned: (position: [number, number], tick: bigint, lengthM: number) => void,
    playback: (active: boolean, paused: boolean) => void,
  ) {
    this.getWorld = getWorld; this.getCenter = getCenter; this.spawned = spawned; this.playback = playback;
    this.element.id = "sail";
    this.element.innerHTML = `<h2>Sail</h2>
      <div id="boat-shape" class="segments" role="group" aria-label="Boat"><button type="button" value="Dinghy">Dinghy</button><button type="button" value="Brig">Brig</button></div>
      <div class="field"><label for="boat-heading">Start</label><select id="boat-heading">
        <option value="0">Downwind</option>
        <option value="90">Wind from port</option>
        <option value="-90">Wind from starboard</option>
        <option value="180">Into the wind</option>
      </select></div>
      <div class="actions"><button id="boat-go" class="primary" type="button" title="W, S, A and D, a gamepad, or drag on the water">Sail from here</button><button id="boat-restart" type="button" hidden>Start again</button><button id="boat-remove" class="quiet" type="button" hidden>Leave</button></div>
      <p id="boat-message" class="hint" role="status"></p>
      <p id="boat-readout" class="hint"></p>
      <div class="field"><label for="boat-sailor">Steering</label><select id="boat-sailor" aria-describedby="boat-policy-help"></select></div>
      <p id="boat-policy-help" class="hint"></p>
      <details><summary>Set each part yourself</summary><div id="boat-controls"></div></details>
      <button id="compare-open" type="button">Compare two ways of steering</button>`;
    this.readout = this.element.querySelector<HTMLElement>("#boat-readout")!;
    this.message = this.element.querySelector<HTMLElement>("#boat-message")!;
    this.sailor = this.element.querySelector<HTMLSelectElement>("#boat-sailor")!;
    this.shapes = [...this.element.querySelectorAll<HTMLButtonElement>("#boat-shape button")];
    this.heading = this.element.querySelector<HTMLSelectElement>("#boat-heading")!;
    this.policyHelp = this.element.querySelector<HTMLElement>("#boat-policy-help")!;
    this.go = this.element.querySelector<HTMLButtonElement>("#boat-go")!;
    this.restart = this.element.querySelector<HTMLButtonElement>("#boat-restart")!;
    this.remove = this.element.querySelector<HTMLButtonElement>("#boat-remove")!;
    this.sailor.addEventListener("change", () => this.applySettings(presets[this.hull][this.sailor.value]!.settings));
    for (const button of this.shapes) {
      button.addEventListener("click", () => {
        const shape = button.value as Shape;
        if (shape === this.hull) return;
        if (this.start) this.sail({ shape, course: this.start.heading });
        else this.setHull(shape);
      });
    }
    const controls = this.element.querySelector("#boat-controls")!;
    for (const [field, select] of this.axes) {
      const row = document.createElement("div");
      row.className = "field";
      const label = document.createElement("label");
      label.textContent = axes[field][0];
      select.id = label.htmlFor = "boat-" + field;
      select.addEventListener("change", () => this.applySettings(changeAxis(this.settings, field, select.value)));
      row.append(label, select);
      controls.append(row);
    }
    this.setHull(this.hull);
    this.go.addEventListener("click", () => {
      if (this.driver) this.setPaused(!this.paused);
      else this.spawn(this.getWorld(), this.getCenter(), Number(this.heading.value));
    });
    this.restart.addEventListener("click", () => {
      if (this.start) this.spawn(this.start.world, this.start.center, this.start.heading);
    });
    this.remove.addEventListener("click", () => this.leave());
    window.addEventListener("keydown", (event) => {
      if (!this.driver || event.ctrlKey || event.metaKey || event.altKey || isTyping(event.target)) return;
      if (["KeyW", "KeyS", "KeyA", "KeyD"].includes(event.code)) {
        this.keys.add(event.code); event.preventDefault();
      }
    });
    window.addEventListener("keyup", (event) => this.keys.delete(event.code));
    window.addEventListener("blur", () => this.clearInput());
    document.addEventListener("visibilitychange", () => { if (document.hidden) this.clearInput(); });
    // An open list can keep the release of a held key to itself.
    for (const type of ["focusin", "pointerdown"]) {
      window.addEventListener(type, ({ target }) => {
        if (isTyping(target) || target instanceof HTMLSelectElement) this.clearInput();
      });
    }
    this.stick.className = "boat-stick"; this.stick.hidden = true;
    this.stick.innerHTML = "<span></span>";
    canvas.after(this.stick);
    canvas.addEventListener("pointerdown", (event) => {
      if (!this.driving || event.button !== 0 || !event.isPrimary) return;
      this.pointer = { id: event.pointerId, x: event.clientX, y: event.clientY, dx: 0, dy: 0 };
      this.stick.hidden = false;
      this.stick.firstElementChild!.removeAttribute("style");
      const rect = canvas.getBoundingClientRect();
      this.stick.style.left = `${event.clientX - rect.left}px`;
      this.stick.style.top = `${event.clientY - rect.top}px`;
    });
    canvas.addEventListener("pointermove", (event) => {
      if (this.pointer?.id !== event.pointerId) return;
      const dx = (event.clientX - this.pointer.x) / 64;
      const dy = (this.pointer.y - event.clientY) / 64;
      const scale = Math.max(1, Math.hypot(dx, dy));
      this.pointer.dx = dx / scale; this.pointer.dy = dy / scale;
      this.stick.firstElementChild!.setAttribute("style", `transform: translate(${this.pointer.dx * 48}px, ${-this.pointer.dy * 48}px)`);
    });
    const release = (event: PointerEvent) => { if (this.pointer?.id === event.pointerId) this.releaseStick(); };
    canvas.addEventListener("pointerup", release);
    canvas.addEventListener("pointercancel", release);
    canvas.addEventListener("lostpointercapture", release);
  }
  /** Whether a drag on the water steers instead of moving the view. */
  get driving(): boolean { return Boolean(this.driver) && !this.paused; }
  get steering(): Omit<BoatStart, "course"> { return { shape: this.hull, sailor: this.settings }; }
  /** The start direction on the list, which lacks most courses a link can name. */
  get startCourse(): number | undefined { return this.heading.value ? Number(this.heading.value) : undefined; }
  /** What a link needs to start a boat like this one here. */
  get sailing(): BoatStart | undefined {
    return this.start && { ...this.steering, course: this.start.heading };
  }
  /** What sails next; without a sailor, the chosen one if it knows the boat. */
  choose({ shape, course, sailor }: Omit<BoatStart, "sailor"> & { sailor?: Settings }): void {
    this.heading.value = String(course);
    if (shape !== this.hull) this.setHull(shape);
    if (sailor) this.applySettings(sailor);
  }
  /** Sails from the view's centre, or tells why it can't. */
  sail(start: Parameters<DrivingBoat["choose"]>[0]): string | undefined {
    this.leave();
    this.choose(start);
    this.spawn(this.getWorld(), this.getCenter(), start.course);
    return this.driver ? undefined : this.message.textContent;
  }
  /**
   * Sails two boats from the same start, steered by the first and by the second
   * way. They start where the present boat is, which waits for `endPair`.
   */
  sailPair(ways: readonly [Settings, Settings], course: number): string | undefined {
    if (!this.kept) {
      const { driver, following, paused, world, start } = this;
      this.kept = { driver, following, paused, world, start, course: this.heading.value };
      const boat = driver?.state();
      const center: [number, number] = boat ? [boat[0]!, boat[1]!] : this.getCenter();
      this.driver = undefined;
      this.start = { world: this.getWorld(), center, heading: course };
    }
    const { world, center } = this.start!;
    this.rival?.free();
    this.rival = undefined;
    this.spawn(world, center, course, ways[0]);
    if (!this.driver) return this.message.textContent;
    this.rival = new PlaygroundBoatDriver(world.width, world.height, world.seed, world.tick, ...center, course, serialize(this.hull, ways[1]));
    return undefined;
  }
  /** Puts back the boat from before `sailPair`. */
  endPair(): void {
    if (!this.kept) return;
    this.driver?.free(); this.rival?.free();
    this.rival = undefined;
    const { course, ...kept } = this.kept;
    Object.assign(this, kept);
    this.kept = undefined;
    this.heading.value = course;
    if (!this.driver) this.readout.textContent = "";
    this.message.textContent = "";
    this.clearInput();
    this.syncActions();
  }
  /** The wind and water a boat meets now, rounded as the sampler takes them. */
  conditions(driver: PlaygroundBoatDriver): Conditions {
    const { width, height, seed } = this.getWorld();
    const [x, y, velocityX, velocityY, angle] = driver.sound_motion() as unknown as [number, number, number, number, number];
    const sample = sample_playground_environment(width, height, seed, BigInt(driver.state()[9]!), 0, x, y);
    const [windX, windY] = [sample.wind_x_m_s, sample.wind_y_m_s];
    const speed = (velocityX - sample.current_x_m_s) * Math.cos(angle) + (velocityY - sample.current_y_m_s) * Math.sin(angle);
    sample.free();
    const from = Math.atan2(-windY, -windX) - angle;
    const degrees = Math.atan2(Math.sin(from), Math.cos(from)) * 180 / Math.PI;
    return { windFromDegrees: Math.round(degrees / 5) * 5, windMS: Math.round(Math.hypot(windX, windY)), speedMS: Math.round(speed) };
  }
  leave(): void {
    if (!this.driver) return;
    this.driver.free(); this.driver = undefined; this.clearInput();
    this.start = undefined;
    this.following = this.paused = false;
    this.readout.textContent = this.message.textContent = "";
    this.syncActions();
    this.playback(false, false);
  }
  setPaused(paused: boolean): void {
    this.paused = paused;
    if (!paused) this.following = true;
    this.clearInput();
    this.syncActions();
    this.playback(true, paused);
  }
  releaseStick(): void { this.pointer = undefined; this.stick.hidden = true; }
  private clearInput(): void { this.keys.clear(); this.releaseStick(); }
  private syncActions(): void {
    this.go.textContent = !this.driver ? "Sail from here" : this.paused ? "Sail on" : "Pause";
    this.go.classList.toggle("primary", !this.driving);
    this.restart.hidden = this.remove.hidden = !this.driver;
  }
  private setHull(shape: Shape): void {
    this.hull = shape;
    for (const button of this.shapes) button.setAttribute("aria-pressed", String(button.value === shape));
    this.applySettings(presets[shape][defaultPreset[shape]]!.settings);
  }
  private applySettings(settings: Settings): void {
    this.driver?.set_controller(serialize(this.hull, settings));
    this.settings = settings;
    fillPreset(this.sailor, this.hull, settings);
    this.policyHelp.textContent = describe(this.hull, settings);
    for (const [field, select] of this.axes) {
      fillAxis(select, field, settings, next => controller_error(serialize(this.hull, next)));
    }
  }
  private spawn(world: BoatWorld, center: [number, number], heading: number, settings = this.settings): void {
    try {
      const driver = new PlaygroundBoatDriver(world.width, world.height, world.seed, world.tick, ...center, heading, serialize(this.hull, settings));
      this.driver?.free(); this.driver = driver;
      this.start = { world, center, heading };
      this.heading.value = String(heading);
      this.world = world;
      this.following = true;
      this.setPaused(false);
      const state = driver.state(); this.spawned([state[0]!, state[1]!], world.tick, driver.length_m());
      this.message.textContent = "";
    } catch (error) { this.message.textContent = String(error); }
  }
  synchronizeWorld(): void {
    if (!this.driver) return;
    const world = this.getWorld();
    if (!this.world || world.width !== this.world.width || world.height !== this.world.height || world.seed !== this.world.seed || world.tick !== this.world.tick) {
      for (const driver of [this.driver, this.rival]) driver?.rebase(world.width, world.height, world.seed, world.tick);
      this.world = world;
      // Starting again begins at the time and in the world now chosen.
      if (this.start) this.start.world = world;
    }
  }
  step(): void {
    if (!this.driver) return;
    const pads = document.hasFocus() && document.visibilityState === "visible" ? navigator.getGamepads?.() : []; const pad = Array.from(pads ?? []).find((pad) => pad && pad.connected && pad.axes.length >= 2);
    const x = (this.pointer?.dx ?? 0) + (pad?.axes[0] ?? 0);
    const y = (this.pointer?.dy ?? 0) - (pad?.axes[1] ?? 0);
    const forward = Number(this.keys.has("KeyW")) - Number(this.keys.has("KeyS")), turn = Number(this.keys.has("KeyA")) - Number(this.keys.has("KeyD"));
    for (const driver of [this.driver, this.rival]) driver?.step(forward, turn, x, y);
    if (this.world) this.world = { ...this.world, tick: this.world.tick + 1n };
  }
  state(): Float64Array | undefined {
    const state = this.driver?.state();
    if (state) {
      const degrees = (radians: number) => (radians * 180 / Math.PI).toLocaleString("en", { maximumFractionDigits: 0, signDisplay: "negative" }) + "°";
      const trim = this.hull === "Brig"
        ? "yards " + [state[12]!, state[13]!].map(degrees).join(" / ")
        : "boom " + degrees(state[7]!);
      this.readout.textContent = `${state[3]!.toFixed(1)} m/s · turning ${degrees(state[4]!)}/s · ${trim} · sail ${(100 * state[11]!).toFixed(0)}% open · ${state[10]!.toFixed(state[10]! < 10 ? 1 : 0)} m deep`;
    }
    return state;
  }
}

export class BoatPass {
  private readonly shader: GPUShaderModule;
  private readonly sceneLayout: GPUBindGroupLayout;
  private readonly imageLayout: GPUBindGroupLayout;
  private readonly heightLayout: GPUBindGroupLayout;
  private scene: GPUBindGroup;
  private shadowTexture: GPUTexture;
  private shadowView: GPUTextureView;
  private readonly shadowFrame: GPUBuffer;
  private readonly shadowProjections: GPUBuffer;
  private readonly shadowInput: GPUBindGroup;
  private readonly shadowPipeline: GPURenderPipeline;
  private readonly lanternTexels: number;
  private readonly lanternAtlas: GPUTextureView;
  private readonly lanternSources: GPUBuffer;
  private readonly lanternCells: GPUBuffer;
  private readonly lanternSampler: GPUSampler;
  private lanternOccupied = false;
  private shadowOccupied = false;
  private readonly coveragePipelines: GPURenderPipeline[];
  private readonly coverageSampler: GPUSampler;
  private readonly coverageSmearSampler: GPUSampler;
  private readonly coverageLevelSampler: GPUSampler;
  private coverage: { texture: GPUTexture; inputs: GPUBindGroup[] };
  private coverageInUse = false;
  private wakeField: GPUTexture;
  private readonly wakeSampler: GPUSampler;
  private readonly wakePipeline: GPURenderPipeline;
  private wakeVertex: GPUBuffer;
  private vertices: Uint8Array = new Uint8Array();
  private batches: Uint32Array = new Uint32Array();
  private readonly sceneEntries: GPUBindGroupEntry[];
  private readonly images: GPUBindGroup[] = [];
  private readonly pipelines = new Map<string, [GPURenderPipeline, GPURenderPipeline, GPURenderPipeline, GPURenderPipeline]>();
  private readonly bounds: GPUBuffer;
  private readonly compositeLayout: GPUBindGroupLayout;
  private readonly compositeShader: GPUShaderModule;
  private vertex: GPUBuffer;
  private vertexBytes = 1024;
  private targets: { size: [number, number]; format: GPUTextureFormat; color: GPUTexture; resolved: GPUTexture; luminance?: GPUTexture; resolvedLuminance?: GPUTexture; depth: GPUTexture; fold: GPUTexture; composite: GPUBindGroup } | undefined;
  private readonly device: GPUDevice;
  constructor(device: GPUDevice, sceneBuffer: GPUBuffer, adaptation: GPUTextureView, environment: GPUTextureView, occluders: GPUTextureView, occluderSampler: GPUSampler) {
    this.device = device;
    this.shader = device.createShaderModule({ code: playground_boat_shader_source() });
    this.sceneLayout = device.createBindGroupLayout({ entries: [
      { binding: 0, visibility: 3, buffer: { type: "uniform" } },
      { binding: 7, visibility: 2, texture: { sampleType: "unfilterable-float" } },
      { binding: 1, visibility: 3, texture: { sampleType: "unfilterable-float", viewDimension: "2d-array" } },
      { binding: 2, visibility: 2, texture: { viewDimension: "2d-array" } },
      { binding: 3, visibility: 2, sampler: {} },
      { binding: 9, visibility: 2, texture: { sampleType: "depth", viewDimension: "2d-array" } },
      { binding: 10, visibility: 2, buffer: { type: "uniform" } },
      { binding: 14, visibility: 2, texture: {} },
      { binding: 15, visibility: 2, sampler: {} },
      ...lanternLayoutEntries,
    ] });
    this.imageLayout = device.createBindGroupLayout({ entries: [
      { binding: 0, visibility: 2, texture: { sampleType: "float" } },
      { binding: 1, visibility: 2, sampler: { type: "filtering" } },
    ] });
    this.heightLayout = device.createBindGroupLayout({ entries: [
      ...[0].map((binding) => ({ binding, visibility: 2, texture: { sampleType: "unfilterable-float" as GPUTextureSampleType } })),
      { binding: 2, visibility: 3, buffer: { type: "uniform" } },
      { binding: 3, visibility: 2, texture: { sampleType: "depth", multisampled: true } },
    ] });
    this.bounds = device.createBuffer({ size: 32, usage: 0x40 | 0x08 });
    this.compositeLayout = device.createBindGroupLayout({ entries: boatPictureEntries });
    this.compositeShader = device.createShaderModule({ code: playground_boat_composite_shader_source() });
    this.shadowFrame = device.createBuffer({ size: 256, usage: 0x40 | 0x08 });
    this.shadowProjections = device.createBuffer({ size: (2 + 6) * 256, usage: 0x40 | 0x08 });
    const [texels, sourceBytes, cellBytes] = playground_lantern_layout();
    this.lanternTexels = texels!;
    this.lanternAtlas = device.createTexture({
      label: "Playground lantern shadow atlas",
      size: [6 * texels!, texels!],
      format: "depth32float",
      usage: 0x10 | 0x04,
    }).createView();
    this.lanternSources = device.createBuffer({ size: sourceBytes!, usage: 0x80 | 0x08 });
    this.lanternCells = device.createBuffer({ size: cellBytes!, usage: 0x80 | 0x08 });
    this.lanternSampler = device.createSampler({ magFilter: "linear", minFilter: "linear", compare: "less-equal" });
    this.shadowTexture = device.createTexture({ size: [1, 1, 2], format: "depth32float", usage: 0x10 | 0x04 });
    this.shadowView = this.shadowTexture.createView({ dimension: "2d-array" });
    const shadowLayout = device.createBindGroupLayout({ entries: [{ binding: 0, visibility: 1, buffer: { type: "uniform", hasDynamicOffset: true } }] });
    const shadowShader = device.createShaderModule({ code: playground_boat_shadow_shader_source() });
    this.shadowInput = device.createBindGroup({ layout: shadowLayout, entries: [{ binding: 0, resource: { buffer: this.shadowProjections, size: 64 } }] });
    this.shadowPipeline = device.createRenderPipeline({
      layout: device.createPipelineLayout({ bindGroupLayouts: [shadowLayout, this.imageLayout] }),
      vertex: { module: shadowShader, entryPoint: "vertex", buffers: [{ arrayStride: 36, attributes: [
        { shaderLocation: 0, offset: 0, format: "float32x3" }, { shaderLocation: 1, offset: 12, format: "float32x3" }, { shaderLocation: 2, offset: 24, format: "float32" },
        { shaderLocation: 3, offset: 28, format: "float32x2" },
      ] }] }, fragment: { module: shadowShader, entryPoint: "fragment", targets: [] },
      depthStencil: { format: "depth32float", depthWriteEnabled: true, depthCompare: "less-equal", depthBias: 2, depthBiasSlopeScale: 1 },
    });
    const coverageShader = device.createShaderModule({ code: playground_boat_shadow_coverage_shader_source() });
    this.coveragePipelines = ["fragment_coverage", "fragment_coverage_mip"].map((entryPoint) => device.createRenderPipeline({
      layout: "auto", vertex: { module: coverageShader, entryPoint: "vertex_coverage" },
      fragment: { module: coverageShader, entryPoint, targets: [{ format: "r8unorm" }] },
    }));
    this.coverageLevelSampler = device.createSampler({ magFilter: "linear", minFilter: "linear" });
    this.coverageSampler = device.createSampler({ magFilter: "linear", minFilter: "linear", mipmapFilter: "linear" });
    this.coverageSmearSampler = device.createSampler({ magFilter: "linear", minFilter: "linear", mipmapFilter: "linear", maxAnisotropy: 16 });
    this.coverage = this.createCoverage(false);
    this.wakeField = device.createTexture({ size: [1, 1], format: "rg8unorm", usage: 0x10 | 0x04 });
    this.wakeSampler = device.createSampler({ magFilter: "linear", minFilter: "linear" });
    const wakeShader = device.createShaderModule({ code: playground_wake_field_shader_source() });
    // White water passes the white water beneath it in the share of light it does not hide, its alpha.
    this.wakePipeline = device.createRenderPipeline({
      layout: "auto",
      vertex: { module: wakeShader, entryPoint: "vertex_wake", buffers: [{ arrayStride: 52, attributes: [
        { shaderLocation: 0, offset: 0, format: "float32x2" }, { shaderLocation: 1, offset: 8, format: "float32" },
        { shaderLocation: 2, offset: 12, format: "float32" }, { shaderLocation: 3, offset: 16, format: "float32x2" },
        { shaderLocation: 4, offset: 24, format: "float32x2" }, { shaderLocation: 5, offset: 32, format: "float32" },
        { shaderLocation: 6, offset: 36, format: "float32x2" }, { shaderLocation: 7, offset: 44, format: "float32" },
        { shaderLocation: 8, offset: 48, format: "float32" },
      ] }] },
      fragment: { module: wakeShader, entryPoint: "fragment_wake", targets: [{ format: "rg8unorm", writeMask: 0x3, blend: {
        color: { srcFactor: "one", dstFactor: "one-minus-src-alpha", operation: "add" },
        alpha: { srcFactor: "one", dstFactor: "zero", operation: "add" },
      } }] },
    });
    this.wakeVertex = device.createBuffer({ size: 52, usage: 0x20 | 0x08 });
    this.sceneEntries = [{ binding: 0, resource: { buffer: sceneBuffer } }, { binding: 7, resource: adaptation },
      { binding: 1, resource: environment }, { binding: 2, resource: occluders }, { binding: 3, resource: occluderSampler }];
    this.scene = device.createBindGroup({ layout: this.sceneLayout, entries: [...this.sceneEntries, ...this.shadowMapEntries(), ...this.coverageEntries(), ...this.lanternEntries()] });
    this.vertex = device.createBuffer({ size: this.vertexBytes, usage: 0x20 | 0x08 });
    const sampler = device.createSampler({ magFilter: "linear", minFilter: "linear", mipmapFilter: "linear", maxAnisotropy: 8 });
    for (let index = 0; index < playground_boat_image_count(); index++) {
      const image = new PlaygroundBoatImage(index);
      const texture = device.createTexture({ size: [image.width(0), image.height(0)], mipLevelCount: image.levels(), format: "rgba8unorm-srgb", usage: 0x04 | 0x02 });
      for (let level = 0; level < image.levels(); level++) {
        const width = image.width(level); const height = image.height(level);
        device.queue.writeTexture({ texture, mipLevel: level }, image.pixels(level), { bytesPerRow: width * 4, rowsPerImage: height }, [width, height]);
      }
      this.images.push(device.createBindGroup({ layout: this.imageLayout, entries: [{ binding: 0, resource: texture.createView() }, { binding: 1, resource: sampler }] }));
      image.free();
    }
  }
  private forFormat(format: GPUTextureFormat, vision: boolean): [GPURenderPipeline, GPURenderPipeline, GPURenderPipeline, GPURenderPipeline] {
    const key = `${format}:${vision}`;
    let result = this.pipelines.get(key); if (result) return result;
    const layout = this.device.createPipelineLayout({ bindGroupLayouts: [this.sceneLayout, this.imageLayout, this.heightLayout] });
    const pipeline = (sail: boolean, depth: boolean): GPURenderPipeline => this.device.createRenderPipeline({
      layout,
      vertex: { module: this.shader, entryPoint: "vertex_boat_sprite", buffers: [{ arrayStride: 36, attributes: [
        { shaderLocation: 0, offset: 0, format: "float32x3" }, { shaderLocation: 1, offset: 12, format: "float32x3" }, { shaderLocation: 2, offset: 24, format: "float32" },
        { shaderLocation: 3, offset: 28, format: "float32x2" },
      ] }] },
      fragment: { module: this.shader, entryPoint: depth ? "fragment_sail_depth" : sail ? (vision ? "fragment_sail_vision" : "fragment_sail") : (vision ? "fragment_boat_vision" : "fragment_boat_sprite"), constants: { IS_SAIL: Number(sail), VISION_INTERMEDIATE: Number(vision) }, targets: depth ? [] : [{ format }, ...(vision ? [{ format: "rg16float" as GPUTextureFormat }] : [])] },
      primitive: { topology: "triangle-list" },
      depthStencil: { format: "depth32float", depthWriteEnabled: true, depthCompare: "less-equal" },
      multisample: { count: 4 },
    });
    const composite = this.device.createRenderPipeline({
      layout: this.device.createPipelineLayout({ bindGroupLayouts: [this.compositeLayout] }),
      vertex: { module: this.compositeShader, entryPoint: "vertex" },
      fragment: { module: this.compositeShader, entryPoint: "fragment", targets: [{ format, blend: {
        color: { srcFactor: "one", dstFactor: "one-minus-src-alpha", operation: "add" },
        alpha: { srcFactor: "one", dstFactor: "one-minus-src-alpha", operation: "add" },
      } }] },
    });
    result = [pipeline(false, false), pipeline(true, true), pipeline(true, false), composite];
    this.pipelines.set(key, result); return result;
  }
  releaseTargets(): void {
    const t = this.targets;
    if (t) for (const texture of [t.color, t.resolved, t.depth, t.fold, t.luminance, t.resolvedLuminance]) texture?.destroy();
    this.targets = undefined;
  }
  private shadowMapEntries(): GPUBindGroupEntry[] { return [{ binding: 9, resource: this.shadowView }, { binding: 10, resource: { buffer: this.shadowFrame } }]; }
  private coverageEntries(): GPUBindGroupEntry[] { return [{ binding: 14, resource: this.coverage.texture.createView() }, { binding: 15, resource: this.coverageSampler }]; }
  private lanternEntries(): GPUBindGroupEntry[] {
    return [
      { binding: 17, resource: { buffer: this.lanternSources } },
      { binding: 18, resource: this.lanternAtlas },
      { binding: 19, resource: { buffer: this.lanternCells } },
      { binding: 20, resource: this.lanternSampler },
    ];
  }
  // Whether the Sun's coverage map holds the boats' cover this frame.
  coverageUsed(): boolean { return this.coverageInUse; }
  shadowEntries(): GPUBindGroupEntry[] {
    return [...this.shadowMapEntries(), ...this.coverageEntries(),
      { binding: 16, resource: this.coverageSmearSampler }, ...this.lanternEntries(),
      { binding: 31, resource: this.wakeField.createView({ dimension: "2d-array" }) }, { binding: 32, resource: this.wakeSampler }];
  }
  // The Sun's coverage map, and the bind group the pass writing each of its levels reads.
  private createCoverage(occupied: boolean): { texture: GPUTexture; inputs: GPUBindGroup[] } {
    const texels = occupied ? 512 : 1;
    const texture = this.device.createTexture({ size: [texels, texels], mipLevelCount: Math.log2(texels) + 1, format: "r8unorm", usage: 0x10 | 0x04 });
    const inputs = [this.device.createBindGroup({ layout: this.coveragePipelines[0]!.getBindGroupLayout(0), entries: this.shadowMapEntries() })];
    for (let level = 1; level < texture.mipLevelCount; level++) {
      inputs.push(this.device.createBindGroup({ layout: this.coveragePipelines[1]!.getBindGroupLayout(0), entries: [
        { binding: 0, resource: texture.createView({ baseMipLevel: level - 1, mipLevelCount: 1 }) }, { binding: 1, resource: this.coverageLevelSampler },
      ] }));
    }
    return { texture, inputs };
  }
  prepareShadows(encoder: GPUCommandEncoder, driver: PlaygroundBoatDriver | undefined, view: BoatView): boolean {
    let frame: Float32Array = new Float32Array(48);
    if (driver) {
      driver.prepare_mesh(view.x, view.y, view.outputWidth, view.outputHeight, view.sceneHeight, view.height, view.cameraHeight, view.time);
      this.vertices = driver.vertices(); this.batches = driver.batches();
      frame = driver.shadow_frame(view.x, view.y, view.time);
    } else { this.vertices = new Uint8Array(); this.batches = new Uint32Array(); }
    const occupied = Array.from({ length: 2 }, (_, i) => frame[32 + i]! > 0).some(Boolean);
    const changed = occupied !== this.shadowOccupied;
    if (changed) {
      this.shadowTexture.destroy();
      this.shadowTexture = this.device.createTexture({ size: [occupied ? 1024 : 1, occupied ? 1024 : 1, 2], format: "depth32float", usage: 0x10 | 0x04 });
      this.shadowView = this.shadowTexture.createView({ dimension: "2d-array" }); this.shadowOccupied = occupied;
      this.coverage.texture.destroy(); this.coverage = this.createCoverage(occupied);
      this.scene = this.device.createBindGroup({ layout: this.sceneLayout, entries: [...this.sceneEntries, ...this.shadowMapEntries(), ...this.coverageEntries(), ...this.lanternEntries()] });
    }
    this.device.queue.writeBuffer(this.shadowFrame, 0, frame);
    if (this.vertices.byteLength > this.vertexBytes) {
      this.vertex.destroy(); this.vertexBytes = this.vertices.byteLength;
      this.vertex = this.device.createBuffer({ size: this.vertexBytes, usage: 0x20 | 0x08 });
    }
    if (this.vertices.byteLength) this.device.queue.writeBuffer(this.vertex, 0, this.vertices);
    const projections = new Float32Array(2 * 64);
    for (let i = 0; i < 2; i++) projections.set(frame.subarray(i * 16, i * 16 + 16), i * 64);
    this.device.queue.writeBuffer(this.shadowProjections, 0, projections);
    for (let light = 0; light < 2; light++) {
      if (!frame[32 + light]) continue;
      const pass = encoder.beginRenderPass({ colorAttachments: [], depthStencilAttachment: {
        view: this.shadowTexture.createView({ dimension: "2d", baseArrayLayer: light, arrayLayerCount: 1 }), depthLoadOp: "clear", depthStoreOp: "store", depthClearValue: 1,
      } });
      this.drawShadow(pass, light);
      pass.end();
    }
    this.coverageInUse = frame[38]! > 0;
    if (this.coverageInUse) {
      this.coverage.inputs.forEach((input, level) => {
        const pass = encoder.beginRenderPass({ colorAttachments: [{
          view: this.coverage.texture.createView({ baseMipLevel: level, mipLevelCount: 1 }), loadOp: "clear", storeOp: "store", clearValue: [1, 1, 1, 1],
        }] });
        pass.setPipeline(this.coveragePipelines[level ? 1 : 0]!); pass.setBindGroup(0, input); pass.draw(3); pass.end();
      });
    }
    this.prepareLantern(encoder, driver);
    return this.prepareWake(encoder, driver) || changed;
  }
  // Draws the boat's wake into the wake field. Returns whether the field was replaced.
  private prepareWake(encoder: GPUCommandEncoder, driver: PlaygroundBoatDriver | undefined): boolean {
    const vertices = driver?.wake_vertices();
    if (!vertices?.byteLength) return false;
    const [width, height] = driver!.wake_texels();
    const replaced = this.wakeField.width !== width || this.wakeField.height !== height;
    if (replaced) {
      this.wakeField.destroy();
      this.wakeField = this.device.createTexture({ size: [width!, height!], format: "rg8unorm", usage: 0x10 | 0x04 });
    }
    if (vertices.byteLength > this.wakeVertex.size) {
      this.wakeVertex.destroy();
      this.wakeVertex = this.device.createBuffer({ size: vertices.byteLength, usage: 0x20 | 0x08 });
    }
    this.device.queue.writeBuffer(this.wakeVertex, 0, vertices);
    const pass = encoder.beginRenderPass({ colorAttachments: [{
      view: this.wakeField.createView(), loadOp: "clear", storeOp: "store", clearValue: [0, 0, 0, 0],
    }] });
    pass.setPipeline(this.wakePipeline); pass.setVertexBuffer(0, this.wakeVertex); pass.draw(vertices.byteLength / 52); pass.end();
    return replaced;
  }
  private drawShadow(pass: GPURenderPassEncoder, projection: number): void {
    pass.setPipeline(this.shadowPipeline);
    pass.setBindGroup(0, this.shadowInput, [projection * 256]);
    pass.setVertexBuffer(0, this.vertex);
    for (let i = 0; i < this.batches.length; i += 4) {
      pass.setBindGroup(1, this.images[this.batches[i]!]!);
      pass.draw(this.batches[i + 3]! - this.batches[i + 2]!, 1, this.batches[i + 2]!);
    }
  }
  private prepareLantern(encoder: GPUCommandEncoder, driver: PlaygroundBoatDriver | undefined): void {
    const sources = driver?.lantern_sources();
    if (!sources?.length) {
      if (this.lanternOccupied) this.device.queue.writeBuffer(this.lanternSources, 0, new Uint32Array(1));
      this.lanternOccupied = false;
      return;
    }
    const queue = this.device.queue;
    this.lanternOccupied = true;
    queue.writeBuffer(this.lanternSources, 0, sources);
    queue.writeBuffer(this.lanternCells, 0, driver!.lantern_cells());
    queue.writeBuffer(this.shadowProjections, 2 * 256, driver!.lantern_projections());
    const pass = encoder.beginRenderPass({
      colorAttachments: [],
      depthStencilAttachment: { view: this.lanternAtlas, depthLoadOp: "clear", depthStoreOp: "store", depthClearValue: 1 },
    });
    const size = this.lanternTexels;
    for (let face = 0; face < 6; face++) {
      pass.setViewport(face * size, 0, size, size, 0, 1);
      pass.setScissorRect(face * size, 0, size, size);
      this.drawShadow(pass, 2 + face);
    }
    pass.end();
  }
  /** The boats the last `encode` drew, for `VisionPass.encode`. */
  get picture(): GPUBindGroup | undefined { return this.targets?.composite; }
  /** Draws the boats over `target`, or without one only into `picture`. */
  encode(encoder: GPUCommandEncoder, target: GPUTextureView | undefined, format: GPUTextureFormat, surface: GPUTextureView, size: [number, number], view: BoatView): void {
    const vision = !target;
    const vertices = this.vertices; const batches = this.batches;
    let left = size[0]; let top = size[1]; let right = 0; let bottom = 0;
    const mesh = new DataView(vertices.buffer, vertices.byteOffset, vertices.byteLength);
    const viewWidth = view.height * size[0] / size[1];
    for (let i = 0; i < vertices.byteLength; i += 36) {
      const scale = 1 - mesh.getFloat32(i + 8, true) / view.cameraHeight;
      if (scale <= 0) { left = top = 0; [right, bottom] = size; break; }
      const x = (mesh.getFloat32(i, true) / (viewWidth * scale) + 0.5) * size[0];
      const y = (0.5 - mesh.getFloat32(i + 4, true) / (view.height * scale)) * size[1];
      left = Math.min(left, x); right = Math.max(right, x); top = Math.min(top, y); bottom = Math.max(bottom, y);
    }
    left = Math.max(0, Math.floor(left)); top = Math.max(0, Math.floor(top));
    right = Math.min(size[0], Math.ceil(right)); bottom = Math.min(size[1], Math.ceil(bottom));
    if (right <= left || bottom <= top) { this.releaseTargets(); return; }
    const required: [number, number] = [right - left, bottom - top];
    const allocation: [number, number] = required.map((v, i) => Math.min(size[i]!, Math.ceil(v / 64) * 64)) as [number, number];
    if (!this.targets || this.targets.format !== format || Boolean(this.targets.luminance) !== vision || allocation.some((v, i) => required[i]! > this.targets!.size[i]! || v < this.targets!.size[i]! / 2 || this.targets!.size[i]! > size[i]!)) {
      this.releaseTargets();
      const texture = (format: GPUTextureFormat, sampleCount: number, usage: GPUTextureUsageFlags) => this.device.createTexture({ size: allocation, format, sampleCount, usage });
      const color = texture(format, 4, 0x10);
      const resolved = texture(format, 1, 0x10 | 0x04);
      const depth = texture("depth32float", 4, 0x10 | 0x04);
      const fold = texture("depth32float", 4, 0x10 | 0x04);
      const luminance = vision ? texture("rg16float", 4, 0x10) : undefined;
      const resolvedLuminance = vision ? texture("rg16float", 1, 0x10 | 0x04) : undefined;
      const composite = this.device.createBindGroup({ layout: this.compositeLayout, entries: [
        { binding: 0, resource: resolved.createView() }, { binding: 1, resource: { buffer: this.bounds } },
        { binding: 2, resource: (resolvedLuminance ?? resolved).createView() },
      ] });
      this.targets = { size: allocation, format, color, resolved, depth, fold, composite, ...(luminance && resolvedLuminance ? { luminance, resolvedLuminance } : {}) };
    }
    const t = this.targets; const [width, height] = t.size;
    this.device.queue.writeBuffer(this.bounds, 0, new Float32Array([
      size[0] / width, size[1] / height, (size[0] - 2 * left) / width - 1, 1 - (size[1] - 2 * top) / height,
      left, top, width, height,
    ]));
    const surfaces = (fold: GPUTexture) => this.device.createBindGroup({ layout: this.heightLayout, entries: [
      { binding: 0, resource: surface },
      { binding: 2, resource: { buffer: this.bounds } }, { binding: 3, resource: fold.createView() },
    ] });
    const colorSurfaces = surfaces(t.fold); const foldSurfaces = surfaces(t.depth);
    const pipelines = this.forFormat(format, vision);
    const bind = (pass: GPURenderPassEncoder, surfaces: GPUBindGroup) => {
      pass.setBindGroup(0, this.scene); pass.setBindGroup(2, surfaces); pass.setVertexBuffer(0, this.vertex);
    };
    let pass: GPURenderPassEncoder | undefined;
    let first = true;
    for (let offset = 0; offset < batches.length; offset += 4) {
      const image = batches[offset]!; const sail = batches[offset + 1] !== 0;
      const start = batches[offset + 2]!; const count = batches[offset + 3]! - start;
      if (sail) {
        pass?.end(); pass = undefined;
        const fold = encoder.beginRenderPass({ colorAttachments: [],
          depthStencilAttachment: { view: t.fold.createView(), depthClearValue: 1, depthLoadOp: "clear", depthStoreOp: "store" } });
        bind(fold, foldSurfaces); fold.setBindGroup(1, this.images[image]!); fold.setPipeline(pipelines[1]); fold.draw(count, 1, start); fold.end();
      }
      if (!pass) {
        const final = sail ? offset + 4 === batches.length : !Array.from(batches).some((value, index) => index >= offset && index % 4 === 1 && value !== 0);
        const storeOp: GPUStoreOp = final ? "discard" : "store";
        pass = encoder.beginRenderPass({ colorAttachments: [{ view: t.color.createView(), ...(final ? { resolveTarget: t.resolved.createView() } : {}), loadOp: first ? "clear" : "load", storeOp, clearValue: [0, 0, 0, 0] }, ...(t.luminance && t.resolvedLuminance ? [{ view: t.luminance.createView(), ...(final ? { resolveTarget: t.resolvedLuminance.createView() } : {}), loadOp: first ? "clear" as GPULoadOp : "load" as GPULoadOp, storeOp, clearValue: [0, 0, 0, 0] as GPUColor }] : [])],
          depthStencilAttachment: { view: t.depth.createView(), depthClearValue: 1, depthLoadOp: first ? "clear" : "load", depthStoreOp: storeOp } });
        bind(pass, colorSurfaces); first = false;
      }
      pass.setBindGroup(1, this.images[image]!); pass.setPipeline(pipelines[sail ? 2 : 0]); pass.draw(count, 1, start);
      if (sail) { pass.end(); pass = undefined; }
    }
    pass?.end();
    if (!target) return;
    const composite = encoder.beginRenderPass({ colorAttachments: [{ view: target, loadOp: "load", storeOp: "store" }] });
    composite.setScissorRect(left, top, required[0], required[1]); composite.setPipeline(pipelines[3]); composite.setBindGroup(0, t.composite); composite.draw(3); composite.end();
  }
}
