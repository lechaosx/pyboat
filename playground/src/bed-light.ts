import { bed_light_map_shader_source } from "browser/playground";

// The Sun's bed-light map, gathered each frame as crates/browser/src/bed_light.rs
// gathers it for the game; keep the two synchronized.
const FORMAT: GPUTextureFormat = "rg16float";
const MARGIN = 1.25;
const PIXELS_PER_TEXEL = 2;
const GRID_STEPS = { off: 8, soft: 4, detailed: 2 } as const;
const BAND_ROWS = { off: 8, soft: 16, detailed: 16 } as const;
const PATCH = 4;
const TEXEL_MULTIPLE = GRID_STEPS.soft * BAND_ROWS.soft;
const LEVELS = Math.log2(TEXEL_MULTIPLE) + 1;
const DRAW_BYTES = 16;
const DRAWS_BYTES = 3 * DRAW_BYTES + 8;
// The scene's resources the pass reads.
const SCENE_BINDINGS = [0, 1, 2, 3, 5, 10, 11, 12, 13, 14, 15];

export type Caustics = keyof typeof GRID_STEPS;

type BedLightMap = {
  key: string;
  caustics: Caustics;
  cells: [number, number];
  bandRows: number;
  texture: GPUTexture;
  view: GPUTextureView;
  levels: GPUTextureView[];
  mipInputs: GPUBindGroup[];
  buffers: GPUBuffer[];
  gridUniform: GPUBuffer;
  frame: GPUBuffer;
  draws: GPUBuffer;
  bandMarks: GPUBuffer;
  bands: GPUBuffer;
};

export class BedLight {
  private readonly computeLayout: GPUBindGroupLayout;
  private readonly renderLayout: GPUBindGroupLayout;
  private readonly frameConstants: GPUComputePipeline;
  private readonly classify: GPUComputePipeline;
  private readonly listBands: GPUComputePipeline;
  private readonly finishDraws: GPUComputePipeline;
  private readonly level: GPURenderPipeline;
  private readonly strip: GPURenderPipeline;
  private readonly mip: GPURenderPipeline;
  private readonly mipSampler: GPUSampler;
  private readonly sampler: GPUSampler;
  private readonly device: GPUDevice;
  private map: BedLightMap | undefined;
  private input: { compute: GPUBindGroup; render: GPUBindGroup } | undefined;

  // `mipCode` is the boats' coverage shader, whose tent mips the scene's read
  // of the map assumes.
  constructor(device: GPUDevice, mipCode: string) {
    this.device = device;
    const visibility = 1 | 2 | 4;
    const texture = (binding: number, sampleType: GPUTextureSampleType): GPUBindGroupLayoutEntry =>
      ({ binding, visibility, texture: { sampleType, viewDimension: "2d-array" } });
    const scene: GPUBindGroupLayoutEntry[] = [
      { binding: 0, visibility, buffer: { type: "uniform" } },
      texture(1, "unfilterable-float"),
      texture(2, "float"),
      { binding: 3, visibility, sampler: {} },
      texture(5, "unfilterable-float"),
      { binding: 10, visibility, buffer: { type: "uniform" } },
      texture(11, "float"),
      { binding: 12, visibility, sampler: {} },
      { binding: 13, visibility, buffer: { type: "uniform" } },
      { binding: 14, visibility, texture: { sampleType: "float" } },
      { binding: 15, visibility, sampler: {} },
      { binding: 23, visibility, buffer: { type: "uniform" } },
    ];
    const storage = (binding: number, type: GPUBufferBindingType): GPUBindGroupLayoutEntry =>
      ({ binding, visibility: type === "storage" ? 4 : 1, buffer: { type } });
    this.computeLayout = device.createBindGroupLayout({ entries: [
      ...scene, storage(24, "storage"), storage(25, "storage"), storage(26, "storage"), storage(27, "storage"),
    ] });
    this.renderLayout = device.createBindGroupLayout({ entries: [
      ...scene, storage(28, "read-only-storage"), storage(29, "read-only-storage"),
    ] });
    const module = device.createShaderModule({ code: bed_light_map_shader_source() });
    const computeLayout = device.createPipelineLayout({ bindGroupLayouts: [this.computeLayout] });
    const compute = (entryPoint: string) =>
      device.createComputePipeline({ layout: computeLayout, compute: { module, entryPoint } });
    this.frameConstants = compute("bed_light_frame_constants");
    this.classify = compute("bed_light_classify");
    this.listBands = compute("bed_light_list_bands");
    this.finishDraws = compute("bed_light_finish_draws");
    const renderLayout = device.createPipelineLayout({ bindGroupLayouts: [this.renderLayout] });
    const additive: GPUBlendComponent = { srcFactor: "one", dstFactor: "one", operation: "add" };
    const render = (vertex: string, fragment: string, topology: GPUPrimitiveTopology, blend?: GPUBlendState) => device.createRenderPipeline({
      layout: renderLayout,
      vertex: { module, entryPoint: vertex },
      fragment: {
        module,
        entryPoint: fragment,
        targets: [{ format: FORMAT, ...(blend ? { blend } : {}), writeMask: 1 | 2 }],
      },
      primitive: { topology },
    });
    this.level = render("vertex_bed_light_level", "fragment_bed_light_level", "triangle-list");
    this.strip = render("vertex_bed_light_strip", "fragment_bed_light_strip", "triangle-strip",
      { color: additive, alpha: additive });
    const mipModule = device.createShaderModule({ code: mipCode });
    this.mip = device.createRenderPipeline({
      layout: "auto",
      vertex: { module: mipModule, entryPoint: "vertex_coverage" },
      fragment: { module: mipModule, entryPoint: "fragment_coverage_mip", targets: [{ format: FORMAT }] },
      primitive: { topology: "triangle-list" },
    });
    this.mipSampler = device.createSampler({ magFilter: "linear", minFilter: "linear" });
    this.sampler = device.createSampler({ magFilter: "linear", minFilter: "linear", mipmapFilter: "linear" });
  }

  // Reallocates the map for a scene of `sceneSize` pixels that gathers
  // `caustics`; returns whether it did, so the scene and `bind` need its new
  // resources.
  resize(sceneSize: ArrayLike<number>, caustics: Caustics): boolean {
    const key = [...Array.from(sceneSize), caustics].join();
    if (this.map?.key === key) return false;
    this.map?.texture.destroy();
    this.map?.buffers.forEach((buffer) => buffer.destroy());
    const texels = Array.from(sceneSize, (pixels) =>
      Math.max(Math.ceil(MARGIN * pixels / (PIXELS_PER_TEXEL * TEXEL_MULTIPLE)), 1) * TEXEL_MULTIPLE) as [number, number];
    const texture = this.device.createTexture({
      size: texels, format: FORMAT, mipLevelCount: LEVELS, usage: 0x10 | 0x04,
    });
    const levels = Array.from({ length: LEVELS }, (_, level) =>
      texture.createView({ baseMipLevel: level, mipLevelCount: 1 }));
    const gridStep = GRID_STEPS[caustics];
    const bandRows = BAND_ROWS[caustics];
    const bands = texels[1] / (gridStep * bandRows);
    const buffer = (size: number, usage: number) => this.device.createBuffer({ size, usage });
    const gridUniform = buffer(32, 0x40 | 0x08);
    this.device.queue.writeBuffer(gridUniform, 0,
      new Uint32Array([texels[0], texels[1], gridStep, bandRows, caustics === "off" ? 0 : 1, 0, 0, 0]));
    const frame = buffer(32, 0x80);
    const draws = buffer(DRAWS_BYTES, 0x80 | 0x100 | 0x08);
    const bandMarks = buffer(4 * bands, 0x80);
    const bandList = buffer(4 * bands, 0x80);
    this.map = {
      key,
      caustics,
      cells: [texels[0] / gridStep, texels[1] / gridStep],
      bandRows,
      texture,
      view: texture.createView(),
      levels,
      mipInputs: levels.slice(0, -1).map((finer) => this.device.createBindGroup({
        layout: this.mip.getBindGroupLayout(0),
        entries: [{ binding: 0, resource: finer }, { binding: 1, resource: this.mipSampler }],
      })),
      buffers: [gridUniform, frame, draws, bandMarks, bandList],
      gridUniform,
      frame,
      draws,
      bandMarks,
      bands: bandList,
    };
    this.input = undefined;
    return true;
  }

  sceneEntries(): GPUBindGroupEntry[] {
    return [
      { binding: 21, resource: this.map!.view },
      { binding: 22, resource: this.sampler },
      { binding: 30, resource: { buffer: this.map!.draws } },
    ];
  }

  // Binds the pass to the scene's resources among `sceneEntries`.
  bind(sceneEntries: GPUBindGroupEntry[]): void {
    const map = this.map!;
    const scene = [
      ...sceneEntries.filter((entry) => SCENE_BINDINGS.includes(entry.binding)),
      { binding: 23, resource: { buffer: map.gridUniform } },
    ];
    this.input = {
      compute: this.device.createBindGroup({ layout: this.computeLayout, entries: [
        ...scene,
        { binding: 24, resource: { buffer: map.frame } },
        { binding: 25, resource: { buffer: map.draws } },
        { binding: 26, resource: { buffer: map.bandMarks } },
        { binding: 27, resource: { buffer: map.bands } },
      ] }),
      render: this.device.createBindGroup({ layout: this.renderLayout, entries: [
        ...scene,
        { binding: 28, resource: { buffer: map.frame } },
        { binding: 29, resource: { buffer: map.bands } },
      ] }),
    };
  }

  // A map without caustics and without `boats` shading the bed only zeroes its
  // draws, so the scene reads none of it.
  encode(encoder: GPUCommandEncoder, boats: boolean): void {
    const map = this.map!;
    if (map.caustics === "off" && !boats) {
      encoder.clearBuffer(map.draws);
      return;
    }
    const input = this.input!;
    const pass = encoder.beginComputePass();
    pass.setBindGroup(0, input.compute);
    pass.setPipeline(this.frameConstants);
    pass.dispatchWorkgroups(1);
    pass.setPipeline(this.classify);
    pass.dispatchWorkgroups(
      Math.ceil(Math.ceil((map.cells[0] + 1) / PATCH) / 8),
      Math.ceil(Math.ceil((map.cells[1] + 1) / PATCH) / 8),
    );
    pass.setPipeline(this.listBands);
    pass.dispatchWorkgroups(Math.ceil(map.cells[1] / map.bandRows / 64));
    pass.setPipeline(this.finishDraws);
    pass.dispatchWorkgroups(1);
    pass.end();
    map.levels.forEach((view, level) => {
      const pass = encoder.beginRenderPass({ colorAttachments: [{
        view, loadOp: level ? "load" : "clear", storeOp: "store", clearValue: [0, 0, 0, 0],
      }] });
      if (level === 0) {
        pass.setBindGroup(0, input.render);
        pass.setPipeline(this.level);
        pass.drawIndirect(map.draws, 0);
        pass.setPipeline(this.strip);
        pass.drawIndirect(map.draws, DRAW_BYTES);
      } else {
        pass.setPipeline(this.mip);
        pass.setBindGroup(0, map.mipInputs[level - 1]!);
        pass.drawIndirect(map.draws, 2 * DRAW_BYTES);
      }
      pass.end();
    });
  }
}
