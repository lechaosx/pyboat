import { vision_shader_source } from "browser/playground";
import { boatPictureEntries } from "./boat.ts";

export class VisionPass {
  private readonly device: GPUDevice;
  private readonly inputLayout: GPUBindGroupLayout;
  private readonly finishLayout: GPUBindGroupLayout;
  private readonly stateLayout: GPUBindGroupLayout;
  private readonly state: GPUBindGroup;
  private readonly sampler: GPUSampler;
  private readonly shader: GPUShaderModule;
  private readonly boatLayout: GPUBindGroupLayout;
  private readonly firstMipPipeline: GPURenderPipeline;
  private readonly mipPipeline: GPURenderPipeline;
  private readonly noBoats: GPUBindGroup;
  private readonly cloudLayout: GPUBindGroupLayout;
  private readonly noClouds: GPUBindGroup;
  private readonly outputs = new Map<GPUTextureFormat, GPURenderPipeline>();
  private targets: {
    sizes: number[];
    textures: GPUTexture[]; outputSize: GPUBuffer;
    colorView: GPUTextureView; luminanceView: GPUTextureView;
    /** The picture's blurred levels, from half the output's size down. */
    blurred: [GPUTextureView, GPUTextureView][];
    inputs: GPUBindGroup[]; all: GPUBindGroup;
  } | undefined;

  constructor(device: GPUDevice, scene: GPUBuffer, adaptation: GPUTextureView) {
    this.device = device;
    this.shader = device.createShaderModule({ code: vision_shader_source() });
    this.stateLayout = device.createBindGroupLayout({ entries: [
      { binding: 0, visibility: 2, buffer: { type: "uniform" } },
      { binding: 7, visibility: 2, texture: { sampleType: "unfilterable-float" } },
    ] });
    this.state = device.createBindGroup({ layout: this.stateLayout, entries: [
      { binding: 0, resource: { buffer: scene } }, { binding: 7, resource: adaptation },
    ] });
    const inputEntries: GPUBindGroupLayoutEntry[] = [
      { binding: 0, visibility: 2, texture: { sampleType: "float" } },
      { binding: 1, visibility: 2, texture: { sampleType: "float" } },
      { binding: 2, visibility: 2, sampler: { type: "filtering" } },
      { binding: 3, visibility: 2, buffer: { type: "uniform" } },
    ];
    this.inputLayout = device.createBindGroupLayout({ entries: inputEntries });
    this.finishLayout = device.createBindGroupLayout({ entries: [...inputEntries,
      { binding: 4, visibility: 2, texture: { sampleType: "float" } },
      { binding: 5, visibility: 2, texture: { sampleType: "float" } },
    ] });
    this.sampler = device.createSampler({ magFilter: "linear", minFilter: "linear" });
    this.boatLayout = device.createBindGroupLayout({ entries: boatPictureEntries });
    const nothing = device.createTexture({ size: [1, 1], format: "rgba8unorm", usage: 0x04 }).createView();
    this.noBoats = device.createBindGroup({ layout: this.boatLayout, entries: [
      { binding: 0, resource: nothing }, { binding: 1, resource: { buffer: device.createBuffer({ size: 32, usage: 0x40 }) } }, { binding: 2, resource: nothing },
    ] });
    const cloudTextures = [0, 1];
    this.cloudLayout = device.createBindGroupLayout({ entries: cloudTextures.map((binding) => ({ binding, visibility: 2, texture: { sampleType: "float" } })) });
    this.noClouds = device.createBindGroup({ layout: this.cloudLayout, entries: cloudTextures.map((binding) => ({ binding, resource: nothing })) });
    const mipFormats: GPUTextureFormat[] = ["rgba16float", "rg16float"];
    this.firstMipPipeline = this.pipeline("vision_downsample", this.inputLayout, mipFormats, { FIRST_VISION_MIP: 1 });
    this.mipPipeline = this.pipeline("vision_downsample", this.inputLayout, mipFormats);
  }

  private pipeline(entryPoint: string, inputs: GPUBindGroupLayout, formats: GPUTextureFormat[], constants?: Record<string, number>): GPURenderPipeline {
    return this.device.createRenderPipeline({
      layout: this.device.createPipelineLayout({ bindGroupLayouts: [this.stateLayout, inputs, this.boatLayout, this.cloudLayout] }),
      vertex: { module: this.shader, entryPoint: "vision_vertex" },
      fragment: { module: this.shader, entryPoint, ...(constants ? { constants } : {}), targets: formats.map((format) => ({ format })) },
    });
  }

  releaseTargets(): void {
    if (this.targets) {
      for (const resource of [...this.targets.textures, this.targets.outputSize]) resource.destroy();
      this.targets = undefined;
    }
  }

  /** Sizes the targets to the scene and to the output, which can be finer. */
  size(scene: [number, number], output: [number, number]): void {
    const sizes = [...scene, ...output];
    if (this.targets?.sizes.every((v, i) => v === sizes[i])) return;
    this.releaseTargets();
    const half = output.map((v) => Math.max(1, Math.floor(v / 2))) as [number, number];
    const levels = Math.floor(Math.log2(Math.max(...half))) + 1;
    const texture = (extent: [number, number], mipLevelCount: number, format: GPUTextureFormat) =>
      this.device.createTexture({ size: extent, mipLevelCount, format, usage: 0x10 | 0x04 });
    const color = texture(scene, 1, "rgba16float"), luminance = texture(scene, 1, "rg16float");
    const blurredColor = texture(half, levels, "rgba16float"), blurredLuminance = texture(half, levels, "rg16float");
    const outputSize = this.device.createBuffer({ size: 16, usage: 0x40 | 0x08 });
    this.device.queue.writeBuffer(outputSize, 0, new Float32Array(output));
    const colorView = color.createView(), luminanceView = luminance.createView();
    const blurred = Array.from({ length: levels }, (_, baseMipLevel): [GPUTextureView, GPUTextureView] =>
      [blurredColor.createView({ baseMipLevel, mipLevelCount: 1 }), blurredLuminance.createView({ baseMipLevel, mipLevelCount: 1 })]);
    const input = (color: GPUTextureView, luminance: GPUTextureView): GPUBindGroupEntry[] =>
      [{ binding: 0, resource: color }, { binding: 1, resource: luminance }, { binding: 2, resource: this.sampler }, { binding: 3, resource: { buffer: outputSize } }];
    const scenePicture = input(colorView, luminanceView);
    this.targets = {
      sizes, textures: [color, luminance, blurredColor, blurredLuminance], outputSize, colorView, luminanceView, blurred,
      inputs: [scenePicture, ...blurred.slice(0, -1).map((views) => input(...views))].map((entries) => this.device.createBindGroup({ layout: this.inputLayout, entries })),
      all: this.device.createBindGroup({ layout: this.finishLayout, entries: [...scenePicture, { binding: 4, resource: blurredColor.createView() }, { binding: 5, resource: blurredLuminance.createView() }] }),
    };
  }

  get colorView(): GPUTextureView { return this.targets!.colorView; }
  get luminanceView(): GPUTextureView { return this.targets!.luminanceView; }

  /** Shows the scene with `boats`, `BoatPass.picture`, on `output`. */
  encode(encoder: GPUCommandEncoder, boats: GPUBindGroup | undefined, output: GPUTextureView, format: GPUTextureFormat, timestampWrites?: GPURenderPassTimestampWrites): void {
    const targets = this.targets!;
    for (const [level, views] of targets.blurred.entries()) {
      const pass = encoder.beginRenderPass({ colorAttachments: views.map((view) => ({ view, loadOp: "clear", storeOp: "store" })) });
      pass.setPipeline(level === 0 ? this.firstMipPipeline : this.mipPipeline); pass.setBindGroup(0, this.state); pass.setBindGroup(1, targets.inputs[level]!); pass.setBindGroup(2, boats ?? this.noBoats); pass.setBindGroup(3, this.noClouds); pass.draw(3); pass.end();
    }
    let pipeline = this.outputs.get(format);
    if (!pipeline) { pipeline = this.pipeline("vision_finish", this.finishLayout, [format]); this.outputs.set(format, pipeline); }
    const pass = encoder.beginRenderPass({ colorAttachments: [{ view: output, loadOp: "clear", storeOp: "store" }], ...(timestampWrites ? { timestampWrites } : {}) });
    pass.setPipeline(pipeline); pass.setBindGroup(0, this.state); pass.setBindGroup(1, targets.all); pass.setBindGroup(2, boats ?? this.noBoats); pass.setBindGroup(3, this.noClouds); pass.draw(3); pass.end();
  }
}
