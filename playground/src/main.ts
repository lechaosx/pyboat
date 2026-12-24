import { VisionPass } from "./vision";
import {
  PlaygroundAdaptationClock,
  PlaygroundLightningClock,
  PlaygroundBakedSurface,
  PlaygroundFieldGridHistory,
  PlaygroundFramePacer,
  PlaygroundResolutionController,
  PlaygroundTerrainCache,
  adapting_field_blur_shader_source,
  adapting_field_texels,
  view_picture_instance,
  baked_surface_shader_source,
  environment_field_shader_source,
  environment_field_texture_size,
  landform_horizon_layer,
  landform_horizon_shader_source,
  occluder_field_shader_source,
  occluder_field_texture_size,
  playground_baked_surface_fill_bytes,
  playground_baked_surface_shader_source,
  playground_diagnostic_shader_source,
  playground_direct_terrain_depth_shader_source,
  playground_find_place,
  playground_landform_horizon_shader_source,
  playground_occluder_field_shader_source,
  playground_open_water_shares,
  playground_open_water_size,
  playground_scene_render_size,
  playground_scene_shader_source,
  playground_scene_uniform_bytes,
  playground_scene_uniforms,
  playground_startup_shader_source,
  playground_terrain_cache_fill_bytes,
  playground_terrain_elevation_m,
  production_camera_height_m,
  production_scene_shader_source,
  wave_grid_layer,
  sample_playground_view_cloud_state,
  sample_playground_world_geometry,
  sample_playground_world_phases,
  terrain_cache_shader_source,
  terrain_depth_shader_source,
  terrain_cache_texture_size,
  upscale_shader_source,
  wave_tile_shader_source,
  wave_tile_texture_size,
  playground_boat_shadow_coverage_shader_source,
  graphics_preset_detail,
} from "browser/playground";
import {
  advanceFixedClock,
  fixedClockFraction,
  fixedTickSeconds,
  fixedTicksPerSecond,
  type FixedClock,
} from "./fixed-clock";
import { CloudMotion } from "./cloud-motion";
import { boundedCanvasDimensions } from "./canvas-dimensions";
import {
  droneAnchorShiftM,
  droneCameraShowing,
  droneFieldOfViewDegrees,
  droneViewHeightLimitsM,
  droneViewHeightM,
  droneViewScaleM,
  type DroneCamera,
} from "./drone-camera";
import { levels, lookOf, sceneFromQuery, sceneQuery, type Detail, type DetailPresets, type Scene } from "./link";
import { Panel, type State } from "./panel";
import { knownScenes } from "./scenes";
import { readingsAt } from "./readings";
import { startRenderLoop } from "./render-loop";
import {
  advanceProceduralTimeSeconds,
  maximumProceduralTimeSeconds,
} from "./world-date";
import {
  mapShaders,
  type DiagnosticSelection,
} from "./diagnostics";
import {
  benchSettings,
  summarizeScenario,
  type BenchScenario,
  type FrameSample,
  type PassTimes,
  type ScenarioSummary,
} from "./bench";
import benchScenarios from "./bench-scenarios.json" with { type: "json" };
import { BoatPass, DrivingBoat, lanternLayoutEntries, type BoatWorld } from "./boat";
import { BedLight } from "./bed-light";
import "./style.css";

const bench = benchSettings(location.search);
// The bench times the shipped shaders, which leave group 1 empty.
const productionShaders = Boolean(bench);

const occluderFieldLayers = [
  { name: "Sun cloud shadow", color: "#ff9e38" },
  { name: "Moon cloud shadow", color: "#8cb8ff" },
  { name: "Landform", color: "#33bf4d" },
  { name: "Sun landform horizon", color: "#ffd84d" },
  { name: "Moon landform horizon", color: "#7f8cff" },
] as const;
const landformHorizonLayer = landform_horizon_layer();
const waveGridLayer = wave_grid_layer();

// The game's world is this wide, and this high from pole to pole.
const worldSizeM = 64_000;

const maximumPixelRatio = 2;

const detailPresets = Object.fromEntries(levels.map((level) => [
  level,
  Object.fromEntries(new URLSearchParams(graphics_preset_detail(level))) as Detail,
])) as DetailPresets;

const defaults: State = {
  seed: "0x5eed",
  cameraX: 0,
  cameraY: 0,
  cameraHeightM: production_camera_height_m(),
  fieldOfViewDegrees: droneFieldOfViewDegrees(480, production_camera_height_m()),
  worldTimeScale: 1,
  worldTimeSeconds: 37,
  ...detailPresets.high,
  renderScale: 1,
  autoResolution: false,
  fps: 0,
  diagnostic: "scene",
  check: "none",
};

const state: State = { ...defaults };

const canvas = document.querySelector<HTMLCanvasElement>("#preview");
const status = document.querySelector<HTMLElement>("#status");
const scaleLine = document.querySelector<HTMLElement>("#scale-line");
const scaleLabel = document.querySelector<HTMLElement>("#scale-label");
const gridInfo = document.querySelector<HTMLElement>("#grid-info");
const playgroundMain = document.querySelector<HTMLElement>("main");
if (!canvas || !status || !scaleLine || !scaleLabel || !gridInfo || !playgroundMain) {
  throw new Error("Playground page is incomplete");
}
const previewCanvas = canvas;
const statusElement = status;
const scaleLineElement = scaleLine;
const scaleLabelElement = scaleLabel;
const gridInfoElement = gridInfo;
const playgroundMainElement = playgroundMain;

function setStatus(message: string): void {
  statusElement.textContent = message;
  statusElement.hidden = !message;
}

let renderedCameraX = 0;
let renderedCameraY = 0;
const cloudMotion = new CloudMotion();
let adaptationClock = new PlaygroundAdaptationClock();

function boatWorld(): BoatWorld {
  return { width: worldSizeM, height: worldSizeM, seed: parsedSeed(), tick: BigInt(Math.round(state.worldTimeSeconds * fixedTicksPerSecond)) };
}
const drivingBoat = new DrivingBoat(previewCanvas, boatWorld, () => [state.cameraX, state.cameraY], ([x, y], tick, lengthM) => {
  state.worldTimeSeconds = Number(tick) / fixedTicksPerSecond;
  state.cameraX = x; state.cameraY = y;
  state.cameraHeightM = production_camera_height_m();
  state.fieldOfViewDegrees = droneFieldOfViewDegrees(Math.max(15, lengthM * 2.5), state.cameraHeightM);
  state.diagnostic = "scene";
}, (_active, paused) => {
  state.worldTimeScale = paused ? 0 : 1;
});

function currentScene(): Scene {
  const boat = drivingBoat.sailing;
  // Opening the scene starts the boat at its centre.
  const [x, y] = drivingBoat.driver?.state() ?? [state.cameraX, state.cameraY];
  return {
    ...lookOf(state),
    seed: state.seed,
    x: x!,
    y: y!,
    view: viewHeightM(),
    height: state.cameraHeightM,
    time: state.worldTimeSeconds,
    clock: state.worldTimeScale,
    ...(boat && { boat }),
  };
}
const dinghy = knownScenes.find(({ id }) => id === "boat-shallows")!;
const defaultScene: Scene = {
  ...currentScene(),
  seed: dinghy.seed,
  x: dinghy.x,
  y: dinghy.y,
  view: dinghy.view,
  time: dinghy.time,
  boat: { ...drivingBoat.steering, course: dinghy.course! },
};

type Place = Pick<Scene, "seed" | "x" | "y" | "view" | "time"> & { height?: number };
function goTo({ seed, x, y, view, time, height = production_camera_height_m() }: Place, sail?: Parameters<DrivingBoat["sail"]>[0]): void {
  drivingBoat.leave();
  Object.assign(state, { seed, cameraX: x, cameraY: y, worldTimeSeconds: time, worldTimeScale: 1, diagnostic: "scene" });
  if (sail) drivingBoat.sail(sail);
  show(droneCameraShowing({ heightM: height, fieldOfViewDegrees: 0 }, view));
}

/** Shows the scene and chooses its boat, which doesn't sail yet. */
function openScene(scene: Scene): void {
  goTo(scene);
  Object.assign(state, lookOf(scene));
  state.worldTimeScale = scene.clock;
  if (scene.boat) drivingBoat.choose(scene.boat);
}

const linkedScene = sceneFromQuery(location.search, defaultScene, detailPresets);
const viewShown = () => [state.seed, state.cameraX, state.cameraY, state.cameraHeightM, state.fieldOfViewDegrees].join();
if (!bench) openScene(linkedScene);
const linkedView = viewShown();
const panel = new Panel({
  state,
  details: detailPresets,
  gameCameraHeightM: production_camera_height_m(),
  worldSizeM,
  boat: drivingBoat,
  open: ({ course, ...place }) => goTo(place, course === undefined ? undefined : { shape: "Dinghy", course }),
  find: (condition) => {
    const { seed, cameraX, cameraY, worldTimeSeconds, cameraHeightM } = state;
    // The finder judges what the view shows. A closer view would pass by a beach
    // nearby for one far away that fills it; one of kilometres finds nothing or
    // holds the page for seconds.
    const view = 240;
    const place = playground_find_place(parsedSeed(), cameraX, cameraY, view, worldTimeSeconds, condition);
    if (!place) return "none";
    const [x, y, time] = [place[0]!, place[1]!, place[2]!];
    if (x === Math.fround(cameraX) && y === Math.fround(cameraY) && time === worldTimeSeconds) {
      show(droneCameraShowing(droneCamera(), view));
      state.worldTimeScale = Math.min(state.worldTimeScale, 1);
      return "here";
    }
    goTo({ seed, x, y, view, time, height: cameraHeightM });
    return "found";
  },
  link: () => sceneQuery(currentScene(), defaultScene, detailPresets),
  readings: (time, x, y) => readingsAt(worldSizeM, parsedSeed(), ...splitTick(time), x, y),
  phases: (time) => {
    const phases = sample_playground_world_phases(time);
    return { day: phases[0]!, moon: phases[3]! };
  },
});
let boatPass: BoatPass | undefined;
let boatSurface: GPUTexture | undefined;
let unreadLuminance: GPUTexture | undefined;
let boatSurfaceView: GPUTextureView | undefined;

type ViewPoint = [x: number, y: number];
// Beyond it a dinghy is too small to see what its sail does.
const widestPairViewM = 120;
// The canvas fills the window and the controls lie over it, so the chosen place
// stands in the middle of what they leave free, not of the canvas.
const freeView = document.querySelector<HTMLElement>(".view")!;
let place: ViewPoint = [0, 0];
if (!bench) new ResizeObserver(() => {
  const rect = freeView.getBoundingClientRect();
  place = canvasViewPoint({ clientX: rect.left + rect.width / 2, clientY: rect.top + rect.height / 2 });
}).observe(freeView);
/** Where the camera hovers, which puts the chosen place at `place`. */
function hover(): ViewPoint {
  return [
    state.cameraX - place[0] * canvasAspect() * viewHeightM(),
    state.cameraY - place[1] * viewHeightM(),
  ];
}
/** Widens the view until two boats this far apart fit between the controls. */
function showBoth(apartX: number, apartY: number, lengthM: number): void {
  const pixelsPerM = Math.min(
    freeView.clientWidth / (apartX + 3 * lengthM),
    freeView.clientHeight / (apartY + 3 * lengthM),
  );
  const heightM = Math.min(widestPairViewM, previewCanvas.clientHeight / pixelsPerM);
  if (heightM > viewHeightM()) state.fieldOfViewDegrees = droneFieldOfViewDegrees(heightM, state.cameraHeightM);
}
// Where the pointers held on the canvas are, at most two.
const pointers = new Map<number, ViewPoint>();
let dragElevationM = 0;

function canvasViewPoint(event: Pick<MouseEvent, "clientX" | "clientY">): ViewPoint {
  const rect = previewCanvas.getBoundingClientRect();
  return [
    (event.clientX - rect.left) / rect.width - 0.5,
    0.5 - (event.clientY - rect.top) / rect.height,
  ];
}

// Canvas view x arrives in image widths; the pick takes image heights.
function viewPointElevationM(viewX: number, viewY: number, aspect: number): number {
  return playground_terrain_elevation_m(
    worldSizeM,
    worldSizeM,
    parsedSeed(),
    ...hover(),
    state.cameraHeightM,
    viewHeightM(),
    viewX * aspect,
    viewY,
    previewCanvas.height,
  );
}

function canvasAspect(): number {
  return previewCanvas.clientWidth / previewCanvas.clientHeight;
}

function gestureCentre(): ViewPoint {
  const points = [...pointers.values()];
  const mean = (axis: 0 | 1) => points.reduce((sum, point) => sum + point[axis], 0) / points.length;
  return [mean(0), mean(1)];
}

function gestureSpread(): number {
  const [a, b] = [...pointers.values()];
  return a && b ? Math.hypot((a[0] - b[0]) * canvasAspect(), a[1] - b[1]) : 0;
}

function show(camera: DroneCamera): void {
  state.cameraHeightM = camera.heightM;
  state.fieldOfViewDegrees = camera.fieldOfViewDegrees;
}

function showAt(camera: DroneCamera, [viewX, viewY]: ViewPoint): void {
  const aspect = canvasAspect();
  const shiftM = droneAnchorShiftM(droneCamera(), camera, viewPointElevationM(viewX, viewY, aspect));
  const widerM = droneViewHeightM(camera) - viewHeightM();
  state.cameraX += (viewX * shiftM + place[0] * widerM) * aspect;
  state.cameraY += viewY * shiftM + place[1] * widerM;
  show(camera);
}

function zoomAt(scale: number, point: ViewPoint): void {
  const viewHeight = viewHeightM() * scale;
  const { min, max } = droneViewHeightLimitsM;
  if (viewHeight >= min && viewHeight <= max) showAt(droneCameraShowing(droneCamera(), viewHeight), point);
}

function anchorDrag(): void {
  previewCanvas.classList.toggle("dragging", pointers.size > 0);
  if (pointers.size > 0) dragElevationM = viewPointElevationM(...gestureCentre(), canvasAspect());
}

previewCanvas.addEventListener("pointerdown", (event) => {
  if (event.button !== 0 || pointers.size === 2) return;
  previewCanvas.setPointerCapture(event.pointerId);
  pointers.set(event.pointerId, canvasViewPoint(event));
  if (pointers.size === 2) drivingBoat.releaseStick();
  anchorDrag();
});
previewCanvas.addEventListener("pointermove", (event) => {
  if (!pointers.has(event.pointerId)) return;
  const [fromX, fromY] = gestureCentre();
  const fromSpread = gestureSpread();
  pointers.set(event.pointerId, canvasViewPoint(event));
  const spread = gestureSpread();
  if (!drivingBoat.driving) {
    drivingBoat.following = false;
    const [toX, toY] = gestureCentre();
    const scaleM = droneViewScaleM(droneCamera(), dragElevationM);
    state.cameraX -= (toX - fromX) * scaleM * canvasAspect();
    state.cameraY -= (toY - fromY) * scaleM;
  }
  if (fromSpread > 0 && spread > 0) zoomAt(fromSpread / spread, gestureCentre());
});
function finishDrag(event: PointerEvent): void {
  if (pointers.delete(event.pointerId)) anchorDrag();
}
previewCanvas.addEventListener("pointerup", finishDrag);
previewCanvas.addEventListener("pointercancel", finishDrag);
// Browsers turn Shift+wheel into horizontal scrolling.
previewCanvas.addEventListener("wheel", (event) => {
  event.preventDefault();
  const delta = event.shiftKey ? event.deltaY || event.deltaX : event.deltaY;
  const pixels = delta * (event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? previewCanvas.clientHeight : 1);
  // A trackpad's pinch arrives as a wheel with Ctrl and small steps.
  const scale = Math.exp(pixels * (event.ctrlKey ? 0.01 : 0.001));
  const point = canvasViewPoint(event);
  if (event.shiftKey) {
    const heightM = Math.min(1e6, Math.max(1, state.cameraHeightM * scale));
    showAt(droneCameraShowing({ ...droneCamera(), heightM }, viewHeightM()), point);
  } else zoomAt(scale, point);
}, { passive: false });

function droneCamera(): DroneCamera {
  return { heightM: state.cameraHeightM, fieldOfViewDegrees: state.fieldOfViewDegrees };
}

function viewHeightM(): number {
  return droneViewHeightM(droneCamera());
}

async function showStartupPhase(message: string): Promise<void> {
  setStatus(message);
  await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
}

await showStartupPhase("Requesting WebGPU adapter…");
const gpu = navigator.gpu;
if (!gpu) throw new Error("WebGPU is unavailable");
const adapter = await gpu.requestAdapter({ powerPreference: "high-performance" });
if (!adapter) throw new Error("No WebGPU adapter available");
const adapterName = adapter.info?.description
  || adapter.info?.device
  || adapter.info?.architecture
  || adapter.info?.vendor
  || "WebGPU adapter";
await showStartupPhase("Creating WebGPU device…");
const timestampQueriesSupported = adapter.features.has("timestamp-query");
const device = await adapter.requestDevice({
  requiredFeatures: timestampQueriesSupported ? ["timestamp-query"] : [],
});
let renderLoopActive = true;
function stopRendering(message: string): void {
  if (!renderLoopActive) return;
  renderLoopActive = false;
  setStatus(message);
}
function endGpuSession(message: string): void {
  stopRendering(message);
  device.destroy();
}
if (import.meta.hot) {
  import.meta.hot.dispose(() => endGpuSession("WebGPU session ended"));
}
window.addEventListener(
  "pagehide",
  () => endGpuSession("WebGPU session ended; reload to resume"),
  { once: true },
);
void device.lost.then(() => {
  stopRendering("WebGPU device lost; reload to resume");
});
const context = previewCanvas.getContext("webgpu") as GPUCanvasContext;
const formatName = gpu.getPreferredCanvasFormat();
const sdrViewFormat = `${formatName}-srgb` as GPUTextureFormat;
let hdrSupported = false;
if (window.matchMedia("(dynamic-range: high)").matches) {
  try {
    context.configure({
      device, format: "rgba16float", alphaMode: "opaque",
      toneMapping: { mode: "extended" },
    });
    hdrSupported = context.getConfiguration?.()?.toneMapping?.mode === "extended";
  } catch {
    hdrSupported = false;
  }
}
let canvasHdr = hdrSupported;
function configureCanvas(hdr: boolean): void {
  context.configure(hdr ? {
    device, format: "rgba16float", alphaMode: "opaque",
    toneMapping: { mode: "extended" },
  } : {
    device, format: formatName, viewFormats: [sdrViewFormat], alphaMode: "opaque",
  });
  canvasHdr = hdr;
}
configureCanvas(hdrSupported);

await showStartupPhase("Creating startup shader…");
const startupShader = device.createShaderModule({ code: playground_startup_shader_source() });
const surfaceHeightPipelines = new WeakSet<GPURenderPipeline>();
const visionPipelines = new WeakSet<GPURenderPipeline>();
const stripPipelines = new WeakSet<GPURenderPipeline>();
const arrayTexture = (binding: number, sampleType: GPUTextureSampleType): GPUBindGroupLayoutEntry =>
  ({ binding, visibility: 2, texture: { sampleType, viewDimension: "2d-array" } });
// Every input that the scenes, their illumination passes and the diagnostics
// may read. An inferred layout leaves out what its shader doesn't read, so a
// shader that stops reading an input would no longer accept their bind group.
const sceneLayout = device.createBindGroupLayout({ entries: [
  { binding: 0, visibility: 3, buffer: { type: "uniform" } },
  { ...arrayTexture(1, "unfilterable-float"), visibility: 3 },
  arrayTexture(2, "float"),
  { binding: 3, visibility: 2, sampler: {} },
  arrayTexture(4, "unfilterable-float"),
  arrayTexture(5, "unfilterable-float"),
  arrayTexture(6, "unfilterable-float"),
  { binding: 7, visibility: 2, texture: { sampleType: "unfilterable-float" } },
  { binding: 8, visibility: 3, texture: { sampleType: "depth" } },
  arrayTexture(9, "depth"),
  { binding: 10, visibility: 2, buffer: { type: "uniform" } },
  arrayTexture(11, "float"),
  { binding: 12, visibility: 2, sampler: {} },
  { binding: 13, visibility: 2, buffer: { type: "uniform" } },
  { binding: 14, visibility: 2, texture: {} },
  { binding: 15, visibility: 2, sampler: {} },
  { binding: 16, visibility: 2, sampler: {} },
  ...lanternLayoutEntries,
  { binding: 21, visibility: 2, texture: {} },
  { binding: 22, visibility: 2, sampler: {} },
  { binding: 30, visibility: 2, buffer: { type: "read-only-storage" } },
  { binding: 31, visibility: 2, texture: {} },
  { binding: 32, visibility: 2, sampler: {} },
  arrayTexture(33, "uint"),
] });
const playgroundLayout = device.createBindGroupLayout({ entries: [
  { binding: 0, visibility: 2, buffer: { type: "uniform" } },
] });
const scenePipelineLayout = device.createPipelineLayout({ bindGroupLayouts: [sceneLayout, playgroundLayout] });
function createPlaygroundPipeline(
  shader: GPUShaderModule,
  entryPoint: string,
  constants?: Record<string, number>,
  format?: GPUTextureFormat,
): Promise<GPURenderPipeline> {
  const vision = entryPoint === "fragment_playground_vision" || entryPoint === "fragment_vision";
  const illumination = entryPoint.endsWith("_illumination");
  const writesSurface = vision || entryPoint === "fragment_playground_scene" || entryPoint === "fragment";
  const strips = entryPoint === "fragment_vision" || entryPoint === "fragment";
  return device.createRenderPipelineAsync({
    layout: entryPoint === "fragment_playground_startup" ? "auto" : scenePipelineLayout,
    vertex: {
      module: shader,
      entryPoint: strips ? "vertex_scene" : "vertex",
      buffers: strips ? [] : [{
        arrayStride: 24,
        attributes: [
          { shaderLocation: 0, offset: 0, format: "float32x2" },
          { shaderLocation: 1, offset: 8, format: "float32x3" },
          { shaderLocation: 2, offset: 20, format: "float32" },
        ],
      }],
    },
    fragment: {
      module: shader,
      entryPoint,
      ...(constants ? { constants } : {}),
      targets: [{ format: vision ? "rgba16float" : format ?? (hdrSupported && (
        entryPoint === "fragment_playground_scene"
          || entryPoint === "fragment_playground_startup"
          || entryPoint === "fragment"
      ) ? "rgba16float" : sdrViewFormat) }, ...(writesSurface ? [{ format: "r16float" as GPUTextureFormat }, { format: "rg16float" as GPUTextureFormat }] : []), ...(illumination ? [{ format: "rgba32float" as GPUTextureFormat }] : [])],
    },
    primitive: { topology: strips ? "triangle-strip" : "triangle-list" },
  }).then((pipeline) => {
    if (strips) stripPipelines.add(pipeline);
    if (writesSurface) surfaceHeightPipelines.add(pipeline);
    if (vision) visionPipelines.add(pipeline);
    return pipeline;
  });
}
await showStartupPhase("Compiling startup pipeline…");
const startupPipeline = await createPlaygroundPipeline(
  startupShader,
  "fragment_playground_startup",
);

const vertices = new Float32Array([
  -1, -1, 0, 0, 0, 1, 1, -1, 0, 0, 0, 1, -1, 1, 0, 0, 0, 1,
  -1, 1, 0, 0, 0, 1, 1, -1, 0, 0, 0, 1, 1, 1, 0, 0, 0, 1,
]);
const vertexBuffer = device.createBuffer({ size: vertices.byteLength, usage: 0x20 | 0x08 });
device.queue.writeBuffer(vertexBuffer, 0, vertices);
const upscaleShader = device.createShaderModule({ code: upscale_shader_source() });
type UpscalePipelines = { easu: GPURenderPipeline; rcas: GPURenderPipeline };
const upscalePipelines = new Map<GPUTextureFormat, UpscalePipelines>();
type UpscaleTargets = {
  key: string;
  textures: GPUTexture[];
  pipelines: UpscalePipelines;
  sceneView: GPUTextureView;
  easuInput: GPUBindGroup;
  easuOutput: GPUTextureView;
  rcasInput: GPUBindGroup;
};
let upscaleTargets: UpscaleTargets | undefined;
// Normal vision filters linear eye RGB before the shoulder; inspection keeps
// its display encoding. Both use non-sRGB texture views.
function prepareUpscale(sceneWidth: number, sceneHeight: number, vision: boolean): UpscaleTargets {
  const format: GPUTextureFormat = vision || canvasHdr ? "rgba16float" : formatName;
  const key = [sceneWidth, sceneHeight, previewCanvas.width, previewCanvas.height, format].join();
  if (upscaleTargets?.key === key) return upscaleTargets;
  for (const texture of upscaleTargets?.textures ?? []) texture.destroy();
  let pipelines = upscalePipelines.get(format);
  if (!pipelines) {
    const pipeline = (entryPoint: string) => device.createRenderPipeline({
      layout: "auto",
      vertex: { module: upscaleShader, entryPoint: "fullscreen_vertex" },
      fragment: { module: upscaleShader, entryPoint, targets: [{ format }] },
      primitive: { topology: "triangle-list" },
    });
    pipelines = { easu: pipeline("easu"), rcas: pipeline("rcas") };
    upscalePipelines.set(format, pipelines);
  }
  const texture = (width: number, height: number, viewFormats: GPUTextureFormat[]) =>
    device.createTexture({ size: [width, height], format, usage: 0x10 | 0x04, viewFormats });
  const scene = texture(sceneWidth, sceneHeight, vision || canvasHdr ? [] : [sdrViewFormat]);
  const easuOutput = texture(previewCanvas.width, previewCanvas.height, []);
  const input = (pipeline: GPURenderPipeline, source: GPUTexture) => device.createBindGroup({
    layout: pipeline.getBindGroupLayout(0),
    entries: [{ binding: 0, resource: source.createView() }],
  });
  upscaleTargets = {
    key,
    textures: [scene, easuOutput],
    pipelines,
    sceneView: scene.createView({ format: vision || canvasHdr ? "rgba16float" : sdrViewFormat }),
    easuInput: input(pipelines.easu, scene),
    easuOutput: easuOutput.createView(),
    rcasInput: input(pipelines.rcas, easuOutput),
  };
  return upscaleTargets;
}
const framePacer = new PlaygroundFramePacer();
let renderDue = true;
let lastCompletionAt = 0;
let resolutionController: PlaygroundResolutionController | undefined;
let automaticRenderScale: number | undefined;
let sceneSize: Uint32Array = new Uint32Array([1, 1]);
function frameRateCap(): number | undefined {
  return state.fps > 0 ? state.fps : undefined;
}
let sceneUniforms: Uint8Array = new Uint8Array(playground_scene_uniform_bytes());
const lightningClock = new PlaygroundLightningClock();
const landformShadowReachM = 320;
const tuningFloats = new Float32Array(48);
const tuningUints = new Uint32Array(tuningFloats.buffer);
// `PlaygroundUniforms` with every layer and light shown. Only the capture tool
// turns them off.
tuningFloats.set([1, 1, landformShadowReachM, 0, 1, 0, 0, 0, 0, 1, 0, 0, 1, 1, 1, 1]);
tuningUints.set([1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0], 16);
tuningFloats.set([1, 1, 1, 1, 1, 1, 1, 1, 0, 1, 0, 0], 32);
const sceneBuffer = device.createBuffer({ size: sceneUniforms.byteLength, usage: 0x40 | 0x08 });
const playgroundBuffer = device.createBuffer({ size: tuningFloats.byteLength, usage: 0x40 | 0x08 });
// The scene's illumination over the view, and the eye's adapting field blurred
// from it, which scene compositions read at binding 7.
const [illuminationTexels, adaptingFieldTexels] = adapting_field_texels();
const illuminationView = device.createTexture({
  size: [illuminationTexels!, illuminationTexels!],
  format: "rgba32float",
  usage: 0x10 | 0x04,
}).createView();
const illuminationAirView = device.createTexture({
  size: [illuminationTexels!, illuminationTexels!],
  format: "rgba32float",
  usage: 0x10 | 0x04,
}).createView();
// The targets of the picture that the scene's own pipeline draws at the
// illumination's texels: its colour in either format, height and luminance.
const pictureView = (format: GPUTextureFormat, usage = 0x10) => device.createTexture({
  size: [illuminationTexels!, illuminationTexels!],
  format,
  usage,
}).createView();
const pictureColorViews = { vision: pictureView("rgba16float"), display: pictureView(hdrSupported ? "rgba16float" : sdrViewFormat) };
const pictureSurfaceView = pictureView("r16float");
const pictureLuminanceView = pictureView("rg16float", 0x10 | 0x04);
const adaptingField = device.createTexture({
  size: [3 * adaptingFieldTexels!, adaptingFieldTexels!],
  format: "rgba32float",
  usage: 0x10 | 0x04 | 0x01,
});
const adaptingFieldView = adaptingField.createView();
let visionPass: VisionPass | undefined;
const previousAdaptingField = device.createTexture({
  size: [3 * adaptingFieldTexels!, adaptingFieldTexels!],
  format: "rgba32float",
  usage: 0x04 | 0x02,
});
const adaptingFieldShader = device.createShaderModule({ code: adapting_field_blur_shader_source() });
const adaptingFieldPipeline = device.createRenderPipeline({
  layout: "auto",
  vertex: { module: adaptingFieldShader, entryPoint: "fullscreen_vertex" },
  fragment: {
    module: adaptingFieldShader,
    entryPoint: "blur_adapting_field",
    targets: [{ format: "rgba32float" }],
  },
  primitive: { topology: "triangle-list" },
});
const adaptingFieldBindGroups = [
  device.createBindGroup({
    layout: adaptingFieldPipeline.getBindGroupLayout(0),
    entries: [{ binding: 0, resource: { buffer: sceneBuffer } }],
  }),
  device.createBindGroup({
    layout: adaptingFieldPipeline.getBindGroupLayout(1),
    entries: [
      { binding: 0, resource: illuminationView },
      { binding: 1, resource: previousAdaptingField.createView() },
      { binding: 2, resource: pictureLuminanceView },
      { binding: 3, resource: illuminationAirView },
    ],
  }),
];
const environmentFieldView = device.createTexture({
  size: [...environment_field_texture_size()],
  format: "rgba32float",
  usage: 0x04 | 0x08,
}).createView({ dimension: "2d-array" });
const occluderFieldTexture = device.createTexture({
  size: [...occluder_field_texture_size()],
  format: "rgba16float",
  usage: 0x04 | 0x08,
});
const occluderFieldView = occluderFieldTexture.createView({ dimension: "2d-array" });
const occluderFieldLayersView = (first: number, count: number) =>
  occluderFieldTexture.createView({
    dimension: "2d-array",
    baseArrayLayer: first,
    arrayLayerCount: count,
  });
const occluderFieldSampler = device.createSampler({ magFilter: "linear", minFilter: "linear" });
// The short waves' slope tiles, transformed each frame from their spectrum
// into packed texels that a copy moves into the texture the scene reads at
// bindings 11 to 13.
const waveTiles = (() => {
  const [texels, , layers, packedBytes, columnBytes, uniformBytes] = wave_tile_texture_size();
  const texture = device.createTexture({
    size: [texels!, texels!, layers!],
    format: "rg16float",
    usage: 0x04 | 0x02,
  });
  const uniforms = device.createBuffer({ size: uniformBytes!, usage: 0x40 | 0x08 });
  const packed = device.createBuffer({ size: packedBytes!, usage: 0x80 | 0x04 });
  const columns = device.createBuffer({ size: columnBytes!, usage: 0x80 });
  const module = device.createShaderModule({ code: wave_tile_shader_source() });
  // One layout for both passes, so they share their bind groups.
  const compute = 0x4;
  const storage = { type: "storage" } as const;
  const sceneLayout = device.createBindGroupLayout({
    entries: [{ binding: 0, visibility: compute, buffer: {} }],
  });
  const tileLayout = device.createBindGroupLayout({
    entries: [
      { binding: 0, visibility: compute, buffer: {} },
      { binding: 1, visibility: compute, buffer: storage },
      { binding: 2, visibility: compute, buffer: storage },
    ],
  });
  const layout = device.createPipelineLayout({ bindGroupLayouts: [sceneLayout, tileLayout] });
  const pipeline = (entryPoint: string) => device.createComputePipeline({
    layout,
    compute: { module, entryPoint },
  });
  return {
    texels: texels!,
    uniformBytes: uniformBytes!,
    texture,
    uniforms,
    packed,
    pipelines: [
      pipeline("generate_wave_tile_columns"),
      pipeline("generate_wave_tile_texel_rows"),
    ],
    bindGroups: [
      device.createBindGroup({
        layout: sceneLayout,
        entries: [{ binding: 0, resource: { buffer: sceneBuffer } }],
      }),
      device.createBindGroup({
        layout: tileLayout,
        entries: [
          { binding: 0, resource: { buffer: uniforms } },
          { binding: 1, resource: { buffer: columns } },
          { binding: 2, resource: { buffer: packed } },
        ],
      }),
    ],
    sceneEntries: [
      { binding: 11, resource: texture.createView({ dimension: "2d-array" }) },
      {
        binding: 12,
        resource: device.createSampler({
          addressModeU: "repeat",
          addressModeV: "repeat",
          magFilter: "linear",
          minFilter: "linear",
        }),
      },
      { binding: 13, resource: { buffer: uniforms } },
    ],
  };
})();
let waveTileUniforms: Uint8Array = new Uint8Array(waveTiles.uniformBytes);
let waveTileWorkgroups: Uint32Array = new Uint32Array([0, 0, 0]);

// Transforms the wave tiles this frame draws within `pass`; copy them into the
// texture after the pass ends.
function dispatchWaveTiles(pass: GPUComputePassEncoder): void {
  const [columns, rows, layers] = waveTileWorkgroups;
  if (!layers) return;
  waveTiles.bindGroups.forEach((bindGroup, group) => pass.setBindGroup(group, bindGroup));
  waveTiles.pipelines.forEach((pipeline, index) => {
    pass.setPipeline(pipeline);
    pass.dispatchWorkgroups(index === 0 ? columns! : rows!, layers);
  });
}

function copyWaveTiles(encoder: GPUCommandEncoder): void {
  const layers = waveTileWorkgroups[2]!;
  if (!layers) return;
  encoder.copyBufferToTexture(
    { buffer: waveTiles.packed, bytesPerRow: 4 * waveTiles.texels, rowsPerImage: waveTiles.texels },
    { texture: waveTiles.texture },
    [waveTiles.texels, waveTiles.texels, layers],
  );
}
const [terrainCacheTexels, terrainCacheLayers] = (() => {
  const [texels, , layers] = terrain_cache_texture_size();
  return [texels!, layers!];
})();
const terrainCacheView = device.createTexture({
  size: [terrainCacheTexels, terrainCacheTexels, terrainCacheLayers],
  format: "rgba32float",
  usage: 0x04 | 0x08,
}).createView({ dimension: "2d-array" });
const terrainCacheFillBuffer = device.createBuffer({
  size: playground_terrain_cache_fill_bytes(),
  usage: 0x40 | 0x08,
});
// The fill schedule advances only when a frame encodes its fill pass, so frames
// that are skipped or rendered before the pass compiles leave nothing stale.
const terrainCache = new PlaygroundTerrainCache();
const fieldGridHistory = new PlaygroundFieldGridHistory();
let terrainCacheFill: Uint8Array = new Uint8Array(0);
let terrainCacheWorkgroups = 0;
type TerrainCachePass = {
  pipeline: GPUComputePipeline;
  sceneBindGroup: GPUBindGroup;
  fillBindGroup: GPUBindGroup;
};
let terrainCachePass: TerrainCachePass | undefined;
// Sized for the largest scene the screen shows; a larger one bakes coarser.
const bakedSurface = new PlaygroundBakedSurface(
  Math.ceil(screen.width * devicePixelRatio),
  Math.ceil(screen.height * devicePixelRatio),
  matchMedia("(pointer: coarse)").matches,
  (navigator as Navigator & { deviceMemory?: number }).deviceMemory,
);
const [bakedHeightView, bakedColorView] = (() => {
  const [width, height, heightLayers, colorLayers] = bakedSurface.texture_size();
  const view = (layers: number, format: GPUTextureFormat) =>
    device.createTexture({
      size: [width!, height!, layers],
      format,
      usage: 0x04 | 0x08,
    }).createView({ dimension: "2d-array" });
  return [view(heightLayers!, "rgba16float"), view(colorLayers!, "rgba8unorm")];
})();
const bakedSurfaceFillBuffer = device.createBuffer({
  size: playground_baked_surface_fill_bytes(),
  usage: 0x40 | 0x08,
});
let bakedSurfaceFill: Uint8Array = new Uint8Array(0);
let bakedSurfaceWorkgroups = 0;
// The playground uniforms the latest bakes used; any tuning change rebakes.
let bakedTuning = new Uint8Array(0);
type BakedSurfacePass = {
  pipeline: GPUComputePipeline;
  inputBindGroup: GPUBindGroup;
  playgroundBindGroup: GPUBindGroup;
  outputBindGroup: GPUBindGroup;
};
let bakedSurfacePass: BakedSurfacePass | undefined;
// Environment, occluder, landform horizon, and wave grid workgroup counts, then
// spacing and texels per occluder layer.
let fieldGrids: Float32Array = new Float32Array([1, 1, 1, 1, 5, 1, 1, 2, 0, 0]);
// First and end landform quad column, then row, that the terrain depth draws.
let landformQuads: Uint32Array = new Uint32Array(4);
let sceneStrips: Uint32Array = new Uint32Array(3);
// The depth of the first surface each scene pixel's eye ray meets, at the
// scene size. Grid scenes rasterize it from the landform layer; views without
// field grids evaluate the broad landform at the layer's texels.
function terrainDepthPipeline(code: string): GPURenderPipeline {
  return device.createRenderPipeline({
    layout: "auto",
    vertex: { module: device.createShaderModule({ code }), entryPoint: "vertex_terrain_depth" },
    primitive: { topology: "triangle-list" },
    depthStencil: { format: "depth32float", depthWriteEnabled: true, depthCompare: "less" },
  });
}
const gridTerrainDepthPipeline = terrainDepthPipeline(terrain_depth_shader_source());
const gridTerrainDepthBindGroup = device.createBindGroup({
  layout: gridTerrainDepthPipeline.getBindGroupLayout(0),
  entries: [
    { binding: 0, resource: { buffer: sceneBuffer } },
    { binding: 2, resource: occluderFieldView },
  ],
});
const directTerrainDepthPipeline = terrainDepthPipeline(
  playground_direct_terrain_depth_shader_source(),
);
const directTerrainDepthBindGroup = device.createBindGroup({
  layout: directTerrainDepthPipeline.getBindGroupLayout(0),
  entries: [{ binding: 0, resource: { buffer: sceneBuffer } }],
});
let terrainDepth: GPUTexture | undefined;
let terrainDepthView: GPUTextureView | undefined;
// The Sun's light on grid scenes' beds, which follows the scene size.
const bedLight = new BedLight(device, playground_boat_shadow_coverage_shader_source());
// Returns whether the depth or the bed-light map was reallocated, so their
// readers need new bind groups.
function sizeTerrainDepth(): boolean {
  const bedLightResized = bedLight.resize(sceneSize, state.caustics);
  if (terrainDepth?.width === sceneSize[0] && terrainDepth?.height === sceneSize[1]) return bedLightResized;
  terrainDepth?.destroy();
  terrainDepth = device.createTexture({
    size: [sceneSize[0]!, sceneSize[1]!],
    format: "depth32float",
    usage: 0x10 | 0x04,
  });
  terrainDepthView = terrainDepth.createView();
  return true;
}

// How far waves came over open water in the world shown.
let openWater: GPUTexture | undefined;
let openWaterWorld = "";
// Returns whether another world was entered, so the map's readers need new
// bind groups.
function enterWorld(): boolean {
  const world = [worldSizeM, worldSizeM, parsedSeed()] as const;
  if (openWaterWorld === world.join()) return false;
  openWaterWorld = world.join();
  openWater?.destroy();
  const [width, height, layers] = playground_open_water_size(...world) as unknown as [number, number, number];
  openWater = device.createTexture({ size: [width, height, layers], format: "rg16uint", usage: 0x04 | 0x02 });
  device.queue.writeTexture(
    { texture: openWater },
    playground_open_water_shares(...world),
    { bytesPerRow: 4 * width, rowsPerImage: height },
    [width, height, layers],
  );
  return true;
}
function environmentInput(pipeline: GPUComputePipeline): GPUBindGroup {
  return device.createBindGroup({
    layout: pipeline.getBindGroupLayout(0),
    entries: [
      { binding: 0, resource: { buffer: sceneBuffer } },
      { binding: 33, resource: openWater!.createView({ dimension: "2d-array" }) },
    ],
  });
}

type FieldPasses = {
  environmentPipeline: GPUComputePipeline;
  environmentSceneBindGroup: GPUBindGroup;
  environmentOutputBindGroup: GPUBindGroup;
  occluderPipeline: GPUComputePipeline;
  occluderInputBindGroup: GPUBindGroup;
  occluderPlaygroundBindGroup: GPUBindGroup;
  occluderOutputBindGroup: GPUBindGroup;
  waveGridPipeline: GPUComputePipeline;
  waveGridInputBindGroup: GPUBindGroup;
  waveGridPlaygroundBindGroup: GPUBindGroup;
  waveGridOutputBindGroup: GPUBindGroup;
  landformHorizonPipeline: GPUComputePipeline;
  landformHorizonInputBindGroup: GPUBindGroup;
  landformHorizonPlaygroundBindGroup: GPUBindGroup;
  landformHorizonOutputBindGroup: GPUBindGroup;
};

const timestampQuerySet = timestampQueriesSupported
  ? device.createQuerySet({ type: "timestamp", count: 6 })
  : undefined;
const timestampResolveBuffer = timestampQueriesSupported
  ? device.createBuffer({ size: 48, usage: 0x0200 | 0x0004 })
  : undefined;
type TimestampReadback = {
  buffer: GPUBuffer;
  pending: boolean;
  pipeline?: GPURenderPipeline;
  fields?: boolean;
  upscaled?: boolean;
  vision?: boolean;
};
const timestampReadbacks: TimestampReadback[] = timestampQueriesSupported
  ? Array.from({ length: 3 }, () => ({
      buffer: device.createBuffer({ size: 48, usage: 0x0001 | 0x0008 }),
      pending: false,
    }))
  : [];
const startupSceneBindGroup = device.createBindGroup({
  layout: startupPipeline.getBindGroupLayout(0),
  entries: [{ binding: 0, resource: { buffer: sceneBuffer } }],
});
type RenderResources = {
  pipeline: GPURenderPipeline;
  sceneBindGroup: GPUBindGroup;
  playgroundBindGroup?: GPUBindGroup;
  fields?: FieldPasses;
  // The composition's illumination pass, which feeds its adapting field.
  illumination?: GPURenderPipeline;
  hdr?: boolean;
};
let sceneRenderResources: RenderResources = {
  pipeline: startupPipeline,
  sceneBindGroup: startupSceneBindGroup,
  hdr: hdrSupported,
};
let sceneCompilationStatus = "compiling full scene";
const diagnosticShaderModules = new Map<string, GPUShaderModule>();
const diagnosticRenderResources = new Map<DiagnosticSelection, RenderResources>();
const diagnosticPipelinesRequested = new Set<DiagnosticSelection>();

function updateOccluderFieldInfo(resources: RenderResources): void {
  const lines = resources.fields
    ? occluderFieldLayers.map(({ name, color }, layer) => {
      const [columnSpacing, rowSpacing, columns, rows] = fieldGrids.subarray(10 + 4 * layer, 14 + 4 * layer);
      const extent = (texels: number, spacing: number) => ((texels - 1) * spacing / 1000).toFixed(1);
      return `<span><i style="background:${color}"></i>${name} · ${formatDistance(rowSpacing!)} · `
        + `${columns}×${rows} · ${extent(columns!, columnSpacing!)} × ${extent(rows!, rowSpacing!)} km</span>`;
    })
    : ["<span>Direct evaluation</span>"];
  const html = lines.join("");
  if (gridInfoElement.innerHTML !== html) gridInfoElement.innerHTML = html;
}

const playgroundBindGroup = device.createBindGroup({
  layout: playgroundLayout,
  entries: [{ binding: 0, resource: { buffer: playgroundBuffer } }],
});

function sceneEntries(): GPUBindGroupEntry[] {
  return [
    { binding: 0, resource: { buffer: sceneBuffer } },
    { binding: 1, resource: environmentFieldView },
    { binding: 2, resource: occluderFieldView },
    { binding: 3, resource: occluderFieldSampler },
    { binding: 4, resource: terrainCacheView },
    { binding: 5, resource: bakedHeightView },
    { binding: 6, resource: bakedColorView },
    { binding: 7, resource: adaptingFieldView },
    { binding: 8, resource: terrainDepthView! },
    ...boatPass!.shadowEntries(),
    ...waveTiles.sceneEntries,
    ...bedLight.sceneEntries(),
    { binding: 33, resource: openWater!.createView({ dimension: "2d-array" }) },
  ];
}

function createSceneBindGroup(): GPUBindGroup {
  return device.createBindGroup({ layout: sceneLayout, entries: sceneEntries() });
}

function renderResourcesForFrame(): RenderResources {
  const selection = state.diagnostic;
  if (selection === "scene") return sceneRenderResources;
  const ready = diagnosticRenderResources.get(selection);
  if (ready) return ready;
  // Until the full scene is ready, a map has no fields to read.
  if (sceneRenderResources.fields && !diagnosticPipelinesRequested.has(selection)) {
    diagnosticPipelinesRequested.add(selection);
    sceneCompilationStatus = `compiling ${selection.replaceAll("_", " ")}`;
    const configuration: { name: string; constants?: Record<string, number> } = mapShaders[selection];
    let diagnosticShader = diagnosticShaderModules.get(configuration.name);
    if (!diagnosticShader) {
      diagnosticShader = device.createShaderModule({
        code: playground_diagnostic_shader_source(configuration.name),
      });
      diagnosticShaderModules.set(configuration.name, diagnosticShader);
    }
    void createPlaygroundPipeline(
      diagnosticShader,
      `fragment_${configuration.name}`,
      configuration.constants,
    ).then((diagnosticPipeline) => {
      diagnosticRenderResources.set(selection, {
        pipeline: diagnosticPipeline,
        sceneBindGroup: createSceneBindGroup(),
        playgroundBindGroup,
      });
      sceneCompilationStatus = "";
    }, (error) => {
      sceneCompilationStatus = `diagnostic failed: ${String(error)}`;
      console.error(error);
    });
  }
  return sceneRenderResources;
}
await showStartupPhase("Starting renderer…");

function parsedSeed(): bigint {
  try {
    return BigInt.asUintN(64, BigInt(state.seed));
  } catch {
    return 0x5eedn;
  }
}

let sampledGeometryInputs: [number, number, number, number] | undefined;

function updateRenderedGeometry(): void {
  const inputs: [number, number, number, number] = [
    worldSizeM,
    worldSizeM,
    ...hover(),
  ];
  if (sampledGeometryInputs?.every((value, index) => value === inputs[index])) return;
  const sample = sample_playground_world_geometry(
    ...inputs,
  );
  renderedCameraX = sample.canonical_x_m;
  renderedCameraY = sample.canonical_y_m;
  sampledGeometryInputs = inputs;
  sample.free();
}

function splitTick(timeSeconds: number): [bigint, number] {
  const tickPosition = Math.max(0, timeSeconds * fixedTicksPerSecond);
  const wholeTick = Math.floor(tickPosition);
  return [BigInt(wholeTick), tickPosition - wholeTick];
}

let renderWorldTimeSeconds = state.worldTimeSeconds;
function updateUniforms(
  worldTimeSeconds: number,
  elapsedSeconds: number,
  presentationTimeMs: number,
): void {
  renderWorldTimeSeconds = worldTimeSeconds;
  sceneSize = playground_scene_render_size(
    previewCanvas.width,
    previewCanvas.height,
    automaticRenderScale ?? state.renderScale,
  );
  const [worldTick, worldTickFraction] = splitTick(worldTimeSeconds);
  const seed = parsedSeed();
  const viewCloud = sample_playground_view_cloud_state(
    worldSizeM,
    worldSizeM,
    seed,
    worldTick,
    worldTickFraction,
    renderedCameraX,
    renderedCameraY,
  );
  const lowWind: [number, number] = [viewCloud[0]!, viewCloud[1]!];
  const upperWind: [number, number] = [viewCloud[2]!, viewCloud[3]!];
  adaptationClock.advance(elapsedSeconds);
  const [lightningFrom, lightningTo] = lightningClock.advance(worldTimeSeconds);
  const frame = playground_scene_uniforms(
    worldSizeM,
    worldSizeM,
    seed,
    worldTick,
    worldTickFraction,
    renderedCameraX,
    renderedCameraY,
    viewHeightM(),
    state.cameraHeightM,
    previewCanvas.width,
    previewCanvas.height,
    sceneSize[1]!,
    bench ? previewCanvas.height : previewCanvas.clientHeight,
    new Float32Array(cloudMotion.advance(elapsedSeconds * state.worldTimeScale, lowWind, upperWind)),
    new Float32Array([
      adaptationClock.seconds(),
      // The browser reports HDR capability, not numeric display headroom.
      canvasHdr && window.matchMedia("(dynamic-range: high)").matches ? 4 : 1,
      Number(canvasHdr),
      (presentationTimeMs * 0.008) % 4096,
    ]),
    lightningFrom!,
    lightningTo!,
    landformShadowReachM,
    terrainCache,
    bakedSurface,
    fieldGridHistory,
    state.waves,
    state.material,
    state.caustics,
  );
  sceneUniforms = frame.uniforms;
  fieldGrids = frame.field_grids;
  landformQuads = frame.landform_quads;
  sceneStrips = frame.scene_strips;
  terrainCacheFill = frame.terrain_cache_fill;
  terrainCacheWorkgroups = frame.terrain_cache_workgroups;
  bakedSurfaceFill = frame.baked_surface_fill;
  bakedSurfaceWorkgroups = frame.baked_surface_workgroups;
  waveTileUniforms = frame.wave_tiles;
  waveTileWorkgroups = frame.wave_tile_workgroups;
  frame.free();

  tuningUints.set([["grids", "coverage"].indexOf(state.check) + 1, sceneSize[0]!, sceneSize[1]!, 0], 44);
  const tuning = new Uint8Array(tuningFloats.buffer);
  if (!productionShaders && tuning.some((byte, index) => byte !== bakedTuning[index])) {
    bakedSurface.invalidate();
    bakedTuning = tuning.slice();
  }
}

function resize(): void {
  const scale = Math.min(devicePixelRatio, maximumPixelRatio);
  const [width, height] = bench
    ? [bench.width, bench.height]
    : boundedCanvasDimensions(
      previewCanvas.clientWidth,
      previewCanvas.clientHeight,
      scale,
      device.limits.maxTextureDimension2D,
    );
  if (previewCanvas.width !== width || previewCanvas.height !== height) {
    previewCanvas.width = width;
    previewCanvas.height = height;
  }
}

// Keep the 1-2-5 selection synchronized with `scale_bar` in
// `crates/browser/src/lib.rs`; gameplay and the lab share one physical-scale convention.
function updateScaleBar(): void {
  const viewHeight = viewHeightM();
  const targetDistance = viewHeight * 120 / previewCanvas.clientHeight;
  const magnitude = 10 ** Math.floor(Math.log10(targetDistance));
  const normalized = targetDistance / magnitude;
  const multiplier = normalized < 1.5 ? 1 : normalized < 3.5 ? 2 : normalized < 7.5 ? 5 : 10;
  const distance = multiplier * magnitude;
  const width = `${distance / viewHeight * previewCanvas.clientHeight}px`;
  const label = formatDistance(distance);
  if (scaleLineElement.style.width !== width) scaleLineElement.style.width = width;
  if (scaleLabelElement.textContent !== label) scaleLabelElement.textContent = label;
}

function formatDistance(distanceMetres: number): string {
  if (distanceMetres >= 1000) return `${(distanceMetres / 1000).toFixed(0)} km`;
  if (distanceMetres >= 1) return `${distanceMetres.toFixed(0)} m`;
  if (distanceMetres >= 0.01) return `${(distanceMetres * 100).toFixed(0)} cm`;
  if (distanceMetres >= 0.001) return `${(distanceMetres * 1000).toFixed(0)} mm`;
  if (distanceMetres >= 0.000001) return `${(distanceMetres * 1000000).toFixed(0)} µm`;
  return `${(distanceMetres * 1000000000).toFixed(0)} nm`;
}

const clock: FixedClock = { accumulatorSeconds: 0 };
let previous = performance.now();
let statisticsStartedAt = previous;
let framesInWindow = 0;
let ticksInWindow = 0;
let measuredFramesPerSecond: number | undefined;
let measuredTicksPerSecond: number | undefined;
let measuredGpuMilliseconds: number | undefined;
let gpuMillisecondsInWindow = 0;
let fieldsGpuMillisecondsInWindow = 0;
let occludersGpuMillisecondsInWindow = 0;
let sceneGpuMillisecondsInWindow = 0;
let gpuSamplesInWindow = 0;
let measuredFieldsGpuMilliseconds: number | undefined;
let measuredOccludersGpuMilliseconds: number | undefined;
let measuredSceneGpuMilliseconds: number | undefined;
let upscaleGpuMillisecondsInWindow = 0;
let measuredUpscaleGpuMilliseconds = 0;
let timedPipeline: GPURenderPipeline | undefined;
let timedUsesFields = false;
let latestPassTimes: Promise<PassTimes | undefined> = Promise.resolve(undefined);

function updateStatus(now: number, ticks: number): void {
  if (gridInfoElement.closest("details")!.open) updateOccluderFieldInfo(renderResourcesForFrame());
  ticksInWindow += ticks;
  const windowSeconds = (now - statisticsStartedAt) / 1000;
  if (windowSeconds < 1) return;
  measuredFramesPerSecond = framesInWindow / windowSeconds;
  measuredTicksPerSecond = ticksInWindow / windowSeconds;
  if (gpuSamplesInWindow > 0) {
    measuredGpuMilliseconds = gpuMillisecondsInWindow / gpuSamplesInWindow;
    measuredFieldsGpuMilliseconds = fieldsGpuMillisecondsInWindow / gpuSamplesInWindow;
    measuredOccludersGpuMilliseconds = occludersGpuMillisecondsInWindow / gpuSamplesInWindow;
    measuredSceneGpuMilliseconds = sceneGpuMillisecondsInWindow / gpuSamplesInWindow;
    measuredUpscaleGpuMilliseconds = upscaleGpuMillisecondsInWindow / gpuSamplesInWindow;
  }
  statisticsStartedAt = now;
  framesInWindow = 0;
  ticksInWindow = 0;
  gpuMillisecondsInWindow = 0;
  fieldsGpuMillisecondsInWindow = 0;
  occludersGpuMillisecondsInWindow = 0;
  sceneGpuMillisecondsInWindow = 0;
  upscaleGpuMillisecondsInWindow = 0;
  gpuSamplesInWindow = 0;
  const parts: Array<[string, number | undefined]> = timedUsesFields
    ? [
        ["Sea, land and light", measuredSceneGpuMilliseconds],
        ["Shadows", measuredOccludersGpuMilliseconds],
        ["Weather grid", measuredFieldsGpuMilliseconds],
        ["Sharpening", measuredUpscaleGpuMilliseconds || undefined],
      ]
    : [];
  panel.showCost({
    framesPerSecond: measuredFramesPerSecond,
    ticksPerSecond: measuredTicksPerSecond,
    gpuMs: measuredGpuMilliseconds === undefined ? undefined : {
      total: measuredGpuMilliseconds,
      parts: parts.filter((part): part is [string, number] => part[1] !== undefined),
    },
    note: `${sceneSize[0]} × ${sceneSize[1]}${sceneSize[1] === previewCanvas.height ? "" : ` shown at ${previewCanvas.width} × ${previewCanvas.height}`} on ${adapterName}`,
  });
  setStatus([sceneCompilationStatus, variantCompilationStatus].filter(Boolean).join(" · "));
}

function advanceFrame(now: number): void {
  resize();
  updateScaleBar();
  const elapsed = Math.max(0, (now - previous) / 1000);
  previous = now;
  drivingBoat.synchronizeWorld();
  const ticks = advanceFixedClock(clock, elapsed, (elapsedTicks) => {
    if (drivingBoat.driver) {
      if (state.worldTimeScale > 0) {
        for (let tick = 0; tick < elapsedTicks; tick++) {
          if (Math.round(state.worldTimeSeconds * fixedTicksPerSecond) + tick >= maximumProceduralTimeSeconds * fixedTicksPerSecond) {
            drivingBoat.setPaused(true);
            drivingBoat.message.textContent = "World clock reached its limit; choose an earlier date to continue.";
            break;
          }
          drivingBoat.step();
        }
        state.worldTimeSeconds = Number(drivingBoat.driver.state()[9]!) / fixedTicksPerSecond;
      }
    } else {
      state.worldTimeSeconds = advanceProceduralTimeSeconds(state.worldTimeSeconds, elapsedTicks * fixedTickSeconds * state.worldTimeScale);
    }
  });
  const boatState = drivingBoat.state();
  if (boatState && drivingBoat.following) {
    const rival = drivingBoat.rival?.state() ?? boatState;
    state.cameraX = (boatState[0]! + rival[0]!) / 2; state.cameraY = (boatState[1]! + rival[1]!) / 2;
    if (drivingBoat.rival) showBoth(Math.abs(boatState[0]! - rival[0]!), Math.abs(boatState[1]! - rival[1]!), drivingBoat.driver!.length_m());
  }
  const renderFractionSeconds = fixedClockFraction(clock) * fixedTickSeconds;
  const worldTimeSeconds = advanceProceduralTimeSeconds(
    state.worldTimeSeconds,
    renderFractionSeconds * state.worldTimeScale,
  );
  updateRenderedGeometry();
  const [hoverX, hoverY] = hover();
  const pixelsPerM = previewCanvas.clientHeight / viewHeightM();
  panel.comparison.trace((x, y) => [
    previewCanvas.clientWidth / 2 + (x - hoverX) * pixelsPerM,
    previewCanvas.clientHeight / 2 - (y - hoverY) * pixelsPerM,
  ], pixelsPerM);
  panel.follow(now);
  const renderResources = renderResourcesForFrame();
  if (canvasHdr !== Boolean(renderResources.hdr)) {
    configureCanvas(Boolean(renderResources.hdr));
  }
  if (state.autoResolution) {
    resolutionController ??= new PlaygroundResolutionController(state.renderScale);
  } else if (resolutionController) {
    resolutionController.free();
    resolutionController = undefined;
    automaticRenderScale = undefined;
  }
  const variant = scenePipelineVariant();
  if (variant !== failedScenePipelineVariant) failedScenePipelineVariant = undefined;
  if (sceneShader && variant !== scenePipelinesVariant && variant !== failedScenePipelineVariant) {
    void matchScenePipelinesToState();
  }
  renderDue = framePacer.frame_due(elapsed, frameRateCap());
  updateUniforms(worldTimeSeconds, elapsed, now);
  updateStatus(now, ticks);
}

function drawScene(pass: GPURenderPassEncoder, pipeline: GPURenderPipeline, picture: boolean): void {
  if (stripPipelines.has(pipeline)) {
    const [vertices, rows, firstPictureRow] = sceneStrips;
    pass.draw(vertices!, rows!, 0, picture ? firstPictureRow! : 0);
  } else {
    pass.setVertexBuffer(0, vertexBuffer);
    pass.draw(6, 1, 0, picture ? view_picture_instance() : 0);
  }
}

function renderFrame(): Promise<void> {
  const worldEntered = enterWorld();
  if (worldEntered && sceneFields) {
    sceneFields.environmentSceneBindGroup = environmentInput(sceneFields.environmentPipeline);
  }
  if (sizeTerrainDepth() || worldEntered) {
    if (installedScenePipelines && sceneFields) {
      installScenePipelines(installedScenePipelines, sceneFields);
    }
    for (const resources of diagnosticRenderResources.values()) {
      resources.sceneBindGroup = createSceneBindGroup();
    }
  }
  const encoder = device.createCommandEncoder();
  if (boatPass?.prepareShadows(encoder, state.diagnostic === "scene" ? drivingBoat.driver : undefined, { x: renderedCameraX, y: renderedCameraY, height: viewHeightM(), cameraHeight: state.cameraHeightM, outputWidth: previewCanvas.width, outputHeight: previewCanvas.height, sceneHeight: sceneSize[1]!, time: renderWorldTimeSeconds })) {
    if (installedScenePipelines && sceneFields) installScenePipelines(installedScenePipelines, sceneFields);
    for (const resources of diagnosticRenderResources.values()) {
      resources.sceneBindGroup = createSceneBindGroup();
    }
  }
  const renderResources = renderResourcesForFrame();
  device.queue.writeBuffer(sceneBuffer, 0, sceneUniforms);
  device.queue.writeBuffer(playgroundBuffer, 0, tuningFloats);
  device.queue.writeBuffer(waveTiles.uniforms, 0, waveTileUniforms);
  if (renderResources.pipeline !== timedPipeline) {
    timedPipeline = renderResources.pipeline;
    timedUsesFields = Boolean(renderResources.fields);
    measuredGpuMilliseconds = undefined;
    measuredFieldsGpuMilliseconds = undefined;
    measuredOccludersGpuMilliseconds = undefined;
    measuredSceneGpuMilliseconds = undefined;
    measuredUpscaleGpuMilliseconds = 0;
    gpuMillisecondsInWindow = 0;
    fieldsGpuMillisecondsInWindow = 0;
    occludersGpuMillisecondsInWindow = 0;
    sceneGpuMillisecondsInWindow = 0;
    upscaleGpuMillisecondsInWindow = 0;
    gpuSamplesInWindow = 0;
  }
  const timestampReadback = timestampQuerySet && timestampResolveBuffer
    ? timestampReadbacks.find((readback) => !readback.pending)
    : undefined;
  const fields = renderResources.fields;
  // Pass-end query indices: the field passes end at 1 and 2, the scene at 3,
  // and an upscale after it; the first timed pass also writes its beginning to 0.
  const sceneEnd = fields ? 3 : 1;
  const wholeViewVision = visionPipelines.has(renderResources.pipeline);
  const vision = wholeViewVision ? (visionPass ??= new VisionPass(device, sceneBuffer, adaptingFieldView)) : undefined;
  if (vision) vision.size([previewCanvas.width, previewCanvas.height], [sceneSize[0]!, sceneSize[1]!]);
  else visionPass?.releaseTargets();
  const upscale = sceneSize[0] !== previewCanvas.width || sceneSize[1] !== previewCanvas.height
    ? prepareUpscale(sceneSize[0]!, sceneSize[1]!, wholeViewVision)
    : undefined;
  if (!upscale && upscaleTargets) {
    for (const texture of upscaleTargets.textures) texture.destroy();
    upscaleTargets = undefined;
  }
  const upscaleEnd = upscale ? sceneEnd + 1 : sceneEnd;
  const lastEnd = vision ? upscaleEnd + 1 : upscaleEnd;
  if (terrainCachePass) {
    if (terrainCacheWorkgroups > 0) {
      device.queue.writeBuffer(terrainCacheFillBuffer, 0, terrainCacheFill);
      const terrainCacheEncoder = encoder.beginComputePass();
      terrainCacheEncoder.setPipeline(terrainCachePass.pipeline);
      terrainCacheEncoder.setBindGroup(0, terrainCachePass.sceneBindGroup);
      terrainCacheEncoder.setBindGroup(1, terrainCachePass.fillBindGroup);
      terrainCacheEncoder.dispatchWorkgroups(terrainCacheWorkgroups);
      terrainCacheEncoder.end();
    }
    terrainCache.commit();
  }
  if (bakedSurfacePass) {
    if (bakedSurfaceWorkgroups > 0) {
      device.queue.writeBuffer(bakedSurfaceFillBuffer, 0, bakedSurfaceFill);
      const bakedSurfaceEncoder = encoder.beginComputePass();
      bakedSurfaceEncoder.setPipeline(bakedSurfacePass.pipeline);
      bakedSurfaceEncoder.setBindGroup(0, bakedSurfacePass.inputBindGroup);
      bakedSurfaceEncoder.setBindGroup(1, bakedSurfacePass.playgroundBindGroup);
      bakedSurfaceEncoder.setBindGroup(2, bakedSurfacePass.outputBindGroup);
      bakedSurfaceEncoder.dispatchWorkgroups(bakedSurfaceWorkgroups);
      bakedSurfaceEncoder.end();
    }
    bakedSurface.commit();
  }
  if (fields) {
    const environmentPassDescriptor: GPUComputePassDescriptor = {};
    const occluderPassDescriptor: GPUComputePassDescriptor = {};
    if (timestampReadback) {
      environmentPassDescriptor.timestampWrites = {
        querySet: timestampQuerySet!,
        beginningOfPassWriteIndex: 0,
        endOfPassWriteIndex: 1,
      };
      occluderPassDescriptor.timestampWrites = {
        querySet: timestampQuerySet!,
        endOfPassWriteIndex: 2,
      };
    }
    const environmentPass = encoder.beginComputePass(environmentPassDescriptor);
    environmentPass.setPipeline(fields.environmentPipeline);
    environmentPass.setBindGroup(0, fields.environmentSceneBindGroup);
    environmentPass.setBindGroup(1, fields.environmentOutputBindGroup);
    environmentPass.dispatchWorkgroups(fieldGrids[0]!, fieldGrids[1]!);
    dispatchWaveTiles(environmentPass);
    environmentPass.end();
    copyWaveTiles(encoder);
    const occluderPass = encoder.beginComputePass(occluderPassDescriptor);
    occluderPass.setPipeline(fields.occluderPipeline);
    occluderPass.setBindGroup(0, fields.occluderInputBindGroup);
    occluderPass.setBindGroup(1, fields.occluderPlaygroundBindGroup);
    occluderPass.setBindGroup(2, fields.occluderOutputBindGroup);
    occluderPass.dispatchWorkgroups(fieldGrids[2]!, fieldGrids[3]!, fieldGrids[4]!);
    occluderPass.setPipeline(fields.landformHorizonPipeline);
    occluderPass.setBindGroup(0, fields.landformHorizonInputBindGroup);
    occluderPass.setBindGroup(1, fields.landformHorizonPlaygroundBindGroup);
    occluderPass.setBindGroup(2, fields.landformHorizonOutputBindGroup);
    occluderPass.dispatchWorkgroups(fieldGrids[5]!, fieldGrids[6]!, fieldGrids[7]!);
    occluderPass.setPipeline(fields.waveGridPipeline);
    occluderPass.setBindGroup(0, fields.waveGridInputBindGroup);
    occluderPass.setBindGroup(1, fields.waveGridPlaygroundBindGroup);
    occluderPass.setBindGroup(2, fields.waveGridOutputBindGroup);
    occluderPass.dispatchWorkgroups(fieldGrids[8]!, fieldGrids[9]!);
    occluderPass.end();
  }
  if (!fields) {
    const waveTilePass = encoder.beginComputePass();
    dispatchWaveTiles(waveTilePass);
    waveTilePass.end();
    copyWaveTiles(encoder);
  }
  // The scene's timed span includes the terrain depth and its adapting field.
  const depthPass = encoder.beginRenderPass({
    colorAttachments: [],
    depthStencilAttachment: {
      view: terrainDepthView!,
      depthClearValue: 1,
      depthLoadOp: "clear",
      depthStoreOp: "store",
    },
    ...(timestampReadback && !fields
      ? { timestampWrites: { querySet: timestampQuerySet!, beginningOfPassWriteIndex: 0 } }
      : {}),
  });
  depthPass.setPipeline(fields ? gridTerrainDepthPipeline : directTerrainDepthPipeline);
  depthPass.setBindGroup(0, fields ? gridTerrainDepthBindGroup : directTerrainDepthBindGroup);
  const [firstColumn, endColumn, firstRow, endRow] = landformQuads;
  depthPass.draw(6 * (endColumn! - firstColumn!), endRow! - firstRow!, 6 * firstColumn!, firstRow!);
  depthPass.end();
  if (fields) {
    bedLight.encode(encoder, boatPass?.coverageUsed() ?? false);
  }
  const illumination = renderResources.illumination;
  if (illumination) {
    for (const [pipeline, views, picture] of [
      [illumination, [illuminationView, illuminationAirView], false],
      [
        renderResources.pipeline,
        [wholeViewVision ? pictureColorViews.vision : pictureColorViews.display, pictureSurfaceView, pictureLuminanceView],
        true,
      ],
    ] as const) {
      const pass = encoder.beginRenderPass({
        colorAttachments: views.map((view) => ({
          view,
          clearValue: { r: 1, g: 1, b: 1, a: 1 },
          loadOp: "clear",
          storeOp: "store",
        })),
      });
      pass.setPipeline(pipeline);
      pass.setBindGroup(0, renderResources.sceneBindGroup);
      pass.setBindGroup(1, renderResources.playgroundBindGroup!);
      drawScene(pass, pipeline, picture);
      pass.end();
    }
    const fieldPass = encoder.beginRenderPass({
      colorAttachments: [{ view: adaptingFieldView, loadOp: "clear", storeOp: "store" }],
    });
    fieldPass.setPipeline(adaptingFieldPipeline);
    fieldPass.setBindGroup(0, adaptingFieldBindGroups[0]!);
    fieldPass.setBindGroup(1, adaptingFieldBindGroups[1]!);
    fieldPass.draw(3);
    fieldPass.end();
    encoder.copyTextureToTexture(
      { texture: adaptingField },
      { texture: previousAdaptingField },
      [3 * adaptingFieldTexels!, adaptingFieldTexels!],
    );
  }
  const canvasTexture = context.getCurrentTexture();
  if (boatSurface?.width !== sceneSize[0] || boatSurface?.height !== sceneSize[1]) {
    boatSurface?.destroy();
    boatSurface = device.createTexture({ size: [sceneSize[0]!, sceneSize[1]!], format: "r16float", usage: 0x10 | 0x04 });
    boatSurfaceView = boatSurface.createView();
  }
  const writesSurface = surfaceHeightPipelines.has(renderResources.pipeline);
  // Without the eye's whole-view pass, the scene's luminance goes unread.
  if (vision || !writesSurface || unreadLuminance?.width !== sceneSize[0] || unreadLuminance?.height !== sceneSize[1]) {
    unreadLuminance?.destroy();
    unreadLuminance = undefined;
  }
  if (writesSurface && !vision) {
    unreadLuminance ??= device.createTexture({ size: [sceneSize[0]!, sceneSize[1]!], format: "rg16float", usage: 0x10 });
  }
  const colorView = upscale?.sceneView ?? vision?.colorView ?? canvasTexture.createView({ format: canvasHdr ? "rgba16float" : sdrViewFormat });
  const renderPassDescriptor: GPURenderPassDescriptor = {
    colorAttachments: [{
      view: colorView,
      clearValue: { r: 0.02, g: 0.08, b: 0.1, a: 1 },
      loadOp: "clear",
      storeOp: "store",
    }, ...(writesSurface ? [
      { view: boatSurfaceView!, clearValue: { r: -65504, g: 0, b: 0, a: 0 }, loadOp: "clear" as GPULoadOp, storeOp: "store" as GPUStoreOp },
      { view: vision?.sceneLuminanceView ?? unreadLuminance!.createView(), loadOp: "clear" as GPULoadOp, storeOp: "store" as GPUStoreOp },
    ] : [])],
  };
  if (timestampReadback) {
    renderPassDescriptor.timestampWrites = {
      querySet: timestampQuerySet!,
      endOfPassWriteIndex: sceneEnd,
    };
  }
  const pass = encoder.beginRenderPass(renderPassDescriptor);
  pass.setPipeline(renderResources.pipeline);
  pass.setBindGroup(0, renderResources.sceneBindGroup);
  if (renderResources.playgroundBindGroup) {
    pass.setBindGroup(1, renderResources.playgroundBindGroup);
  }
  drawScene(pass, renderResources.pipeline, false);
  pass.end();
  if (upscale) {
    for (const [pipeline, input, view] of [
      [upscale.pipelines.easu, upscale.easuInput, upscale.easuOutput],
      [upscale.pipelines.rcas, upscale.rcasInput, vision?.colorView ?? canvasTexture.createView()],
    ] as const) {
      const upscalePass = encoder.beginRenderPass({
        colorAttachments: [{ view, loadOp: "clear", storeOp: "store" }],
        ...(timestampReadback && pipeline === upscale.pipelines.rcas
          ? { timestampWrites: { querySet: timestampQuerySet!, endOfPassWriteIndex: upscaleEnd } }
          : {}),
      });
      upscalePass.setPipeline(pipeline);
      upscalePass.setBindGroup(0, input);
      upscalePass.draw(3);
      upscalePass.end();
    }
  }
  if (upscale) vision?.upscaleLuminance(encoder);
  if (drivingBoat.driver && state.diagnostic === "scene" && writesSurface) {
    boatPass ??= new BoatPass(device, sceneBuffer, adaptingFieldView, environmentFieldView, occluderFieldView, occluderFieldSampler);
    const target = vision?.colorView ?? canvasTexture.createView({ format: canvasHdr ? "rgba16float" : sdrViewFormat });
    boatPass.encode(encoder, target, vision ? "rgba16float" : canvasHdr ? "rgba16float" : sdrViewFormat, vision?.luminanceView, boatSurfaceView!, [previewCanvas.width, previewCanvas.height], { x: renderedCameraX, y: renderedCameraY, height: viewHeightM(), cameraHeight: state.cameraHeightM, outputWidth: previewCanvas.width, outputHeight: previewCanvas.height, sceneHeight: sceneSize[1]!, time: state.worldTimeSeconds });
  } else {
    boatPass?.releaseTargets();
  }
  vision?.encode(encoder, canvasTexture.createView(), canvasHdr ? "rgba16float" : formatName, timestampReadback ? { querySet: timestampQuerySet!, endOfPassWriteIndex: lastEnd } : undefined);
  if (timestampReadback) {
    const timestampBytes = (lastEnd + 1) * 8;
    encoder.resolveQuerySet(timestampQuerySet!, 0, lastEnd + 1, timestampResolveBuffer!, 0);
    encoder.copyBufferToBuffer(
      timestampResolveBuffer!,
      0,
      timestampReadback.buffer,
      0,
      timestampBytes,
    );
    timestampReadback.pending = true;
    timestampReadback.pipeline = renderResources.pipeline;
    timestampReadback.fields = Boolean(fields);
    timestampReadback.upscaled = Boolean(upscale);
    timestampReadback.vision = Boolean(vision);
  }
  device.queue.submit([encoder.finish()]);
  if (illumination) adaptationClock.frame_rendered();
  const submittedAt = performance.now();
  framesInWindow += 1;
  latestPassTimes = Promise.resolve(undefined);
  if (timestampReadback) {
    latestPassTimes = timestampReadback.buffer.mapAsync(0x0001).then(() => {
      const timestamps = new BigUint64Array(timestampReadback.buffer.getMappedRange());
      const withFields = Boolean(timestampReadback.fields);
      const sceneEnd = withFields ? 3 : 1;
      const upscaleEnd = timestampReadback.upscaled ? sceneEnd + 1 : sceneEnd;
      const lastEnd = timestampReadback.vision ? upscaleEnd + 1 : upscaleEnd;
      const startedAt = timestamps[0]!;
      const finishedAt = timestamps[lastEnd]!;
      const milliseconds = (begin: number, end: number): number =>
        Number(timestamps[end]! - timestamps[begin]!) / 1_000_000;
      const valid = startedAt > 0n && finishedAt >= startedAt;
      const passes: PassTimes | undefined = withFields && valid
        ? {
          fieldsMs: milliseconds(0, 1),
          occludersMs: milliseconds(1, 2),
          sceneMs: milliseconds(2, 3) + milliseconds(upscaleEnd, lastEnd),
          ...(timestampReadback.upscaled ? { upscaleMs: milliseconds(3, 4) } : {}),
          totalMs: milliseconds(0, lastEnd),
        }
        : undefined;
      if (timestampReadback.pipeline === timedPipeline && valid) {
        gpuMillisecondsInWindow += milliseconds(0, lastEnd);
        if (withFields) {
          fieldsGpuMillisecondsInWindow += milliseconds(0, 1);
          occludersGpuMillisecondsInWindow += milliseconds(1, 2);
        }
        sceneGpuMillisecondsInWindow += milliseconds(sceneEnd - 1, sceneEnd) + milliseconds(upscaleEnd, lastEnd);
        upscaleGpuMillisecondsInWindow += milliseconds(sceneEnd, upscaleEnd);
        gpuSamplesInWindow += 1;
      }
      timestampReadback.buffer.unmap();
      return passes;
    }).catch(() => undefined).finally(() => {
      timestampReadback.pending = false;
    });
  }
  const controller = resolutionController;
  return device.queue.onSubmittedWorkDone().then(() => {
    const completedAt = performance.now();
    // Work queued behind the previous frame starts when that frame completes.
    // Browsers can report several completions in one task; the later ones then
    // measure nothing and are skipped.
    const queued = submittedAt < lastCompletionAt;
    const startedAt = Math.max(submittedAt, lastCompletionAt);
    lastCompletionAt = completedAt;
    if (queued && completedAt - startedAt < 1) return;
    if (controller && controller === resolutionController) {
      automaticRenderScale = controller.record_frame(
        completedAt - startedAt,
        frameRateCap(),
        state.renderScale,
      );
    }
  });
}

if (!bench) {
  // The loop calls this only when a frame slot is free, so the pacer is charged
  // only for frames that are actually submitted.
  startRenderLoop(advanceFrame, () => {
    if (!renderDue) return Promise.resolve();
    framePacer.frame_rendered(frameRateCap());
    return renderFrame();
  }, () => renderLoopActive, (error) => {
    if (renderLoopActive) setStatus("Rendering failed; retrying");
    console.error(error);
  });
}

type ScenePipelines = {
  scene: GPURenderPipeline;
  sceneIllumination: GPURenderPipeline;
};
let sceneShader: GPUShaderModule | undefined;
let sceneFields: FieldPasses | undefined;
// The coarse grids are shown in false colours, which the eye model would alter.
type ScenePipelineVariant = "eye" | "grids";
const scenePipelinesByVariant = new Map<ScenePipelineVariant, Promise<ScenePipelines>>();
let scenePipelinesVariant: ScenePipelineVariant | undefined;
let scenePipelinesMatch: Promise<void> | undefined;
let failedScenePipelineVariant: ScenePipelineVariant | undefined;
let variantCompilationStatus = "";

function scenePipelineVariant(): ScenePipelineVariant {
  return state.check === "grids" || state.check === "coverage" ? "grids" : "eye";
}

function scenePipelines(shader: GPUShaderModule, variant: ScenePipelineVariant): Promise<ScenePipelines> {
  let pipelines = scenePipelinesByVariant.get(variant);
  if (!pipelines) {
    const vision = variant === "eye";
    const constants = { VISION_INTERMEDIATE: Number(vision) };
    pipelines = Promise.all([
      createPlaygroundPipeline(
        shader,
        productionShaders ? (vision ? "fragment_vision" : "fragment") : (vision ? "fragment_playground_vision" : "fragment_playground_scene"),
        constants,
      ),
      createPlaygroundPipeline(
        shader,
        productionShaders ? "fragment_illumination" : "fragment_playground_illumination",
        constants,
        "rgba32float",
      ),
    ]).then(([scene, sceneIllumination]) => ({ scene, sceneIllumination }));
    scenePipelinesByVariant.set(variant, pipelines);
  }
  return pipelines;
}

let installedScenePipelines: ScenePipelines | undefined;
function installScenePipelines(pipelines: ScenePipelines, fields: FieldPasses): void {
  boatPass ??= new BoatPass(device, sceneBuffer, adaptingFieldView, environmentFieldView, occluderFieldView, occluderFieldSampler);
  installedScenePipelines = pipelines;
  sizeTerrainDepth();
  bedLight.bind(sceneEntries());
  const sceneBindGroup = createSceneBindGroup();
  sceneRenderResources = {
    pipeline: pipelines.scene,
    hdr: hdrSupported,
    fields,
    sceneBindGroup,
    playgroundBindGroup,
    illumination: pipelines.sceneIllumination,
  };
}

// Each variant has its own scene pipelines; the previous variant keeps rendering
// until they are ready. A variant that failed to compile is not
// retried until another one is selected.
function matchScenePipelinesToState(): Promise<void> {
  scenePipelinesMatch ??= (async () => {
    while (sceneShader && sceneFields) {
      const variant = scenePipelineVariant();
      if (variant === scenePipelinesVariant || variant === failedScenePipelineVariant) break;
      variantCompilationStatus = "compiling scene variant";
      try {
        installScenePipelines(await scenePipelines(sceneShader, variant), sceneFields);
        scenePipelinesVariant = variant;
        variantCompilationStatus = "";
      } catch (error) {
        scenePipelinesByVariant.delete(variant);
        failedScenePipelineVariant = variant;
        variantCompilationStatus = `scene variant failed: ${String(error)}`;
        console.error(error);
      }
    }
  })().finally(() => {
    scenePipelinesMatch = undefined;
  });
  return scenePipelinesMatch;
}

const fullSceneReady = new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
  .then(async () => {
    const compilationStartedAt = performance.now();
    const fullSceneShader = device.createShaderModule({
      code: productionShaders
        ? production_scene_shader_source()
        : playground_scene_shader_source(),
    });
    const bakeShader = device.createShaderModule({
      code: productionShaders
        ? baked_surface_shader_source()
        : playground_baked_surface_shader_source(),
    });
    const landformHorizonShader = device.createShaderModule({
      code: productionShaders
        ? landform_horizon_shader_source()
        : playground_landform_horizon_shader_source(),
    });
    const variant = scenePipelineVariant();
    const occluderShader = device.createShaderModule({
      code: productionShaders
        ? occluder_field_shader_source()
        : playground_occluder_field_shader_source(),
    });
    const fieldShader = device.createShaderModule({ code: environment_field_shader_source() });
    const terrainCacheShader = device.createShaderModule({ code: terrain_cache_shader_source() });
    const [
      pipelines,
      environmentPipeline,
      occluderPipeline,
      waveGridPipeline,
      landformHorizonPipeline,
      terrainCachePipeline,
      bakedSurfacePipeline,
    ] = await Promise.all([
      scenePipelines(fullSceneShader, variant),
      device.createComputePipelineAsync({
        layout: "auto",
        compute: { module: fieldShader, entryPoint: "generate_environment_fields" },
      }),
      device.createComputePipelineAsync({
        layout: "auto",
        compute: { module: occluderShader, entryPoint: "generate_occluder_fields" },
      }),
      device.createComputePipelineAsync({
        layout: "auto",
        compute: { module: occluderShader, entryPoint: "generate_wave_grid" },
      }),
      device.createComputePipelineAsync({
        layout: "auto",
        compute: { module: landformHorizonShader, entryPoint: "generate_landform_horizons" },
      }),
      device.createComputePipelineAsync({
        layout: "auto",
        compute: { module: terrainCacheShader, entryPoint: "generate_terrain_cache" },
      }),
      device.createComputePipelineAsync({
        layout: "auto",
        compute: { module: bakeShader, entryPoint: "generate_baked_surface" },
      }),
    ]);
    const playgroundEntries = productionShaders
      ? []
      : [{ binding: 0, resource: { buffer: playgroundBuffer } }];
    const fields: FieldPasses = {
      environmentPipeline,
      environmentSceneBindGroup: environmentInput(environmentPipeline),
      environmentOutputBindGroup: device.createBindGroup({
        layout: environmentPipeline.getBindGroupLayout(1),
        entries: [{ binding: 0, resource: environmentFieldView }],
      }),
      occluderPipeline,
      occluderInputBindGroup: device.createBindGroup({
        layout: occluderPipeline.getBindGroupLayout(0),
        entries: [
          { binding: 0, resource: { buffer: sceneBuffer } },
          { binding: 1, resource: environmentFieldView },
        ],
      }),
      occluderPlaygroundBindGroup: device.createBindGroup({
        layout: occluderPipeline.getBindGroupLayout(1),
        entries: playgroundEntries,
      }),
      occluderOutputBindGroup: device.createBindGroup({
        layout: occluderPipeline.getBindGroupLayout(2),
        entries: [{ binding: 0, resource: occluderFieldLayersView(0, landformHorizonLayer) }],
      }),
      waveGridPipeline,
      waveGridInputBindGroup: device.createBindGroup({
        layout: waveGridPipeline.getBindGroupLayout(0),
        entries: [
          { binding: 0, resource: { buffer: sceneBuffer } },
          { binding: 1, resource: environmentFieldView },
        ],
      }),
      waveGridPlaygroundBindGroup: device.createBindGroup({
        layout: waveGridPipeline.getBindGroupLayout(1),
        entries: playgroundEntries,
      }),
      waveGridOutputBindGroup: device.createBindGroup({
        layout: waveGridPipeline.getBindGroupLayout(2),
        entries: [{ binding: 0, resource: occluderFieldLayersView(waveGridLayer, 3) }],
      }),
      landformHorizonPipeline,
      landformHorizonInputBindGroup: device.createBindGroup({
        layout: landformHorizonPipeline.getBindGroupLayout(0),
        entries: [
          { binding: 0, resource: { buffer: sceneBuffer } },
          { binding: 2, resource: occluderFieldLayersView(0, landformHorizonLayer) },
          { binding: 3, resource: occluderFieldSampler },
        ],
      }),
      landformHorizonPlaygroundBindGroup: device.createBindGroup({
        layout: landformHorizonPipeline.getBindGroupLayout(1),
        entries: playgroundEntries,
      }),
      landformHorizonOutputBindGroup: device.createBindGroup({
        layout: landformHorizonPipeline.getBindGroupLayout(2),
        entries: [{
          binding: 0,
          resource: occluderFieldLayersView(
            landformHorizonLayer,
            occluderFieldLayers.length - landformHorizonLayer,
          ),
        }],
      }),
    };
    installScenePipelines(pipelines, fields);
    sceneShader = fullSceneShader;
    sceneFields = fields;
    scenePipelinesVariant = variant;
    bakedSurfacePass = {
      pipeline: bakedSurfacePipeline,
      inputBindGroup: device.createBindGroup({
        layout: bakedSurfacePipeline.getBindGroupLayout(0),
        entries: [
          { binding: 0, resource: { buffer: sceneBuffer } },
          { binding: 4, resource: terrainCacheView },
        ],
      }),
      playgroundBindGroup: device.createBindGroup({
        layout: bakedSurfacePipeline.getBindGroupLayout(1),
        entries: playgroundEntries,
      }),
      outputBindGroup: device.createBindGroup({
        layout: bakedSurfacePipeline.getBindGroupLayout(2),
        entries: [
          { binding: 0, resource: { buffer: bakedSurfaceFillBuffer } },
          { binding: 1, resource: bakedHeightView },
          { binding: 2, resource: bakedColorView },
        ],
      }),
    };
    terrainCachePass = {
      pipeline: terrainCachePipeline,
      sceneBindGroup: device.createBindGroup({
        layout: terrainCachePipeline.getBindGroupLayout(0),
        entries: [{ binding: 0, resource: { buffer: sceneBuffer } }],
      }),
      fillBindGroup: device.createBindGroup({
        layout: terrainCachePipeline.getBindGroupLayout(1),
        entries: [
          { binding: 0, resource: { buffer: terrainCacheFillBuffer } },
          { binding: 1, resource: terrainCacheView },
        ],
      }),
    };
    const readyStatus = `full scene ready in ${((performance.now() - compilationStartedAt) / 1000).toFixed(1)} s`;
    previewCanvas.ariaBusy = "false";
    sceneCompilationStatus = readyStatus;
    setStatus(readyStatus);
    setTimeout(() => { if (sceneCompilationStatus === readyStatus) sceneCompilationStatus = ""; }, 5000);
  })
  .catch((error) => {
    sceneCompilationStatus = `scene shader failed: ${String(error)}`;
    console.error(error);
  });

// A linked boat waits for the picture, so it doesn't sail off unseen, and gives
// way to a visitor who sailed or looked elsewhere meanwhile.
if (linkedScene.boat && !bench) {
  const { course } = linkedScene.boat;
  void fullSceneReady.then(() => {
    if (!sceneRenderResources.fields || drivingBoat.driver || viewShown() !== linkedView) return;
    const { cameraHeightM, fieldOfViewDegrees, diagnostic, worldTimeScale } = state;
    const problem = drivingBoat.sail({ ...drivingBoat.steering, course: drivingBoat.startCourse ?? course });
    if (problem) {
      panel.toast(problem);
      return;
    }
    drivingBoat.setPaused(worldTimeScale === 0);
    Object.assign(state, { cameraHeightM, fieldOfViewDegrees, diagnostic });
  });
}

// Each frame waits for the previous one to finish on the GPU, so
// submit-to-completion time excludes queueing and display synchronization.
async function runBench(settings: NonNullable<typeof bench>): Promise<void> {
  resize();
  await fullSceneReady;
  if (!sceneRenderResources.fields) {
    setStatus(`Bench cannot start: ${sceneCompilationStatus}`);
    return;
  }
  playgroundMainElement.inert = true;
  // This bench draws no boats, so a scenario's timing without them would be misreported.
  const scenarios = benchScenarios.filter((scenario) => !("boats" in scenario)) as BenchScenario[];
  const summaries: ScenarioSummary[] = [];
  // GPU clocks settle lower under sustained load; an untimed sweep first lets
  // every scenario, including the first, be timed in that settled state.
  for (const timedFrames of [0, settings.timedFrames]) for (const [index, scenario] of scenarios.entries()) {
    setStatus(timedFrames === 0
      ? `Bench warm-up ${index + 1}/${scenarios.length}`
      : `Bench ${index + 1}/${scenarios.length}: ${scenario.id}`);
    adaptationClock.free();
    adaptationClock = new PlaygroundAdaptationClock();
    Object.assign(state, {
      seed: scenario.seed,
      cameraX: scenario.cameraM[0],
      cameraY: scenario.cameraM[1],
      cameraHeightM: production_camera_height_m(),
      fieldOfViewDegrees: droneFieldOfViewDegrees(scenario.viewHeightM, production_camera_height_m()),
      worldTimeSeconds: scenario.worldTimeSeconds,
      renderScale: scenario.renderScale ?? 1,
      ...detailPresets[scenario.quality ?? "high"],
    });
    await matchScenePipelinesToState();
    if (scenePipelinesVariant !== scenePipelineVariant()) {
      throw new Error(`${scenario.id}: ${variantCompilationStatus}`);
    }
    updateRenderedGeometry();
    const samples: FrameSample[] = [];
    for (let frame = 0; frame < settings.warmupFrames + timedFrames; frame += 1) {
      const now = await new Promise<number>((resolve) => requestAnimationFrame(resolve));
      if (!renderLoopActive) {
        setStatus(`Bench stopped at ${scenario.id}: ${statusElement.textContent}`);
        return;
      }
      // A fresh adaptation clock settles the eye, and zero elapsed time keeps
      // it and cloud transport fixed, as in capture.
      updateUniforms(state.worldTimeSeconds, 0, now);
      const startedAt = performance.now();
      await renderFrame();
      const submittedToDoneMs = performance.now() - startedAt;
      const passes = await latestPassTimes;
      if (frame >= settings.warmupFrames) samples.push({ submittedToDoneMs, passes });
    }
    if (timedFrames > 0) summaries.push(summarizeScenario(
      scenario.id,
      samples,
      previewCanvas.width * previewCanvas.height,
    ));
  }
  const report = {
    adapter: adapterName,
    userAgent: navigator.userAgent,
    width: previewCanvas.width,
    height: previewCanvas.height,
    timestampQueries: timestampQueriesSupported,
    warmupFrames: settings.warmupFrames,
    timedFrames: settings.timedFrames,
    scenarios: summaries,
  };
  console.log(JSON.stringify(report));
  console.table(summaries.map(({ id, submittedToDoneMs, passes, nsPerPixel }) => ({
    id,
    submittedToDoneMs,
    gpuTotalMs: passes?.totalMs,
    fieldsMs: passes?.fieldsMs,
    occludersMs: passes?.occludersMs,
    sceneMs: passes?.sceneMs,
    upscaleMs: passes?.upscaleMs,
    nsPerPixel,
  })));
  const output = document.createElement("pre");
  output.className = "bench-results";
  output.textContent = [
    `${adapterName} · ${previewCanvas.width} × ${previewCanvas.height} · median of ${settings.timedFrames} frames`,
    ...summaries.map(({ id, submittedToDoneMs, passes, nsPerPixel }) => [
      id.padEnd(30),
      `${(passes?.totalMs ?? submittedToDoneMs).toFixed(1).padStart(7)} ms`,
      `${nsPerPixel.toFixed(0).padStart(5)} ns/px`,
      passes
        ? `(${passes.fieldsMs.toFixed(1)} fields + ${passes.occludersMs.toFixed(1)} occluders + ${passes.sceneMs.toFixed(1)} scene${passes.upscaleMs === undefined ? "" : ` + ${passes.upscaleMs.toFixed(1)} upscale`})`
        : `submit to completion`,
    ].join(" ")),
  ].join("\n");
  document.body.append(output);
  setStatus("Bench complete");
}

if (bench) {
  void runBench(bench).catch((error) => {
    setStatus(`Bench failed: ${String(error)}`);
    console.error(error);
  });
}
