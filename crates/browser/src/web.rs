use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::VecDeque,
    mem,
    pin::pin,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use bytemuck::{Pod, Zeroable};
use bytes::Bytes;
use futures_util::future::{Either, select};
use game::{
    OCEAN_WAVE_BAND_COUNT, OCEAN_WAVE_DIRECTIONS, celestial_orbit,
    scalar_field_time_coordinates_interpolated, vector_field_time_coordinates_interpolated,
    world_celestial_conditions,
};
use protocol::{
    CloseReason, LANES, ServerMessage, SnapshotParts, decode_server_message_with_leave_support,
    encode_client_message, stream_message, take_stream_message,
};
use rapier2d_f64::glamx::Vec2 as Vector;
use simulation::{TICKS_PER_SECOND, WorldGeometry};
use url::Url;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;
use web_sys::HtmlCanvasElement;
use web_transport_wasm::{RecvStream, SendStream, Session};
use wgpu::CurrentSurfaceTexture;

use crate::frame_queue::{FramePermit, FrameQueue};
use crate::{
    AdaptationClock, AdaptingField, BAKED_SURFACE_SHADER, BakedSurface, BakedSurfacePass,
    BakedSurfaceResize, BakedSurfaceTextures, BedLightInput, BedLightMap, BedLightPass, BoatScene,
    BoatSprites, ClothPresentation, DEFAULT_VIEW_HEIGHT_M, DroneCamera, ENVIRONMENT_FIELD_LAYERS,
    ENVIRONMENT_FIELD_SHADER, ENVIRONMENT_FIELD_TEXTURE_TEXELS, FieldGridHistory, FieldGridTuning,
    FieldGrids, FrameClock, FramePacer, GraphicsSettings, LANDFORM_HORIZON_LAYER,
    LANDFORM_HORIZON_SHADER, MAX_SERVER_MESSAGE_BYTES, MultiplayerClient, OCCLUDER_FIELD_LAYERS,
    OCCLUDER_FIELD_SHADER, OCCLUDER_FIELD_TEXELS, OCCLUDER_FIELD_TEXTURE_LAYERS,
    OCEAN_WAVE_BAND_ROTATION_ROWS, OpenWaterTexture, PictureStyle, Resolution,
    ResolutionController, SCENE_SHADER, SURFACE_HEIGHT_CLEAR, SURFACE_HEIGHT_FORMAT, SalvageRun,
    ScenePicture, TerrainCache, TerrainCachePass, TerrainDepth, ViewCloudMotion, WAVE_GRID_LAYER,
    WaveTiles, baked_surface_sizes, bounded_canvas_dimensions, cloud_noise_time_uniforms,
    disconnect_and_clear_pending_snapshot, field_grids, gameplay_view_height_m, noise_time_uniform,
    ocean_wave_uniforms, queue_latest_snapshot, sample_view_cloud_state, scale_bar,
    scene_render_size, seasonal_phase_factors, surface_height_texture, view_width_m,
    visual_pixel_footprint_m, wave_tile_uniforms, webtransport_server_url, zoom_view_height_m,
};

#[wasm_bindgen(inline_js = "
let opening;
export function hasDatagrams() { return 'datagrams' in WebTransport.prototype; }
export async function openTransport(url, certificateHash, datagramsWaiting) {
    // One that has been given up could still get through and take the player's
    // boat from the next.
    opening?.close();
    const transport = opening = new WebTransport(url, {
        allowPooling: false,
        requireUnreliable: true,
        ...certificateHash && { serverCertificateHashes: [{ algorithm: 'sha-256', value: certificateHash }] },
    });
    // Older versions of Safari know only the second name, newer ones the first.
    if (hasDatagrams()) Object.assign(transport.datagrams, {
        incomingMaxBufferedDatagrams: datagramsWaiting, incomingHighWaterMark: datagramsWaiting,
    });
    await transport.ready;
    if (opening === transport) opening = undefined;
    return transport;
}
")]
extern "C" {
    /// While the page is busy the browser keeps `datagrams_waiting` datagrams for
    /// it. Without this number Safari keeps one, but a snapshot can come in
    /// several.
    #[wasm_bindgen(js_name = openTransport, catch)]
    async fn open_transport(
        url: &str,
        certificate_hash: Option<Vec<u8>>,
        datagrams_waiting: u32,
    ) -> Result<web_sys::WebTransport, JsValue>;

    /// Whether WebTransport has datagrams here. Safari on iOS 26.6 is reported
    /// to lack them (WebKit bug 322201), and asking for them then throws.
    #[wasm_bindgen(js_name = hasDatagrams)]
    fn has_datagrams() -> bool;
}

#[wasm_bindgen(
    inline_js = "export function canvasHasHdrOutput(canvas) { return canvas.getContext('webgpu').getConfiguration?.()?.toneMapping?.mode === 'extended' && matchMedia('(dynamic-range: high)').matches; }"
)]
extern "C" {
    #[wasm_bindgen(js_name = canvasHasHdrOutput)]
    fn canvas_has_hdr_output(canvas: &HtmlCanvasElement) -> bool;
}

// wgpu only creates pipelines synchronously, and Chromium builds those one after
// another while every upload waits. Until wgpu has asynchronous creation
// (https://github.com/gfx-rs/wgpu/pull/10438), a new pipeline starts as a
// stand-in that `setPipeline` swaps for the real one, and nothing may draw
// before `pipelinesBuilt`. Stand-ins have no methods, so every pipeline needs an
// explicit layout.
//
// Every build under way holds memory in the browser's graphics process, and a
// phone may close the page for it, so phones build one at a time.
#[wasm_bindgen(inline_js = "
const built = new WeakMap();
const building = [];
export function buildPipelinesAsynchronously(oneAtATime) {
    for (const kind of ['Render', 'Compute']) {
        GPUDevice.prototype[`create${kind}Pipeline`] = function (descriptor) {
            const standIn = {};
            const build = () => this[`create${kind}PipelineAsync`](descriptor).then(pipeline => { built.set(standIn, pipeline); });
            building.push(oneAtATime && building.length ? building.at(-1).then(build) : build());
            return standIn;
        };
        const encoder = globalThis[`GPU${kind}PassEncoder`].prototype;
        const setPipeline = encoder.setPipeline;
        encoder.setPipeline = function (pipeline) { setPipeline.call(this, built.get(pipeline) ?? pipeline); };
    }
}
export const nextTask = () => new Promise(done => setTimeout(done));
export async function pipelinesBuilt() { await Promise.all(building.splice(0)); }
")]
extern "C" {
    #[wasm_bindgen(js_name = buildPipelinesAsynchronously)]
    fn build_pipelines_asynchronously(one_at_a_time: bool);
    /// Leaves the page's thread to whatever waits for it.
    #[wasm_bindgen(js_name = nextTask)]
    async fn next_task();
    #[wasm_bindgen(js_name = pipelinesBuilt, catch)]
    async fn pipelines_built() -> Result<JsValue, JsValue>;
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn log_transport_error(message: &str);
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
#[derive(Default)]
pub struct PlaygroundAdaptationClock {
    clock: AdaptationClock,
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
impl PlaygroundAdaptationClock {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn advance(&mut self, elapsed_seconds: f64) {
        self.clock.advance(elapsed_seconds);
    }

    pub fn seconds(&self) -> f32 {
        self.clock.seconds()
    }

    pub fn frame_rendered(&mut self) {
        self.clock.frame_rendered();
    }
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
#[derive(Default)]
pub struct PlaygroundLightningClock {
    clock: crate::storm::LightningClock,
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
impl PlaygroundLightningClock {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn advance(&mut self, world_time_seconds: f64) -> Vec<f64> {
        self.clock.advance(world_time_seconds).to_vec()
    }
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
#[derive(Default)]
pub struct PlaygroundFramePacer {
    pacer: FramePacer,
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
impl PlaygroundFramePacer {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn frame_due(&mut self, elapsed_seconds: f64, frame_rate_cap: Option<f64>) -> bool {
        self.pacer.frame_due(elapsed_seconds, frame_rate_cap)
    }

    pub fn frame_rendered(&mut self, frame_rate_cap: Option<f64>) {
        self.pacer.frame_rendered(frame_rate_cap);
    }
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub struct PlaygroundResolutionController {
    controller: ResolutionController,
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
impl PlaygroundResolutionController {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self {
            controller: ResolutionController::new(1.0),
        }
    }

    pub fn record_frame(&mut self, frame_ms: f64, frame_rate: f64) -> f32 {
        self.controller.record_frame(
            frame_ms,
            1000.0 / frame_rate,
            [crate::MINIMUM_RENDER_SCALE, 1.0],
        )
    }
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn playground_scene_render_size(
    output_width: u32,
    output_height: u32,
    render_scale: f32,
) -> Vec<u32> {
    let (width, height) = scene_render_size(output_width, output_height, render_scale);
    vec![width, height]
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn adapting_field_blur_shader_source() -> String {
    crate::ADAPTING_FIELD_BLUR_SHADER.to_owned()
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn vision_shader_source() -> String {
    crate::VISION_SHADER.to_owned()
}

/// Texels along each axis of the scene illumination and adapting field textures.
#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn adapting_field_texels() -> Vec<u32> {
    vec![crate::ILLUMINATION_TEXELS, crate::ADAPTING_FIELD_TEXELS]
}

/// The quad instance that draws the view's picture for the adapting field.
#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn view_picture_instance() -> u32 {
    AdaptingField::PICTURE_INSTANCE.start
}

#[cfg(feature = "playground")]
use crate::{PLAYGROUND_STARTUP_SHADER, sample_world_geometry};
#[cfg(feature = "playground")]
use game::{celestial_lighting, moon_phase, procedural_world_environment_interpolated};

const MAXIMUM_PENDING_INPUTS: usize = 15;
/// Room for several of the largest snapshots while the page is busy with a frame.
/// The browser throws away the oldest datagrams beyond it.
const MAXIMUM_WAITING_DATAGRAMS: u32 = 64;
/// How long a match may stay silent before the page connects again, in time in
/// which the page is awake. The server sends something every tick, so silence
/// means a connection that carries nothing, such as that of a phone which has left a
/// network, or Safari's if it takes no more from streams (`protocol::LANES`). A
/// change of cells should interrupt it for a shorter time, after which snapshots
/// go on at once, while a new connection repeats its lost packets later and later.
const MAXIMUM_SILENCE_SECONDS: f64 = 3.0;

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn production_scene_shader_source() -> String {
    SCENE_SHADER.to_owned()
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn occluder_field_shader_source() -> String {
    OCCLUDER_FIELD_SHADER.to_owned()
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn landform_horizon_shader_source() -> String {
    LANDFORM_HORIZON_SHADER.to_owned()
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn playground_landform_horizon_shader_source() -> String {
    crate::playground_landform_horizon_shader_source().to_owned()
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn playground_scene_shader_source() -> String {
    crate::playground_scene_shader_source().to_owned()
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn terrain_depth_shader_source() -> String {
    crate::TERRAIN_DEPTH_SHADER.to_owned()
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn playground_direct_terrain_depth_shader_source() -> String {
    crate::PLAYGROUND_DIRECT_TERRAIN_DEPTH_SHADER.to_owned()
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn bed_light_map_shader_source() -> String {
    crate::BED_LIGHT_MAP_SHADER.to_owned()
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
/// What the graphics preset `quality` draws, as `waves` and `caustics` query
/// parameters.
pub fn graphics_preset_detail(quality: &str) -> Result<String, JsValue> {
    let detail = crate::GraphicsQuality::parse(quality)
        .ok_or_else(|| JsValue::from_str("unknown graphics quality"))?
        .detail();
    Ok(format!(
        "waves={}&caustics={}",
        detail.waves.name(),
        detail.caustics.name(),
    ))
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn production_camera_height_m() -> f32 {
    DroneCamera::PRODUCTION_HEIGHT_M
}

#[cfg(feature = "playground")]
/// The elevation of the first landform or sea surface point on the camera's
/// eye ray through the view point (`view_x`, `view_y`), offset from the image
/// centre in image heights. A camera inside terrain gets its own height.
#[wasm_bindgen]
#[allow(clippy::too_many_arguments)]
pub fn playground_terrain_elevation_m(
    world_width_m: f32,
    world_height_m: f32,
    match_seed: u64,
    camera_x_m: f32,
    camera_y_m: f32,
    camera_height_m: f32,
    view_height_m: f32,
    view_x: f32,
    view_y: f32,
    image_height_px: u32,
) -> Result<f32, JsValue> {
    let camera = DroneCamera {
        world_geometry: WorldGeometry::new(f64::from(world_width_m), f64::from(world_height_m))
            .map_err(|error| JsValue::from_str(&error.to_string()))?,
        center_m: Vector::new(camera_x_m, camera_y_m),
        height_m: camera_height_m,
        view_height_m,
    };
    Ok(camera
        .terrain_point(match_seed, Vector::new(view_x, view_y), image_height_px)
        .1)
}

#[cfg(feature = "playground")]
/// The camera x, camera y and world time of the nearest view, in place and
/// later time, that meets `conditions`: one of `NAMED_PLACES`, or ranges as
/// `PlaceConditions` reads them. Nothing if the search
/// finds none within a month.
#[wasm_bindgen]
pub fn playground_find_place(
    match_seed: u64,
    camera_x_m: f32,
    camera_y_m: f32,
    view_height_m: f32,
    world_time_seconds: f64,
    conditions: &str,
) -> Result<Option<Vec<f64>>, String> {
    let start = crate::PlaceView {
        center_m: Vector::new(camera_x_m, camera_y_m),
        height_m: view_height_m,
        world_time_seconds,
    };
    Ok(
        crate::find_place(match_seed, start, &conditions.parse()?).map(|view| {
            vec![
                f64::from(view.center_m.x),
                f64::from(view.center_m.y),
                view.world_time_seconds,
            ]
        }),
    )
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn environment_field_shader_source() -> String {
    ENVIRONMENT_FIELD_SHADER.to_owned()
}

#[cfg(feature = "playground")]
/// Width, height, and layer count of the open-water texture.
#[wasm_bindgen]
pub fn open_water_texture_size() -> Vec<u32> {
    crate::OPEN_WATER_TEXTURE_SIZE.to_vec()
}

#[cfg(feature = "playground")]
/// Width, height, and layer count of the environment field texture.
#[wasm_bindgen]
pub fn environment_field_texture_size() -> Vec<u32> {
    vec![
        ENVIRONMENT_FIELD_TEXTURE_TEXELS,
        ENVIRONMENT_FIELD_TEXTURE_TEXELS,
        ENVIRONMENT_FIELD_LAYERS,
    ]
}

#[cfg(feature = "playground")]
/// Width, height, and layer count of the occluder field texture.
#[wasm_bindgen]
pub fn occluder_field_texture_size() -> Vec<u32> {
    vec![
        OCCLUDER_FIELD_TEXELS,
        OCCLUDER_FIELD_TEXELS,
        OCCLUDER_FIELD_TEXTURE_LAYERS as u32,
    ]
}

#[cfg(feature = "playground")]
/// The first landform horizon layer of the occluder field texture.
#[wasm_bindgen]
pub fn landform_horizon_layer() -> u32 {
    LANDFORM_HORIZON_LAYER as u32
}

#[cfg(feature = "playground")]
/// The first of the wave grid's three layers in the occluder field texture.
#[wasm_bindgen]
pub fn wave_grid_layer() -> u32 {
    WAVE_GRID_LAYER as u32
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn terrain_cache_shader_source() -> String {
    crate::TERRAIN_CACHE_SHADER.to_owned()
}

#[cfg(feature = "playground")]
/// Width, height, and rgba32float layers of the terrain cache texture.
#[wasm_bindgen]
pub fn terrain_cache_texture_size() -> Vec<u32> {
    use crate::terrain_cache::{TERRAIN_CACHE_LAYERS, TERRAIN_CACHE_TEXELS};
    vec![
        TERRAIN_CACHE_TEXELS,
        TERRAIN_CACHE_TEXELS,
        TERRAIN_CACHE_LAYERS,
    ]
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn baked_surface_shader_source() -> String {
    BAKED_SURFACE_SHADER.to_owned()
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn playground_baked_surface_shader_source() -> String {
    crate::PLAYGROUND_BAKED_SURFACE_SHADER.to_owned()
}

/// The lab's baked surface schedule, kept between frames, for a scene of the
/// given size on a desktop or touch device.
#[cfg(feature = "playground")]
#[wasm_bindgen]
pub struct PlaygroundBakedSurface(BakedSurface);

#[cfg(feature = "playground")]
#[wasm_bindgen]
impl PlaygroundBakedSurface {
    #[wasm_bindgen(constructor)]
    pub fn new(
        scene_width: u32,
        scene_height: u32,
        touch_screen: bool,
        device_memory_gb: Option<f64>,
    ) -> Self {
        Self(BakedSurface::new(baked_surface_sizes(
            (scene_width, scene_height),
            crate::baked_surface_memory_bytes(touch_screen, device_memory_gb),
        )))
    }

    /// Width and height, then the rgba16float height and rgba8unorm colour
    /// layer counts of the bake textures.
    pub fn texture_size(&self) -> Vec<u32> {
        let sizes = self.0.sizes();
        vec![
            sizes.texels[0],
            sizes.texels[1],
            crate::BAKED_SURFACE_LEVELS,
            crate::BAKED_SURFACE_LEVELS * crate::BAKED_SURFACE_COLOR_LAYERS,
        ]
    }

    /// Records that the latest frame's bake pass was encoded.
    pub fn commit(&mut self) {
        self.0.commit();
    }

    /// Rebakes from the next frame on, after a tuning change.
    pub fn invalidate(&mut self) {
        self.0.invalidate();
    }
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn playground_baked_surface_fill_bytes() -> usize {
    crate::baked_surface::BAKED_SURFACE_FILL_BYTES
}

/// The lab's occluder grid spacing, kept between frames.
#[cfg(feature = "playground")]
#[wasm_bindgen]
#[derive(Default)]
pub struct PlaygroundFieldGridHistory(FieldGridHistory);

#[cfg(feature = "playground")]
#[wasm_bindgen]
impl PlaygroundFieldGridHistory {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }
}

/// The lab's terrain cache schedule, kept between frames.
#[cfg(feature = "playground")]
#[wasm_bindgen]
#[derive(Default)]
pub struct PlaygroundTerrainCache(TerrainCache);

#[cfg(feature = "playground")]
#[wasm_bindgen]
impl PlaygroundTerrainCache {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records that the latest frame's fill pass was encoded.
    pub fn commit(&mut self) {
        self.0.commit();
    }
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn playground_terrain_cache_fill_bytes() -> usize {
    crate::terrain_cache::TERRAIN_CACHE_FILL_BYTES
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn playground_occluder_field_shader_source() -> String {
    crate::playground_occluder_field_shader_source().to_owned()
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub struct PlaygroundSceneFrame {
    uniforms: Vec<u8>,
    field_grids: Vec<f32>,
    landform_quads: Vec<u32>,
    scene_strips: Vec<u32>,
    terrain_cache_fill: Vec<u8>,
    terrain_cache_workgroups: u32,
    baked_surface_fill: Vec<u8>,
    baked_surface_workgroups: u32,
    wave_tiles: crate::WaveTileUniforms,
    open_water: game::OpenWaterGrid,
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
impl PlaygroundSceneFrame {
    #[wasm_bindgen(getter)]
    pub fn uniforms(&self) -> Vec<u8> {
        self.uniforms.clone()
    }

    /// Environment, occluder, landform horizon, and wave grid workgroup counts
    /// (2, 3, 3, and 2 values), then column spacing, row spacing, columns and
    /// rows for each occluder layer.
    #[wasm_bindgen(getter)]
    pub fn field_grids(&self) -> Vec<f32> {
        self.field_grids.clone()
    }

    /// The terrain depth's first and end landform quad column, then row: draw
    /// six vertices per column from the first column's, one instance per row.
    #[wasm_bindgen(getter)]
    pub fn landform_quads(&self) -> Vec<u32> {
        self.landform_quads.clone()
    }

    /// Vertices of a strip and strips, one instance each, that draw the view
    /// with the production scene's pipeline, then the first instance that draws
    /// the adapting field's picture.
    #[wasm_bindgen(getter)]
    pub fn scene_strips(&self) -> Vec<u32> {
        self.scene_strips.clone()
    }

    /// The terrain cache fill table; dispatch the fill pass only when
    /// `terrain_cache_workgroups` is positive.
    #[wasm_bindgen(getter)]
    pub fn terrain_cache_fill(&self) -> Vec<u8> {
        self.terrain_cache_fill.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn terrain_cache_workgroups(&self) -> u32 {
        self.terrain_cache_workgroups
    }

    /// The bake table; dispatch `generate_baked_surface` only when
    /// `baked_surface_workgroups` is positive, after the terrain cache fill.
    #[wasm_bindgen(getter)]
    pub fn baked_surface_fill(&self) -> Vec<u8> {
        self.baked_surface_fill.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn baked_surface_workgroups(&self) -> u32 {
        self.baked_surface_workgroups
    }

    /// The open-water texture's rg16uint texels, layer by layer.
    #[wasm_bindgen(getter)]
    pub fn open_water(&self) -> Vec<u16> {
        bytemuck::cast_slice(&self.open_water.shares()).to_vec()
    }

    /// The wave tiles' state, which their generation and the scene read.
    #[wasm_bindgen(getter)]
    pub fn wave_tiles(&self) -> Vec<u8> {
        bytemuck::bytes_of(&self.wave_tiles).to_vec()
    }

    /// Workgroups of `generate_wave_tile_columns` then of
    /// `generate_wave_tile_texel_rows`, each by the tile layers they
    /// transform; dispatch neither when the layers are zero, and copy that
    /// many layers into the texture after them.
    #[wasm_bindgen(getter)]
    pub fn wave_tile_workgroups(&self) -> Vec<u32> {
        self.wave_tiles.workgroups().to_vec()
    }
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn wave_tile_shader_source() -> String {
    crate::WAVE_TILE_SHADER.to_owned()
}

#[cfg(feature = "playground")]
/// Width, height, and layer count of the wave tile texture, then the bytes
/// of its packed texels, of the transform's columns, and of the tiles' state.
#[wasm_bindgen]
pub fn wave_tile_texture_size() -> Vec<u32> {
    crate::wave_tile_buffer_sizes().to_vec()
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn playground_startup_shader_source() -> String {
    PLAYGROUND_STARTUP_SHADER.to_owned()
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn playground_diagnostic_shader_source(name: &str) -> Result<String, JsValue> {
    crate::playground_diagnostic_shader_source(name)
        .map(str::to_owned)
        .ok_or_else(|| JsValue::from_str("unknown playground diagnostic shader"))
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub struct PlaygroundWorldGeometrySample {
    raw_x_m: f32,
    raw_y_m: f32,
    canonical_x_m: f32,
    canonical_y_m: f32,
    normalized_x: f32,
    normalized_y: f32,
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub struct PlaygroundEnvironmentSample {
    surface_air_temperature_c: f32,
    wind_x_m_s: f32,
    wind_y_m_s: f32,
    upper_wind_x_m_s: f32,
    upper_wind_y_m_s: f32,
    relative_humidity: f32,
    lift: f32,
    cloudiness: f32,
    instability: f32,
    upper_cloudiness: f32,
    rain_rate_mm_h: f32,
    sun_x: f32,
    sun_y: f32,
    sun_z: f32,
    sun_intensity: f32,
    moon_x: f32,
    moon_y: f32,
    moon_z: f32,
    moon_intensity: f32,
    solar_eclipse_fraction: f32,
    lunar_penumbra_fraction: f32,
    lunar_umbra_fraction: f32,
    ambient_intensity: f32,
    ground_temperature_c: f32,
    water_temperature_c: f32,
    seasonal_snow_cover: f32,
    polar_ice_closure: f32,
    solid_ice_cover: f32,
    water_height_m: f32,
    water_depth_m: f32,
    current_x_m_s: f32,
    current_y_m_s: f32,
    wave_orbital_x_m_s: f32,
    wave_orbital_y_m_s: f32,
    significant_wave_height_m: f32,
    wave_surface_displacement_m: f32,
    rogue_crest_excess_m: f32,
}

#[cfg(feature = "playground")]
macro_rules! environment_sample_getters {
    ($($name:ident),+ $(,)?) => {
        $(
            #[wasm_bindgen]
            impl PlaygroundEnvironmentSample {
                #[wasm_bindgen(getter)]
                pub fn $name(&self) -> f32 {
                    self.$name
                }
            }
        )+
    };
}

#[cfg(feature = "playground")]
environment_sample_getters!(
    surface_air_temperature_c,
    wind_x_m_s,
    wind_y_m_s,
    upper_wind_x_m_s,
    upper_wind_y_m_s,
    relative_humidity,
    lift,
    cloudiness,
    instability,
    upper_cloudiness,
    rain_rate_mm_h,
    sun_x,
    sun_y,
    sun_z,
    sun_intensity,
    moon_x,
    moon_y,
    moon_z,
    moon_intensity,
    solar_eclipse_fraction,
    lunar_penumbra_fraction,
    lunar_umbra_fraction,
    ambient_intensity,
    ground_temperature_c,
    water_temperature_c,
    seasonal_snow_cover,
    polar_ice_closure,
    solid_ice_cover,
    water_height_m,
    water_depth_m,
    current_x_m_s,
    current_y_m_s,
    wave_orbital_x_m_s,
    wave_orbital_y_m_s,
    significant_wave_height_m,
    wave_surface_displacement_m,
    rogue_crest_excess_m,
);

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn sample_playground_environment(
    width_m: f32,
    height_m: f32,
    match_seed: u64,
    tick: u64,
    tick_fraction: f32,
    center_x_m: f32,
    center_y_m: f32,
) -> Result<PlaygroundEnvironmentSample, JsValue> {
    let geometry = WorldGeometry::new(f64::from(width_m), f64::from(height_m))
        .map_err(|error| error.to_string())?;
    let sample = procedural_world_environment_interpolated(
        geometry,
        match_seed,
        tick,
        tick_fraction,
        Vector::new(center_x_m, center_y_m),
    );
    let lighting = celestial_lighting(sample.celestial);
    Ok(PlaygroundEnvironmentSample {
        surface_air_temperature_c: sample.weather.surface_air_temperature_c,
        wind_x_m_s: sample.weather.wind_velocity_m_s.x,
        wind_y_m_s: sample.weather.wind_velocity_m_s.y,
        upper_wind_x_m_s: sample.weather.upper_wind_velocity_m_s.x,
        upper_wind_y_m_s: sample.weather.upper_wind_velocity_m_s.y,
        relative_humidity: sample.weather.relative_humidity,
        lift: sample.weather.lift,
        cloudiness: sample.weather.cloudiness,
        instability: sample.weather.instability,
        upper_cloudiness: sample.weather.upper_cloudiness,
        rain_rate_mm_h: game::rain_rate_mm_h(sample.weather.rain_intensity),
        sun_x: lighting.sun_direction[0],
        sun_y: lighting.sun_direction[1],
        sun_z: lighting.sun_direction[2],
        sun_intensity: lighting.sun_intensity,
        moon_x: lighting.moon_direction[0],
        moon_y: lighting.moon_direction[1],
        moon_z: lighting.moon_direction[2],
        moon_intensity: lighting.moon_intensity,
        solar_eclipse_fraction: lighting.solar_eclipse_fraction,
        lunar_penumbra_fraction: lighting.lunar_penumbra_fraction,
        lunar_umbra_fraction: lighting.lunar_umbra_fraction,
        ambient_intensity: lighting.ambient_intensity,
        ground_temperature_c: sample.surface_climate.ground_temperature_c,
        water_temperature_c: sample.surface_climate.water_temperature_c,
        seasonal_snow_cover: sample.surface_climate.seasonal_snow_cover,
        polar_ice_closure: sample.surface_climate.polar_ice_closure,
        solid_ice_cover: sample.surface_climate.solid_ice_cover,
        water_height_m: sample.water_height_m,
        water_depth_m: sample.environment.water_depth_m as f32,
        current_x_m_s: sample.ocean.current_velocity_m_s.x,
        current_y_m_s: sample.ocean.current_velocity_m_s.y,
        wave_orbital_x_m_s: sample.ocean.wave_orbital_velocity_m_s.x,
        wave_orbital_y_m_s: sample.ocean.wave_orbital_velocity_m_s.y,
        significant_wave_height_m: sample.ocean.significant_wave_height_m,
        wave_surface_displacement_m: sample.ocean.surface_displacement_m,
        rogue_crest_excess_m: sample.ocean.rogue_crest_excess_m,
    })
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn sample_playground_view_cloud_state(
    world_width_m: f32,
    world_height_m: f32,
    match_seed: u64,
    tick: u64,
    tick_fraction: f32,
    camera_x_m: f32,
    camera_y_m: f32,
) -> Result<Vec<f32>, JsValue> {
    let geometry = WorldGeometry::new(f64::from(world_width_m), f64::from(world_height_m))
        .map_err(|error| JsValue::from_str(&error.to_string()))?;
    let state = sample_view_cloud_state(
        geometry,
        match_seed,
        tick,
        tick_fraction,
        Vector::new(camera_x_m, camera_y_m),
    );
    Ok(vec![
        state.low_wind_velocity_m_s.x,
        state.low_wind_velocity_m_s.y,
        state.upper_wind_velocity_m_s.x,
        state.upper_wind_velocity_m_s.y,
    ])
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn sample_playground_world_phases(world_time_seconds: f64) -> Vec<f32> {
    let conditions =
        world_celestial_conditions(WorldGeometry::default(), world_time_seconds, Vector::ZERO);
    vec![
        conditions.day_phase,
        conditions.season_phase,
        conditions.lunar_longitude_phase,
        moon_phase(conditions),
    ]
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn playground_scene_uniform_bytes() -> usize {
    mem::size_of::<SceneUniforms>()
}

#[cfg(feature = "playground")]
/// Scene uniforms for the lab's world clock, with the field grids they
/// describe. The view-local cloud motion and exposure/output rows come from lab
/// state.
#[wasm_bindgen]
#[allow(clippy::too_many_arguments)]
pub fn playground_scene_uniforms(
    world_width_m: f32,
    world_height_m: f32,
    match_seed: u64,
    tick: u64,
    tick_fraction: f32,
    camera_x_m: f32,
    camera_y_m: f32,
    view_height_m: f32,
    camera_height_m: f32,
    render_width_px: u32,
    render_height_px: u32,
    scene_height_px: u32,
    css_view_height_px: f32,
    view_cloud_motion_m: &[f32],
    exposure_and_output: &[f32],
    lightning_from_seconds: f64,
    lightning_to_seconds: f64,
    landform_shadow_reach_m: f32,
    terrain_cache: &mut PlaygroundTerrainCache,
    baked_surface: &mut PlaygroundBakedSurface,
    field_grid_history: &mut PlaygroundFieldGridHistory,
    wave_detail: &str,
    caustics: &str,
) -> Result<PlaygroundSceneFrame, JsValue> {
    let wave_tile_layers = crate::GraphicsQuality::parse(wave_detail)
        .ok_or_else(|| JsValue::from_str("unknown graphics detail"))?
        .wave_tile_layers();
    let caustics =
        crate::Caustics::parse(caustics).ok_or_else(|| JsValue::from_str("unknown caustics"))?;
    let geometry = WorldGeometry::new(f64::from(world_width_m), f64::from(world_height_m))
        .map_err(|error| JsValue::from_str(&error.to_string()))?;
    let row = |values: &[f32]| -> Result<[f32; 4], JsValue> {
        values
            .try_into()
            .map_err(|_| JsValue::from_str("scene uniform rows need four values"))
    };
    let view_cloud_motion_m = row(view_cloud_motion_m)?;
    let scalar_time = scalar_field_time_coordinates_interpolated(tick, tick_fraction);
    let vector_time = vector_field_time_coordinates_interpolated(geometry, tick, tick_fraction);
    let cloud_time = game::cloud_field_time_coordinates_interpolated(tick, tick_fraction);
    let world_time_seconds = (tick as f64 + f64::from(tick_fraction)) / TICKS_PER_SECOND as f64;
    let celestial = world_celestial_conditions(geometry, world_time_seconds, Vector::ZERO);
    let orbit = celestial_orbit(celestial);
    let view_size_m = [
        view_width_m(
            render_width_px as f32 / render_height_px as f32,
            view_height_m,
        ),
        view_height_m,
    ];
    let lightning_sources = crate::lightning_sources(
        &mut crate::StormField::default(),
        geometry,
        match_seed,
        lightning_from_seconds,
        lightning_to_seconds,
        [f64::from(camera_x_m), f64::from(camera_y_m)],
    );
    let wind_m_s = sample_view_cloud_state(
        geometry,
        match_seed,
        tick,
        tick_fraction,
        Vector::new(camera_x_m, camera_y_m),
    )
    .low_wind_velocity_m_s;
    let sea = crate::view_sea(
        geometry,
        match_seed,
        tick,
        tick_fraction,
        [camera_x_m, camera_y_m],
    );
    let grids = field_grids(
        geometry,
        world_time_seconds,
        [camera_x_m, camera_y_m],
        view_size_m,
        view_cloud_motion_m,
        sea.forcing.surface_wind_velocity_m_s.length(),
        FieldGridTuning {
            landform_shadow_reach_m,
        },
        &mut field_grid_history.0,
    );
    let (occluder_field_grid_m, occluder_field_texels) = grids.occluder_uniforms();
    let (wave_grid_m, wave_grid_texels) = grids.wave_uniforms();
    let open_water =
        crate::open_water_grid(geometry, match_seed, [camera_x_m, camera_y_m], view_size_m);
    let terrain_cache_frame =
        terrain_cache
            .0
            .frame(geometry, match_seed, [camera_x_m, camera_y_m], view_size_m);
    let pixel_footprint_m = visual_pixel_footprint_m(view_height_m, scene_height_px);
    baked_surface.0.bake_kelp(caustics.draws_kelp());
    baked_surface
        .0
        .bake_season(seasonal_phase_factors(celestial.season_phase)[3]);
    let baked_surface_frame = baked_surface.0.frame(
        geometry,
        match_seed,
        [camera_x_m, camera_y_m],
        view_size_m,
        pixel_footprint_m,
    );
    let camera = DroneCamera {
        height_m: camera_height_m,
        ..DroneCamera::production(geometry, Vector::new(camera_x_m, camera_y_m), view_height_m)
    };
    let waves = ocean_wave_uniforms(
        geometry,
        match_seed,
        tick,
        tick_fraction,
        [camera_x_m, camera_y_m],
    );
    let wave_tiles = wave_tile_uniforms(
        geometry,
        match_seed,
        tick,
        tick_fraction,
        [camera_x_m, camera_y_m],
        view_size_m,
        pixel_footprint_m,
        wind_m_s.into(),
        wave_tile_layers,
        &sea,
    );
    let uniforms = SceneUniforms {
        camera_and_view_m: [camera_x_m, camera_y_m, view_size_m[0], view_size_m[1]],
        drone_camera: camera.scene_uniform_row(),
        scalar_field_noise_times: [
            scalar_time.air_temperature,
            scalar_time.upper_air_temperature,
            scalar_time.water_vapor,
        ]
        .map(noise_time_uniform),
        match_seed: [match_seed as u32, (match_seed >> 32) as u32],
        world_size_m: [world_width_m, world_height_m],
        inverse_world_size_m: [world_width_m.recip(), world_height_m.recip()],
        css_view_height_px,
        fog_reflectance: 0.0,
        world_phases_and_pixel_footprint_m: [
            celestial.day_phase,
            celestial.season_phase,
            celestial.lunar_longitude_phase,
            pixel_footprint_m,
        ],
        pressure_noise_times: vector_time.pressure.map(noise_time_uniform),
        ocean_current_noise_time: noise_time_uniform(vector_time.ocean_current),
        seasonal_phase_factors: seasonal_phase_factors(celestial.season_phase),
        celestial_orbit_angles: [
            orbit.solar_declination_rad as f32,
            orbit.solar_right_ascension_rad as f32,
            orbit.lunar_declination_rad as f32,
            orbit.lunar_right_ascension_rad as f32,
        ],
        celestial_orbit_light: [
            orbit.illuminated_fraction as f32,
            orbit.lunar_penumbra_fraction,
            orbit.lunar_umbra_fraction,
            0.0,
        ],
        view_cloud_motion_m,
        cloud_noise_times: cloud_noise_time_uniforms(cloud_time),
        exposure_and_output: row(exposure_and_output)?,
        lightning_sources,
        environment_field_grid_m: grids.environment.uniforms,
        environment_field_texels: grids.environment.texel_uniforms(),
        cloud_weather_grid_m: grids.cloud_weather.uniforms,
        cloud_weather_texels: grids.cloud_weather.texel_uniforms(),
        cloud_shadow_grids: grids.cloud_shadow_grids,
        occluder_field_grid_m,
        occluder_field_texels,
        wave_grid_m,
        wave_grid_texels,
        open_water_grid_m: open_water.rows_m([camera_x_m, camera_y_m].map(f64::from)),
        terrain_cache_grid_m: terrain_cache_frame.grid_m,
        terrain_cache_texels: terrain_cache_frame.texels,
        terrain_cache_level: terrain_cache_frame.level,
        baked_surface_grid_m: baked_surface_frame.grid_m,
        baked_surface_texels: baked_surface_frame.texels,
        baked_surface_level: baked_surface_frame.level,
        baked_surface_other_grid_m: baked_surface_frame.other_grid_m,
        baked_surface_other_texels: baked_surface_frame.other_texels,
        ocean_swell_clock: waves.swell_clock,
        ocean_swell_knots: waves.swell_knots,
        ocean_wave_band_rotations: waves.band_rotations,
        ocean_wave_table: waves.table,
    };
    let mut field_grid_summary: Vec<f32> = grids
        .environment_workgroups()
        .into_iter()
        .chain(grids.occluder_workgroups())
        .chain(grids.landform_horizon_workgroups())
        .chain(grids.wave.workgroups())
        .map(|count| count as f32)
        .collect();
    for grid in &grids.occluders {
        field_grid_summary.extend([
            grid.uniforms[2],
            grid.uniforms[3],
            grid.texels[0] as f32,
            grid.texels[1] as f32,
        ]);
    }
    Ok(PlaygroundSceneFrame {
        uniforms: bytemuck::bytes_of(&uniforms).to_vec(),
        field_grids: field_grid_summary,
        landform_quads: grids
            .landform_quads()
            .into_iter()
            .flat_map(|range| [range.start, range.end])
            .collect(),
        scene_strips: {
            let [vertices, rows] = grids.scene_strips(ScenePicture::View);
            let [_, picture_rows] = grids.scene_strips(ScenePicture::AdaptingField);
            vec![vertices.end, rows.end, picture_rows.start]
        },
        terrain_cache_fill: terrain_cache_frame.fill_bytes().0.to_vec(),
        terrain_cache_workgroups: terrain_cache_frame.fill_bytes().1,
        baked_surface_fill: baked_surface_frame.fill_bytes().0.to_vec(),
        baked_surface_workgroups: baked_surface_frame.fill_bytes().1,
        wave_tiles,
        open_water,
    })
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
impl PlaygroundWorldGeometrySample {
    #[wasm_bindgen(getter)]
    pub fn raw_x_m(&self) -> f32 {
        self.raw_x_m
    }

    #[wasm_bindgen(getter)]
    pub fn raw_y_m(&self) -> f32 {
        self.raw_y_m
    }

    #[wasm_bindgen(getter)]
    pub fn canonical_x_m(&self) -> f32 {
        self.canonical_x_m
    }

    #[wasm_bindgen(getter)]
    pub fn canonical_y_m(&self) -> f32 {
        self.canonical_y_m
    }

    #[wasm_bindgen(getter)]
    pub fn normalized_x(&self) -> f32 {
        self.normalized_x
    }

    #[wasm_bindgen(getter)]
    pub fn normalized_y(&self) -> f32 {
        self.normalized_y
    }
}

#[cfg(feature = "playground")]
#[wasm_bindgen]
pub fn sample_playground_world_geometry(
    width_m: f32,
    height_m: f32,
    raw_x_m: f32,
    raw_y_m: f32,
) -> Result<PlaygroundWorldGeometrySample, JsValue> {
    let geometry = WorldGeometry::new(f64::from(width_m), f64::from(height_m))
        .map_err(|error| error.to_string())?;
    let sample = sample_world_geometry(geometry, [raw_x_m, raw_y_m], 0.0);
    Ok(PlaygroundWorldGeometrySample {
        raw_x_m: sample.raw_center_m[0],
        raw_y_m: sample.raw_center_m[1],
        canonical_x_m: sample.canonical_center_m[0],
        canonical_y_m: sample.canonical_center_m[1],
        normalized_x: sample.normalized_world[0],
        normalized_y: sample.normalized_world[1],
    })
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SceneVertex {
    position: [f32; 2],
    color: [f32; 3],
    is_terrain: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SceneUniforms {
    camera_and_view_m: [f32; 4],
    drone_camera: [f32; 4],
    scalar_field_noise_times: [[u32; 4]; 3],
    match_seed: [u32; 2],
    world_size_m: [f32; 2],
    inverse_world_size_m: [f32; 2],
    css_view_height_px: f32,
    fog_reflectance: f32,
    world_phases_and_pixel_footprint_m: [f32; 4],
    pressure_noise_times: [[u32; 4]; 4],
    ocean_current_noise_time: [u32; 4],
    seasonal_phase_factors: [f32; 4],
    celestial_orbit_angles: [f32; 4],
    celestial_orbit_light: [f32; 4],
    view_cloud_motion_m: [f32; 4],
    cloud_noise_times: [[[u32; 4]; 3]; 3],
    exposure_and_output: [f32; 4],
    lightning_sources: [[f32; 4]; 4],
    environment_field_grid_m: [f32; 4],
    environment_field_texels: [u32; 4],
    cloud_weather_grid_m: [f32; 4],
    cloud_weather_texels: [u32; 4],
    cloud_shadow_grids: [f32; 4],
    occluder_field_grid_m: [[f32; 4]; OCCLUDER_FIELD_LAYERS],
    occluder_field_texels: [[u32; 4]; OCCLUDER_FIELD_LAYERS],
    wave_grid_m: [f32; 4],
    wave_grid_texels: [u32; 4],
    open_water_grid_m: [f32; 4],
    terrain_cache_grid_m: [f32; 4],
    terrain_cache_texels: [u32; 4],
    terrain_cache_level: [u32; 4],
    baked_surface_grid_m: [f32; 4],
    baked_surface_texels: [u32; 4],
    baked_surface_level: [u32; 4],
    baked_surface_other_grid_m: [f32; 4],
    baked_surface_other_texels: [u32; 4],
    ocean_swell_clock: [f32; 4],
    ocean_swell_knots: [[f32; 4]; 30],
    ocean_wave_band_rotations: [[f32; 4]; OCEAN_WAVE_BAND_ROTATION_ROWS],
    ocean_wave_table: [[[f32; 4]; OCEAN_WAVE_DIRECTIONS]; OCEAN_WAVE_BAND_COUNT],
}

struct EnvironmentFields {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    input: wgpu::BindGroup,
    pipeline: wgpu::ComputePipeline,
    output_bind_group: wgpu::BindGroup,
}

impl EnvironmentFields {
    fn new(
        device: &wgpu::Device,
        uniform_buffer: &wgpu::Buffer,
        open_water: &wgpu::TextureView,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Environment fields"),
            size: wgpu::Extent3d {
                width: ENVIRONMENT_FIELD_TEXTURE_TEXELS,
                height: ENVIRONMENT_FIELD_TEXTURE_TEXELS,
                depth_or_array_layers: ENVIRONMENT_FIELD_LAYERS,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let input_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Environment field input layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                crate::OPEN_WATER_LAYOUT_ENTRY,
            ],
        });
        let input = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Environment field input bind group"),
            layout: &input_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.as_entire_binding(),
                },
                crate::open_water_entry(open_water),
            ],
        });
        let output_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Environment field output layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format: wgpu::TextureFormat::Rgba32Float,
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                },
                count: None,
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Environment field shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(ENVIRONMENT_FIELD_SHADER)),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Environment field pipeline layout"),
            bind_group_layouts: &[Some(&input_layout), Some(&output_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Environment field pipeline"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("generate_environment_fields"),
            compilation_options: Default::default(),
            cache: None,
        });
        let output_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Environment field output bind group"),
            layout: &output_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        Self {
            _texture: texture,
            view,
            input,
            pipeline,
            output_bind_group,
        }
    }

    /// Also transforms the wave tiles, which read the same scene uniforms.
    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene_uniform_bind_group: &wgpu::BindGroup,
        grids: &FieldGrids,
        (wave_tiles, wave_tile_uniforms): (&WaveTiles, &crate::WaveTileUniforms),
    ) {
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Environment field pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.input, &[]);
            pass.set_bind_group(1, &self.output_bind_group, &[]);
            let [columns, rows] = grids.environment_workgroups();
            pass.dispatch_workgroups(columns, rows, 1);
            wave_tiles.dispatch(&mut pass, scene_uniform_bind_group, wave_tile_uniforms);
        }
        wave_tiles.copy(encoder, wave_tile_uniforms);
    }
}

struct OccluderFields {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    pipeline: wgpu::ComputePipeline,
    input_bind_group: wgpu::BindGroup,
    output_bind_group: wgpu::BindGroup,
    landform_horizon_pipeline: wgpu::ComputePipeline,
    landform_horizon_input_bind_group: wgpu::BindGroup,
    landform_horizon_output_bind_group: wgpu::BindGroup,
    wave_grid_pipeline: wgpu::ComputePipeline,
    wave_grid_output_bind_group: wgpu::BindGroup,
}

impl OccluderFields {
    fn new(
        device: &wgpu::Device,
        uniform_buffer: &wgpu::Buffer,
        environment_fields: &EnvironmentFields,
        empty_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Occluder fields"),
            size: wgpu::Extent3d {
                width: OCCLUDER_FIELD_TEXELS,
                height: OCCLUDER_FIELD_TEXELS,
                depth_or_array_layers: OCCLUDER_FIELD_TEXTURE_LAYERS as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let layers_view = |layers: std::ops::Range<usize>| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                base_array_layer: layers.start as u32,
                array_layer_count: Some(layers.len() as u32),
                ..Default::default()
            })
        };
        let input_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Occluder field input layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let output_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Occluder field output layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format: wgpu::TextureFormat::Rgba16Float,
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                },
                count: None,
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Occluder field shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(OCCLUDER_FIELD_SHADER)),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Occluder field pipeline layout"),
            bind_group_layouts: &[
                Some(&input_layout),
                Some(empty_layout),
                Some(&output_layout),
                Some(&crate::cloud_shadow_layout(device)),
            ],
            immediate_size: 0,
        });
        let pipeline = |label, entry_point| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let input_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Occluder field input bind group"),
            layout: &input_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&environment_fields.view),
                },
            ],
        });
        let output_bind_group = |label, view: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &output_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                }],
            })
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Occluder field sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let landform_horizon_input_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Landform horizon input layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2Array,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
        let landform_horizon_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Landform horizon shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(LANDFORM_HORIZON_SHADER)),
        });
        let landform_horizon_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Landform horizon pipeline layout"),
                bind_group_layouts: &[
                    Some(&landform_horizon_input_layout),
                    Some(empty_layout),
                    Some(&output_layout),
                ],
                immediate_size: 0,
            });
        let landform_horizon_pipeline =
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Landform horizon pipeline"),
                layout: Some(&landform_horizon_pipeline_layout),
                module: &landform_horizon_shader,
                entry_point: Some("generate_landform_horizons"),
                compilation_options: Default::default(),
                cache: None,
            });
        let landform_horizon_input_bind_group =
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Landform horizon input bind group"),
                layout: &landform_horizon_input_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&layers_view(
                            0..LANDFORM_HORIZON_LAYER,
                        )),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            });
        Self {
            output_bind_group: output_bind_group(
                "Occluder field output bind group",
                &layers_view(0..LANDFORM_HORIZON_LAYER),
            ),
            landform_horizon_output_bind_group: output_bind_group(
                "Landform horizon output bind group",
                &layers_view(LANDFORM_HORIZON_LAYER..OCCLUDER_FIELD_LAYERS),
            ),
            wave_grid_output_bind_group: output_bind_group(
                "Wave grid output bind group",
                &layers_view(WAVE_GRID_LAYER..OCCLUDER_FIELD_TEXTURE_LAYERS),
            ),
            _texture: texture,
            view,
            sampler,
            pipeline: pipeline("Occluder field pipeline", "generate_occluder_fields"),
            wave_grid_pipeline: pipeline("Wave grid pipeline", "generate_wave_grid"),
            input_bind_group,
            landform_horizon_pipeline,
            landform_horizon_input_bind_group,
        }
    }

    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        empty_bind_group: &wgpu::BindGroup,
        cloud_shadows: &wgpu::BindGroup,
        grids: &FieldGrids,
    ) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Occluder field pass"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.input_bind_group, &[]);
        pass.set_bind_group(1, empty_bind_group, &[]);
        pass.set_bind_group(2, &self.output_bind_group, &[]);
        pass.set_bind_group(3, cloud_shadows, &[]);
        let [columns, rows, layers] = grids.occluder_workgroups();
        pass.dispatch_workgroups(columns, rows, layers);
        pass.set_pipeline(&self.landform_horizon_pipeline);
        pass.set_bind_group(0, &self.landform_horizon_input_bind_group, &[]);
        pass.set_bind_group(2, &self.landform_horizon_output_bind_group, &[]);
        let [columns, rows, layers] = grids.landform_horizon_workgroups();
        pass.dispatch_workgroups(columns, rows, layers);
        pass.set_pipeline(&self.wave_grid_pipeline);
        pass.set_bind_group(0, &self.input_bind_group, &[]);
        pass.set_bind_group(2, &self.wave_grid_output_bind_group, &[]);
        let [columns, rows] = grids.wave.workgroups();
        pass.dispatch_workgroups(columns, rows, 1);
    }
}

// History entries can retain the WASM heap after navigation. Release GPU
// allocations on pagehide, including while renderer construction is suspended.
struct PageGpuSession {
    window: web_sys::Window,
    on_page_hide: Closure<dyn FnMut()>,
    device: Rc<RefCell<Option<wgpu::Device>>>,
}

impl PageGpuSession {
    fn new(terminal_error: &Arc<AtomicBool>) -> Result<Self, JsValue> {
        let device = Rc::new(RefCell::new(None::<wgpu::Device>));
        let device_on_hide = Rc::clone(&device);
        let terminal_error = Arc::clone(terminal_error);
        let session = Self {
            window: web_sys::window()
                .ok_or_else(|| JsValue::from_str("browser window is unavailable"))?,
            on_page_hide: Closure::new(move || {
                terminal_error.store(true, Ordering::Release);
                if let Some(device) = device_on_hide.borrow().as_ref() {
                    device.destroy();
                }
            }),
            device,
        };
        session.window.add_event_listener_with_callback(
            "pagehide",
            session.on_page_hide.as_ref().unchecked_ref(),
        )?;
        Ok(session)
    }
}

impl Drop for PageGpuSession {
    fn drop(&mut self) {
        drop(self.window.remove_event_listener_with_callback(
            "pagehide",
            self.on_page_hide.as_ref().unchecked_ref(),
        ));
        if let Some(device) = self.device.borrow().as_ref() {
            device.destroy();
        }
    }
}

/// A canvas with the graphics device that is to draw into it. The first frame
/// configures the canvas for it, because until then another picture may go on
/// drawing there.
struct OpenCanvas {
    page_gpu_session: PageGpuSession,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    terminal_error: Arc<AtomicBool>,
}

async fn open_canvas(
    canvas: &HtmlCanvasElement,
    pixel_ratio: f64,
    high_dynamic_range: bool,
) -> Result<OpenCanvas, JsValue> {
    let terminal_error = Arc::new(AtomicBool::new(false));
    let page_gpu_session = PageGpuSession::new(&terminal_error)?;
    let mut instance_descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    instance_descriptor.backends = wgpu::Backends::BROWSER_WEBGPU;
    let instance = wgpu::Instance::new(instance_descriptor);
    let surface = instance
        .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
        .map_err(js_error)?;
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        })
        .await
        // The page looks for "no graphics adapter" to explain the failure.
        .map_err(|error| js_error(format!("no graphics adapter: {error}")))?;
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("WebGPU device"),
            required_features: wgpu::Features::empty(),
            // Adapters of WebGPU's compatibility mode, which draw only the simple
            // picture, have less.
            required_limits: wgpu::Limits::default().or_worse_values_from(&adapter.limits()),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: wgpu::Trace::Off,
        })
        .await
        .map_err(js_error)?;
    page_gpu_session.device.replace(Some(device.clone()));
    if terminal_error.load(Ordering::Acquire) {
        return Err(JsValue::from_str(
            "WebGPU became unavailable during startup",
        ));
    }
    let device_lost_callback = Arc::clone(&terminal_error);
    device.set_device_lost_callback(move |_, _| {
        device_lost_callback.store(true, Ordering::Release);
    });
    let uncaptured_error_callback = Arc::clone(&terminal_error);
    device.on_uncaptured_error(Arc::new(move |_| {
        uncaptured_error_callback.store(true, Ordering::Release);
    }));
    let (width, height) = canvas_dimensions(
        canvas,
        device.limits().max_texture_dimension_2d,
        pixel_ratio,
    );
    let mut config = surface
        .get_default_config(&adapter, width, height)
        .ok_or_else(|| JsValue::from_str("WebGPU surface has no supported configuration"))?;
    let capabilities = surface.get_capabilities(&adapter);
    let hdr_display = surface
        .display_hdr_info(&adapter)
        .coarse
        .is_some_and(|info| info.high_dynamic_range == Some(true));
    if high_dynamic_range
        && hdr_display
        && capabilities
            .color_spaces(wgpu::TextureFormat::Rgba16Float)
            .contains(wgpu::SurfaceColorSpaces::EXTENDED_SRGB)
    {
        let hdr_config = wgpu::SurfaceConfiguration {
            format: wgpu::TextureFormat::Rgba16Float,
            color_space: wgpu::SurfaceColorSpace::ExtendedSrgb,
            ..config.clone()
        };
        let tried: HtmlCanvasElement = canvas.clone_node()?.unchecked_into();
        instance
            .create_surface(wgpu::SurfaceTarget::Canvas(tried.clone()))
            .map_err(js_error)?
            .configure(&device, &hdr_config);
        if canvas_has_hdr_output(&tried) {
            config = hdr_config;
        }
    }
    Ok(OpenCanvas {
        page_gpu_session,
        device,
        queue,
        surface,
        config,
        terminal_error,
    })
}

struct Renderer {
    _page_gpu_session: PageGpuSession,
    canvas: HtmlCanvasElement,
    device: wgpu::Device,
    queue: wgpu::Queue,
    frame_queue: FrameQueue,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    configured: bool,
    pipeline: wgpu::RenderPipeline,
    illumination_pipeline: wgpu::RenderPipeline,
    boat_sprites: BoatSprites,
    clouds: crate::CloudLayerPass,
    adapting_field: AdaptingField,
    terrain_quad: wgpu::Buffer,
    surface_height: ((u32, u32), wgpu::TextureView),
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    scene_layout: wgpu::BindGroupLayout,
    scene_bind_group: wgpu::BindGroup,
    empty_bind_group: wgpu::BindGroup,
    environment_fields: EnvironmentFields,
    occluder_fields: OccluderFields,
    wave_tiles: WaveTiles,
    terrain_depth: TerrainDepth,
    terrain_depth_input: wgpu::BindGroup,
    bed_light: BedLightPass,
    bed_light_map: BedLightMap,
    bed_light_input: BedLightInput,
    terrain_cache_pass: TerrainCachePass,
    terrain_cache: TerrainCache,
    baked_surface_pass: BakedSurfacePass,
    baked_surface_input: wgpu::BindGroup,
    open_water: OpenWaterTexture,
    baked_surface: BakedSurface,
    baked_surface_resize: BakedSurfaceResize,
    /// None once even the smallest bake ran out of memory; the bake then keeps
    /// its size.
    bake_memory_bytes: Option<u64>,
    pending_baked_surface: Option<PendingBakedSurface>,
    vision: crate::VisionPass,
    vision_targets: Option<crate::VisionTargets>,
    vision_state: wgpu::BindGroup,
    terminal_error: Arc<AtomicBool>,
    cloud_motion: ViewCloudMotion,
    cloth: ClothPresentation,
    cloth_match_seed: Option<u64>,
    field_grid_history: FieldGridHistory,
    adaptation_clock: AdaptationClock,
    vision_noise_phase: f64,
    lightning_clock: crate::storm::LightningClock,
    lightning_storms: crate::StormField,
    graphics: GraphicsSettings,
    frame_pacer: FramePacer,
    seconds_since_drawn: f64,
    render_scale: f32,
    resolution: Option<ResolutionController>,
    frame_timing: Arc<Mutex<FrameTiming>>,
    presented_frames: u64,
}

#[allow(clippy::too_many_arguments)]
fn scene_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    environment_fields: &EnvironmentFields,
    occluder_fields: &OccluderFields,
    terrain_cache_pass: &TerrainCachePass,
    baked_surface_pass: &BakedSurfacePass,
    adapting_field: &AdaptingField,
    terrain_depth: &TerrainDepth,
    bed_light_map: &BedLightMap,
    boat_shadows: &crate::BoatShadowMaps,
    wave_tiles: &WaveTiles,
) -> wgpu::BindGroup {
    let baked = baked_surface_pass.textures();
    let [bed_light_map, bed_light_sampler, bed_light_draws] = bed_light_map.scene_entries();
    let [wave_tile_texture, wave_tile_sampler, wave_tile_uniforms] = wave_tiles.scene_entries();
    let [
        boat_shadow_maps,
        boat_shadow_frame,
        boat_sun_coverage,
        boat_sun_coverage_sampler,
        boat_sun_coverage_smear_sampler,
        lantern_sources,
        lantern_atlas,
        lantern_cells,
        lantern_sampler,
        wake_field,
        wake_field_sampler,
    ] = boat_shadows.scene_entries();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Scene bind group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&environment_fields.view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&occluder_fields.view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(&occluder_fields.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(&terrain_cache_pass.noise_view),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(&baked.height_view),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(&baked.color_view),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(&adapting_field.view),
            },
            wgpu::BindGroupEntry {
                binding: 8,
                resource: wgpu::BindingResource::TextureView(&terrain_depth.view),
            },
            boat_shadow_maps,
            boat_shadow_frame,
            boat_sun_coverage,
            boat_sun_coverage_sampler,
            boat_sun_coverage_smear_sampler,
            lantern_sources,
            lantern_atlas,
            lantern_cells,
            lantern_sampler,
            wake_field,
            wake_field_sampler,
            wave_tile_texture,
            wave_tile_sampler,
            wave_tile_uniforms,
            bed_light_map,
            bed_light_sampler,
            bed_light_draws,
        ],
    })
}

#[allow(clippy::too_many_arguments)]
fn bed_light_input(
    device: &wgpu::Device,
    pass: &BedLightPass,
    map: &BedLightMap,
    uniform_buffer: &wgpu::Buffer,
    environment_fields: &EnvironmentFields,
    occluder_fields: &OccluderFields,
    baked_surface_pass: &BakedSurfacePass,
    boat_shadows: &crate::BoatShadowMaps,
    wave_tiles: &WaveTiles,
) -> BedLightInput {
    let [wave_tile_texture, wave_tile_sampler, wave_tile_uniforms] = wave_tiles.scene_entries();
    let [
        _,
        boat_shadow_frame,
        boat_sun_coverage,
        boat_sun_coverage_sampler,
        ..,
    ] = boat_shadows.scene_entries();
    pass.input(
        device,
        map,
        &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&environment_fields.view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&occluder_fields.view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(&occluder_fields.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(
                    &baked_surface_pass.textures().height_view,
                ),
            },
            boat_shadow_frame,
            wave_tile_texture,
            wave_tile_sampler,
            wave_tile_uniforms,
            boat_sun_coverage,
            boat_sun_coverage_sampler,
        ],
    )
}

/// Bake textures whose allocation is not yet known to have succeeded; the
/// scene keeps reading the current ones until it has.
struct PendingBakedSurface {
    textures: BakedSurfaceTextures,
    out_of_memory: Rc<Cell<Option<bool>>>,
}

/// Below this, an allocation failure is not a shortage of memory.
const MINIMUM_BAKE_MEMORY_BYTES: u64 = 1 << 20;

/// The memory to retry a bake with after `memory_bytes` ran out, if any.
fn halved_bake_memory(memory_bytes: u64) -> Option<u64> {
    Some(memory_bytes / 2).filter(|&halved| halved >= MINIMUM_BAKE_MEMORY_BYTES)
}

#[derive(Default)]
struct FrameTiming {
    clock: FrameClock,
    frame_ms: Vec<f64>,
}

fn scene_pipelines(
    device: &wgpu::Device,
    scene_layout: &wgpu::BindGroupLayout,
) -> (wgpu::RenderPipeline, wgpu::RenderPipeline) {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Scene shader"),
        source: wgpu::ShaderSource::Wgsl(crate::surf_trial_shader(crate::night_trial_shader(
            SCENE_SHADER,
        ))),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Scene pipeline layout"),
        bind_group_layouts: &[Some(scene_layout)],
        immediate_size: 0,
    });
    let scene_pipeline = |vertex, topology, entry_point, targets: &[_]| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(entry_point),
            layout: Some(&pipeline_layout),
            vertex,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(entry_point),
                targets,
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &[("VISION_INTERMEDIATE", 1.0)],
                    ..Default::default()
                },
            }),
            primitive: wgpu::PrimitiveState {
                topology,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    };
    let pipeline = scene_pipeline(
        wgpu::VertexState {
            module: &shader,
            entry_point: Some("vertex_scene"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        wgpu::PrimitiveTopology::TriangleStrip,
        "fragment_vision",
        &[
            Some(crate::VISION_COLOR_FORMAT.into()),
            Some(SURFACE_HEIGHT_FORMAT.into()),
            Some(crate::VISION_LUMINANCE_FORMAT.into()),
        ],
    );
    let illumination_pipeline = scene_pipeline(
        wgpu::VertexState {
            module: &shader,
            entry_point: Some("vertex"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: mem::size_of::<SceneVertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x3, 2 => Float32],
            })],
            compilation_options: Default::default(),
        },
        wgpu::PrimitiveTopology::TriangleList,
        "fragment_illumination",
        &AdaptingField::illumination_targets(),
    );
    (pipeline, illumination_pipeline)
}

impl Renderer {
    async fn new(
        canvas: HtmlCanvasElement,
        graphics: GraphicsSettings,
        bake_memory_bytes: u64,
    ) -> Result<Self, JsValue> {
        let picture_scale = graphics.picture_scale(device_pixel_ratio());
        let render_scale = picture_scale.render_scale;
        let OpenCanvas {
            page_gpu_session,
            device,
            queue,
            surface,
            config,
            terminal_error,
        } = open_canvas(&canvas, picture_scale.pixel_ratio, true).await?;
        let (width, height) = (config.width, config.height);

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Scene uniforms layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let empty_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Empty bind group layout"),
                entries: &[],
            });
        let unfilterable_texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        };
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Scene layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                unfilterable_texture_entry(4),
                unfilterable_texture_entry(5),
                unfilterable_texture_entry(6),
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                TerrainDepth::SCENE_LAYOUT_ENTRY,
                crate::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[0],
                crate::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[1],
                crate::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[2],
                crate::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[3],
                crate::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[4],
                crate::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[5],
                crate::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[6],
                crate::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[7],
                crate::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[8],
                crate::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[9],
                crate::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[10],
                WaveTiles::SCENE_LAYOUT_ENTRIES[0],
                WaveTiles::SCENE_LAYOUT_ENTRIES[1],
                WaveTiles::SCENE_LAYOUT_ENTRIES[2],
                BedLightMap::SCENE_LAYOUT_ENTRIES[0],
                BedLightMap::SCENE_LAYOUT_ENTRIES[1],
                BedLightMap::SCENE_LAYOUT_ENTRIES[2],
            ],
        });
        // Before any shader, because the answer waits for everything sent earlier.
        let mut memory_bytes = bake_memory_bytes;
        let baked_surface_textures = loop {
            let error_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let textures = BakedSurfaceTextures::new(
                &device,
                baked_surface_sizes(finest_scene_size(width, height, graphics), memory_bytes),
            );
            if error_scope.pop().await.is_none() {
                break textures;
            }
            textures.destroy();
            // The page looks for "not enough memory" to explain the failure.
            memory_bytes = halved_bake_memory(memory_bytes)
                .ok_or_else(|| JsValue::from_str("not enough memory for the stored ground"))?;
        };
        let (pipeline, illumination_pipeline) = scene_pipelines(&device, &scene_layout);
        let terrain_quad_vertices = [
            [-1.0, -1.0],
            [1.0, -1.0],
            [1.0, 1.0],
            [-1.0, -1.0],
            [1.0, 1.0],
            [-1.0, 1.0],
        ]
        .map(|position| SceneVertex {
            position,
            color: [0.0; 3],
            is_terrain: 1.0,
        });
        let terrain_quad = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Terrain quad"),
            size: mem::size_of_val(&terrain_quad_vertices) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(
            &terrain_quad,
            0,
            bytemuck::cast_slice(&terrain_quad_vertices),
        );
        let surface_height = (
            (1, 1),
            surface_height_texture(&device, (1, 1)).create_view(&Default::default()),
        );
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Scene uniforms"),
            size: mem::size_of::<SceneUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Scene uniforms bind group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });
        let open_water = OpenWaterTexture::new(&device);
        let environment_fields = EnvironmentFields::new(&device, &uniform_buffer, &open_water.view);
        let occluder_fields = OccluderFields::new(
            &device,
            &uniform_buffer,
            &environment_fields,
            &empty_bind_group_layout,
        );
        let terrain_cache_pass = TerrainCachePass::new(&device, &bind_group_layout);
        let baked_surface_pass = BakedSurfacePass::new(
            &device,
            baked_surface_textures,
            BAKED_SURFACE_SHADER,
            &[],
            &empty_bind_group_layout,
        );
        let baked_surface_input = baked_surface_pass.input_bind_group(
            &device,
            &uniform_buffer,
            &terrain_cache_pass.noise_view,
            &open_water.view,
        );
        let adapting_field =
            AdaptingField::new(&device, &bind_group_layout, crate::VISION_COLOR_FORMAT);
        let terrain_depth =
            TerrainDepth::new(&device, scene_render_size(width, height, render_scale));
        let terrain_depth_input =
            terrain_depth.input_bind_group(&device, &uniform_buffer, Some(&occluder_fields.view));
        let wave_tiles = WaveTiles::new(&device, &bind_group_layout);
        let bed_light = BedLightPass::new(&device, &[]);
        let bed_light_map = BedLightMap::new(
            &device,
            &bed_light,
            scene_render_size(width, height, render_scale),
            graphics.quality.detail().caustics,
        );
        let vision = crate::VisionPass::new(&device, config.format);
        // Pictures decode on this thread, so they come after what the browser can
        // build meanwhile, whose commands it may keep until this thread is idle.
        next_task().await;
        let boat_sprites =
            BoatSprites::new(&device, &queue, &scene_layout, crate::VISION_COLOR_FORMAT)
                .map_err(js_error)?;
        let bed_light_input = bed_light_input(
            &device,
            &bed_light,
            &bed_light_map,
            &uniform_buffer,
            &environment_fields,
            &occluder_fields,
            &baked_surface_pass,
            &boat_sprites.shadows,
            &wave_tiles,
        );
        let scene_bind_group = scene_bind_group(
            &device,
            &scene_layout,
            &uniform_buffer,
            &environment_fields,
            &occluder_fields,
            &terrain_cache_pass,
            &baked_surface_pass,
            &adapting_field,
            &terrain_depth,
            &bed_light_map,
            &boat_sprites.shadows,
            &wave_tiles,
        );
        let empty_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Empty bind group"),
            layout: &empty_bind_group_layout,
            entries: &[],
        });
        let vision_state = vision.state_bind_group(&device, &uniform_buffer, &adapting_field.view);
        let clouds = crate::CloudLayerPass::new(&device, &bind_group_layout, &scene_layout, false);
        pipelines_built().await?;

        Ok(Self {
            _page_gpu_session: page_gpu_session,
            canvas,
            device,
            queue,
            frame_queue: FrameQueue::default(),
            surface,
            config,
            configured: false,
            pipeline,
            illumination_pipeline,
            clouds,
            boat_sprites,
            adapting_field,
            terrain_quad,
            surface_height,
            uniform_buffer,
            bind_group,
            scene_layout,
            scene_bind_group,
            empty_bind_group,
            environment_fields,
            occluder_fields,
            wave_tiles,
            terrain_depth,
            terrain_depth_input,
            bed_light,
            bed_light_map,
            bed_light_input,
            terrain_cache_pass,
            terrain_cache: TerrainCache::default(),
            baked_surface: BakedSurface::new(baked_surface_pass.textures().sizes()),
            baked_surface_resize: BakedSurfaceResize::default(),
            bake_memory_bytes: Some(memory_bytes),
            pending_baked_surface: None,
            baked_surface_pass,
            baked_surface_input,
            open_water,
            vision,
            vision_state,
            vision_targets: None,
            terminal_error,
            cloud_motion: ViewCloudMotion::default(),
            cloth: ClothPresentation::default(),
            cloth_match_seed: None,
            field_grid_history: FieldGridHistory::default(),
            adaptation_clock: AdaptationClock::default(),
            vision_noise_phase: 0.0,
            lightning_clock: Default::default(),
            lightning_storms: Default::default(),
            frame_pacer: FramePacer::default(),
            seconds_since_drawn: 0.0,
            render_scale,
            resolution: graphics
                .adapts_resolution()
                .then(|| ResolutionController::new(render_scale)),
            graphics,
            frame_timing: Arc::default(),
            presented_frames: 0,
        })
    }

    /// Leave to draw on this display refresh, if a frame is due and the
    /// graphics card has room for one. Call it once every refresh.
    fn begin_frame(&mut self, elapsed_seconds: f64) -> Option<FramePermit> {
        self.seconds_since_drawn += elapsed_seconds.max(0.0);
        self.frame_pacer
            .frame_due(elapsed_seconds, self.graphics.frame_rate_cap)
            .then(|| self.frame_queue.try_acquire())
            .flatten()
    }

    #[allow(clippy::too_many_arguments)]
    fn render(
        &mut self,
        frame_permit: FramePermit,
        scenes: &[BoatScene],
        match_seed: Option<u64>,
        world_geometry: WorldGeometry,
        render_clock: Option<(u64, f32)>,
        camera_m: Vector,
        view_height_m: f32,
    ) -> Result<(), JsValue> {
        if self.terminal_error.load(Ordering::Acquire) {
            return Err(JsValue::from_str("WebGPU device was lost"));
        }
        let elapsed_seconds = mem::take(&mut self.seconds_since_drawn);
        let valid_world = match_seed.is_some() && render_clock.is_some();
        let scenes = if valid_world { scenes } else { &[] };
        if self.cloth_match_seed != match_seed {
            self.cloth = ClothPresentation::default();
            self.cloth_match_seed = match_seed;
        }
        let cloth = self.cloth.advance(scenes, elapsed_seconds);
        self.follow_baked_surface_size(elapsed_seconds);
        let canonical_camera_m = world_geometry
            .wrap_position_m(camera_m.as_dvec2().into())
            .map(|v| v as f32);
        let (tick, tick_fraction) = render_clock.unwrap_or_default();
        let world_time_seconds = (tick as f64 + f64::from(tick_fraction)) / TICKS_PER_SECOND as f64;
        let match_seed = match_seed.unwrap_or(0);
        let view_cloud_state = sample_view_cloud_state(
            world_geometry,
            match_seed,
            tick,
            tick_fraction,
            canonical_camera_m.into(),
        );
        if render_clock.is_some() {
            self.cloud_motion.advance(
                elapsed_seconds,
                view_cloud_state.low_wind_velocity_m_s,
                view_cloud_state.upper_wind_velocity_m_s,
            );
        }
        if valid_world {
            self.adaptation_clock.advance(elapsed_seconds);
        }
        self.vision_noise_phase =
            (self.vision_noise_phase + elapsed_seconds.max(0.0) * 8.0) % 4096.0;
        let picture_scale = self.graphics.picture_scale(device_pixel_ratio());
        if self.graphics.resolution == Resolution::Automatic {
            let light = game::celestial_lighting(world_celestial_conditions(
                world_geometry,
                world_time_seconds,
                canonical_camera_m.into(),
            ));
            let mut scales = picture_scale.render_scales;
            if crate::eye_misses_finer_than_half_scale(light.ambient_intensity, self.config.height)
            {
                scales = scales.map(|scale| scale.min(0.5));
            }
            if let (Some(resolution), Some(frame_rate)) =
                (&mut self.resolution, self.graphics.frame_rate_cap)
            {
                for frame_ms in self.frame_timing.lock().unwrap().frame_ms.drain(..) {
                    self.render_scale =
                        resolution.record_frame(frame_ms, 1000.0 / frame_rate, scales);
                }
            } else {
                self.render_scale = scales[1];
            }
        } else {
            self.render_scale = picture_scale.render_scale;
        }
        // Resizing clears the canvas, so it waits for a frame that draws.
        self.resize();
        let frame = match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(frame) => frame,
            CurrentSurfaceTexture::Timeout | CurrentSurfaceTexture::Occluded => return Ok(()),
            CurrentSurfaceTexture::Suboptimal(frame) => {
                drop(frame);
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            CurrentSurfaceTexture::Outdated | CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            CurrentSurfaceTexture::Validation => {
                // The next `BrowserGame::frame` returns to the last picture or reports it.
                web_sys::console::error_1(&"WebGPU rejected the current surface texture".into());
                self.terminal_error.store(true, Ordering::Release);
                return Ok(());
            }
        };
        self.frame_pacer
            .frame_rendered(self.graphics.frame_rate_cap);
        let [lightning_from, lightning_to] = self.lightning_clock.advance(world_time_seconds);
        let lightning_sources = crate::lightning_sources(
            &mut self.lightning_storms,
            world_geometry,
            match_seed,
            lightning_from,
            lightning_to,
            canonical_camera_m.map(f64::from),
        );
        let view_width_m = view_width_m(self.aspect_ratio(), view_height_m);
        let camera = DroneCamera::production(
            world_geometry,
            Vector::from(canonical_camera_m),
            view_height_m,
        );
        let celestial =
            world_celestial_conditions(world_geometry, world_time_seconds, Vector::ZERO);
        let orbit = celestial_orbit(celestial);
        let scalar_time = scalar_field_time_coordinates_interpolated(tick, tick_fraction);
        let vector_time =
            vector_field_time_coordinates_interpolated(world_geometry, tick, tick_fraction);
        let cloud_time = view_cloud_state.cloud_time_coordinates;
        // Compromise: the shaders take the clouds' displacement as f32, whose
        // steps coarsen as it grows over a long uninterrupted session.
        let view_cloud_motion_m = [
            self.cloud_motion.low_offset_m[0] as f32,
            self.cloud_motion.low_offset_m[1] as f32,
            self.cloud_motion.upper_offset_m[0] as f32,
            self.cloud_motion.upper_offset_m[1] as f32,
        ];
        let sea = crate::view_sea(
            world_geometry,
            match_seed,
            tick,
            tick_fraction,
            canonical_camera_m,
        );
        let field_grids = field_grids(
            world_geometry,
            world_time_seconds,
            canonical_camera_m,
            [view_width_m, view_height_m],
            view_cloud_motion_m,
            sea.forcing.surface_wind_velocity_m_s.length(),
            FieldGridTuning::PRODUCTION,
            &mut self.field_grid_history,
        );
        let (occluder_field_grid_m, occluder_field_texels) = field_grids.occluder_uniforms();
        let (wave_grid_m, wave_grid_texels) = field_grids.wave_uniforms();
        let open_water = crate::open_water_grid(
            world_geometry,
            match_seed,
            canonical_camera_m,
            [view_width_m, view_height_m],
        );
        self.open_water.show(&self.queue, open_water);
        let terrain_cache_frame = self.terrain_cache.frame(
            world_geometry,
            match_seed,
            canonical_camera_m,
            [view_width_m, view_height_m],
        );
        let hdr = self.config.format == wgpu::TextureFormat::Rgba16Float;
        let output_peak = if hdr && canvas_has_hdr_output(&self.canvas) {
            4.0
        } else {
            1.0
        };
        let output_size = (self.config.width, self.config.height);
        let scene_size = scene_render_size(output_size.0, output_size.1, self.render_scale);
        let mut resized = self.terrain_depth.resize(&self.device, scene_size);
        let caustics = self.graphics.quality.detail().caustics;
        if (
            self.bed_light_map.scene_size(),
            self.bed_light_map.caustics(),
        ) != (scene_size, caustics)
        {
            self.bed_light_map.destroy();
            self.bed_light_map =
                BedLightMap::new(&self.device, &self.bed_light, scene_size, caustics);
            resized = true;
        }
        if resized {
            self.rebuild_scene_bind_group();
        }
        let upscaled = scene_size != output_size && valid_world;
        let pixel_footprint_m = visual_pixel_footprint_m(
            view_height_m,
            if upscaled {
                scene_size.1
            } else {
                output_size.1
            },
        );
        self.baked_surface.bake_kelp(caustics.draws_kelp());
        self.baked_surface
            .bake_season(seasonal_phase_factors(celestial.season_phase)[3]);
        let baked_surface_frame = self.baked_surface.frame(
            world_geometry,
            match_seed,
            canonical_camera_m,
            [view_width_m, view_height_m],
            pixel_footprint_m,
        );
        let waves = ocean_wave_uniforms(
            world_geometry,
            match_seed,
            tick,
            tick_fraction,
            canonical_camera_m,
        );
        let wave_tiles = wave_tile_uniforms(
            world_geometry,
            match_seed,
            tick,
            tick_fraction,
            canonical_camera_m,
            [view_width_m, view_height_m],
            pixel_footprint_m,
            view_cloud_state.low_wind_velocity_m_s.into(),
            self.graphics.quality.wave_tile_layers(),
            &sea,
        );
        self.wave_tiles.write(&self.queue, &wave_tiles);
        self.queue.write_buffer(
            &self.uniform_buffer,
            0,
            bytemuck::bytes_of(&SceneUniforms {
                camera_and_view_m: [
                    canonical_camera_m[0],
                    canonical_camera_m[1],
                    view_width_m,
                    view_height_m,
                ],
                drone_camera: camera.scene_uniform_row(),
                scalar_field_noise_times: [
                    scalar_time.air_temperature,
                    scalar_time.upper_air_temperature,
                    scalar_time.water_vapor,
                ]
                .map(noise_time_uniform),
                match_seed: [match_seed as u32, (match_seed >> 32) as u32],
                world_size_m: [
                    world_geometry.width_m() as f32,
                    world_geometry.height_m() as f32,
                ],
                inverse_world_size_m: [
                    (world_geometry.width_m() as f32).recip(),
                    (world_geometry.height_m() as f32).recip(),
                ],
                css_view_height_px: self.canvas.client_height() as f32,
                fog_reflectance: crate::fog_reflectance(
                    world_geometry,
                    match_seed,
                    canonical_camera_m,
                    world_time_seconds,
                ),
                world_phases_and_pixel_footprint_m: [
                    celestial.day_phase,
                    celestial.season_phase,
                    celestial.lunar_longitude_phase,
                    pixel_footprint_m,
                ],
                pressure_noise_times: vector_time.pressure.map(noise_time_uniform),
                ocean_current_noise_time: noise_time_uniform(vector_time.ocean_current),
                seasonal_phase_factors: seasonal_phase_factors(celestial.season_phase),
                celestial_orbit_angles: [
                    orbit.solar_declination_rad as f32,
                    orbit.solar_right_ascension_rad as f32,
                    orbit.lunar_declination_rad as f32,
                    orbit.lunar_right_ascension_rad as f32,
                ],
                celestial_orbit_light: [
                    orbit.illuminated_fraction as f32,
                    orbit.lunar_penumbra_fraction,
                    orbit.lunar_umbra_fraction,
                    0.0,
                ],
                view_cloud_motion_m,
                cloud_noise_times: cloud_noise_time_uniforms(cloud_time),
                // WebGPU exposes HDR capability but no numeric display headroom.
                exposure_and_output: [
                    self.adaptation_clock.seconds(),
                    output_peak,
                    f32::from(hdr),
                    self.vision_noise_phase as f32,
                ],
                lightning_sources,
                environment_field_grid_m: field_grids.environment.uniforms,
                environment_field_texels: field_grids.environment.texel_uniforms(),
                cloud_weather_grid_m: field_grids.cloud_weather.uniforms,
                cloud_weather_texels: field_grids.cloud_weather.texel_uniforms(),
                cloud_shadow_grids: field_grids.cloud_shadow_grids,
                occluder_field_grid_m,
                occluder_field_texels,
                wave_grid_m,
                wave_grid_texels,
                open_water_grid_m: open_water.rows_m(canonical_camera_m.map(f64::from)),
                terrain_cache_grid_m: terrain_cache_frame.grid_m,
                terrain_cache_texels: terrain_cache_frame.texels,
                terrain_cache_level: terrain_cache_frame.level,
                baked_surface_grid_m: baked_surface_frame.grid_m,
                baked_surface_texels: baked_surface_frame.texels,
                baked_surface_level: baked_surface_frame.level,
                baked_surface_other_grid_m: baked_surface_frame.other_grid_m,
                baked_surface_other_texels: baked_surface_frame.other_texels,
                ocean_swell_clock: waves.swell_clock,
                ocean_swell_knots: waves.swell_knots,
                ocean_wave_band_rotations: waves.band_rotations,
                ocean_wave_table: waves.table,
            }),
        );

        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Frame encoder"),
            });
        self.terrain_cache_pass.encode(
            &self.queue,
            &mut encoder,
            &self.bind_group,
            &terrain_cache_frame,
            None,
        );
        self.terrain_cache.commit();
        self.baked_surface_pass.encode(
            &self.queue,
            &mut encoder,
            &self.baked_surface_input,
            &self.empty_bind_group,
            &baked_surface_frame,
            None,
        );
        self.baked_surface.commit();
        self.environment_fields.encode(
            &mut encoder,
            &self.bind_group,
            &field_grids,
            (&self.wave_tiles, &wave_tiles),
        );
        if valid_world {
            self.clouds.prepare(
                &self.queue,
                &mut encoder,
                &self.bind_group,
                world_geometry,
                match_seed,
                canonical_camera_m,
                [view_width_m, view_height_m],
                world_time_seconds,
            );
        }
        self.occluder_fields.encode(
            &mut encoder,
            &self.empty_bind_group,
            self.clouds.shadows(),
            &field_grids,
        );
        if self.boat_sprites.prepare_shadows(
            &self.device,
            &self.queue,
            &mut encoder,
            scenes,
            &cloth,
            world_geometry,
            match_seed,
            camera_m,
            output_size,
            view_height_m,
            camera.height_m,
            pixel_footprint_m,
            world_time_seconds,
            true,
        ) {
            self.rebuild_scene_bind_group();
        }
        if valid_world {
            self.terrain_depth
                .encode(&mut encoder, &self.terrain_depth_input, &field_grids, None);
            self.bed_light.encode(
                &mut encoder,
                &self.bed_light_map,
                &self.bed_light_input,
                self.boat_sprites.shadows.coverage_used(),
            );
        }
        if valid_world {
            self.adapting_field.encode(
                &mut encoder,
                &self.bind_group,
                None,
                |pass| {
                    pass.set_pipeline(&self.illumination_pipeline);
                    pass.set_bind_group(0, &self.scene_bind_group, &[]);
                    pass.set_vertex_buffer(0, self.terrain_quad.slice(..));
                    pass.draw(0..6, 0..1);
                },
                |pass| self.draw_scene(pass, &field_grids, ScenePicture::AdaptingField),
            );
        }
        let scene_pass_size = if upscaled { scene_size } else { output_size };
        if let Some(targets) = self.vision_targets.take_if(|targets| {
            (targets.scene_size, targets.output_size) != (scene_pass_size, output_size)
        }) {
            targets.destroy();
        }
        if self.vision_targets.is_none() {
            self.vision_targets = Some(self.vision.targets(
                &self.device,
                scene_pass_size,
                output_size,
            ));
        }
        let vision = self.vision_targets.as_ref().unwrap();
        if self.surface_height.0 != scene_pass_size {
            self.surface_height.1.texture().destroy();
            self.surface_height = (
                scene_pass_size,
                surface_height_texture(&self.device, scene_pass_size)
                    .create_view(&Default::default()),
            );
        }
        let clear = wgpu::LoadOp::Clear(wgpu::Color {
            r: 0.025,
            g: 0.11,
            b: 0.15,
            a: 1.0,
        });
        self.encode_scene_pass(
            &mut encoder,
            &vision.color_view,
            &vision.luminance_view,
            clear,
            valid_world.then_some(&field_grids),
        );
        // Boats and birds draw at backing resolution into their own picture,
        // which the eye's pass lays over the scene, so a reduced scene scale
        // never loses them. Boats hide behind the scene's surface
        // height at its resolution, so their occlusion edge moves by up to a
        // scene texel and still follows the land drawn there.
        self.boat_sprites.encode(
            &self.device,
            &self.queue,
            &mut encoder,
            None,
            output_size,
            &self.scene_bind_group,
            &self.surface_height.1,
            scenes,
            &cloth,
            world_geometry,
            match_seed,
            camera_m,
            view_height_m,
            DroneCamera::PRODUCTION_HEIGHT_M,
            pixel_footprint_m,
            world_time_seconds,
        );
        if valid_world {
            self.clouds.encode(
                &self.device,
                &mut encoder,
                &self.scene_bind_group,
                &self.surface_height.1,
            );
            self.vision.encode(
                &mut encoder,
                &self.vision_state,
                vision,
                self.boat_sprites.picture(),
                self.clouds.picture(),
                &view,
                true,
                None,
            );
        } else {
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Loading view"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        self.queue.submit(Some(encoder.finish()));
        if valid_world {
            self.adaptation_clock.frame_rendered();
        }
        let frame_timing = self
            .resolution
            .is_some()
            .then(|| Arc::clone(&self.frame_timing));
        let submitted_ms = now_ms();
        self.queue.on_submitted_work_done(move || {
            if let Some(frame_timing) = frame_timing {
                let mut frame_timing = frame_timing.lock().unwrap();
                let frame_ms = frame_timing.clock.frame_ms(submitted_ms, now_ms());
                frame_timing.frame_ms.push(frame_ms);
            }
            drop(frame_permit);
        });
        self.queue.present(frame);
        self.presented_frames += 1;
        Ok(())
    }

    fn encode_scene_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        luminance: &wgpu::TextureView,
        load: wgpu::LoadOp<wgpu::Color>,
        field_grids: Option<&FieldGrids>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Scene pass"),
            color_attachments: &[
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                }),
                Some(wgpu::RenderPassColorAttachment {
                    view: &self.surface_height.1,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(SURFACE_HEIGHT_CLEAR),
                        store: wgpu::StoreOp::Store,
                    },
                }),
                Some(wgpu::RenderPassColorAttachment {
                    view: luminance,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                }),
            ],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some(field_grids) = field_grids {
            self.draw_scene(&mut pass, field_grids, ScenePicture::View);
        }
    }

    fn draw_scene(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        field_grids: &FieldGrids,
        picture: ScenePicture,
    ) {
        let [vertices, rows] = field_grids.scene_strips(picture);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.scene_bind_group, &[]);
        pass.draw(vertices, rows);
    }

    fn resize(&mut self) {
        let (width, height) = canvas_dimensions(
            &self.canvas,
            self.device.limits().max_texture_dimension_2d,
            self.graphics
                .picture_scale(device_pixel_ratio())
                .pixel_ratio,
        );
        if self.configured && self.config.width == width && self.config.height == height {
            return;
        }
        self.configured = true;
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
    }

    fn set_graphics(&mut self, graphics: GraphicsSettings) {
        self.graphics = graphics;
        self.frame_pacer = FramePacer::default();
        self.render_scale = graphics.picture_scale(device_pixel_ratio()).render_scale;
        self.resolution = graphics
            .adapts_resolution()
            .then(|| ResolutionController::new(self.render_scale));
        self.frame_timing.lock().unwrap().frame_ms.clear();
    }

    /// Reallocates the bake once the canvas size it needs has settled; until
    /// then the schedule reads the existing textures' coarser levels. An
    /// allocation out of memory halves the budget for the next one.
    fn follow_baked_surface_size(&mut self, elapsed_seconds: f64) {
        if let Some(pending) = &self.pending_baked_surface {
            let Some(out_of_memory) = pending.out_of_memory.get() else {
                return;
            };
            let pending = self.pending_baked_surface.take().unwrap();
            if out_of_memory {
                pending.textures.destroy();
                self.bake_memory_bytes = self.bake_memory_bytes.and_then(halved_bake_memory);
            } else {
                self.install_baked_surface(pending.textures);
            }
            return;
        }
        let Some(memory_bytes) = self.bake_memory_bytes else {
            return;
        };
        let wanted = baked_surface_sizes(
            finest_scene_size(self.config.width, self.config.height, self.graphics),
            memory_bytes,
        );
        let Some(sizes) = self.baked_surface_resize.follow(
            self.baked_surface_pass.textures().sizes(),
            wanted,
            elapsed_seconds,
        ) else {
            return;
        };
        let error_scope = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let textures = BakedSurfaceTextures::new(&self.device, sizes);
        let out_of_memory = Rc::new(Cell::new(None));
        let outcome = Rc::clone(&out_of_memory);
        let error = error_scope.pop();
        spawn_local(async move {
            outcome.set(Some(error.await.is_some()));
        });
        self.pending_baked_surface = Some(PendingBakedSurface {
            textures,
            out_of_memory,
        });
    }

    fn install_baked_surface(&mut self, textures: BakedSurfaceTextures) {
        let sizes = textures.sizes();
        self.baked_surface_pass
            .replace_textures(&self.device, textures);
        self.rebuild_scene_bind_group();
        self.baked_surface = BakedSurface::new(sizes);
    }

    fn rebuild_scene_bind_group(&mut self) {
        self.scene_bind_group = scene_bind_group(
            &self.device,
            &self.scene_layout,
            &self.uniform_buffer,
            &self.environment_fields,
            &self.occluder_fields,
            &self.terrain_cache_pass,
            &self.baked_surface_pass,
            &self.adapting_field,
            &self.terrain_depth,
            &self.bed_light_map,
            &self.boat_sprites.shadows,
            &self.wave_tiles,
        );
        self.bed_light_input = bed_light_input(
            &self.device,
            &self.bed_light,
            &self.bed_light_map,
            &self.uniform_buffer,
            &self.environment_fields,
            &self.occluder_fields,
            &self.baked_surface_pass,
            &self.boat_sprites.shadows,
            &self.wave_tiles,
        );
    }

    fn aspect_ratio(&self) -> f32 {
        self.canvas.client_width().max(1) as f32 / self.canvas.client_height().max(1) as f32
    }

    fn is_available(&self) -> bool {
        !self.terminal_error.load(Ordering::Acquire)
    }
}

#[path = "simple_web.rs"]
mod simple;

/// What a `PictureStyle` draws the game into the page's canvas with.
trait Picture {
    fn canvas(&self) -> &HtmlCanvasElement;
    fn is_available(&self) -> bool;
    fn begin_frame(&mut self, elapsed_seconds: f64) -> Option<FramePermit>;
    #[allow(clippy::too_many_arguments)]
    fn render(
        &mut self,
        frame_permit: FramePermit,
        scenes: &[BoatScene],
        match_seed: Option<u64>,
        world_geometry: WorldGeometry,
        render_clock: Option<(u64, f32)>,
        camera_m: Vector,
        view_height_m: f32,
    ) -> Result<(), JsValue>;
    fn presented_frames(&self) -> u64;
    fn graphics(&self) -> GraphicsSettings;
    fn set_graphics(&mut self, graphics: GraphicsSettings);
    /// The width and height in pixels that boats sail in now.
    fn drawn_resolution(&self) -> (u32, u32);
    /// `ResolutionController::best_quality_fits`.
    fn best_quality_fits(&self) -> bool;
    /// `ResolutionController::is_too_slow`.
    fn is_too_slow(&self) -> bool;
    /// Lets the time since the last frame pass without a trace in the picture.
    fn skip_time(&mut self);
    fn set_flotsam(&mut self, flotsam: Vec<crate::Flotsam>);
    /// The gulls about the last frame's view.
    fn gulls(&self) -> &[crate::birds::Gull] {
        &[]
    }
    fn stop(&mut self);
    /// Takes the canvas back with the next frame, after another picture drew in it.
    fn take_canvas_back(&mut self);

    fn aspect_ratio(&self) -> f32 {
        let canvas = self.canvas();
        canvas.client_width().max(1) as f32 / canvas.client_height().max(1) as f32
    }
}

impl Picture for Renderer {
    fn canvas(&self) -> &HtmlCanvasElement {
        &self.canvas
    }

    fn is_available(&self) -> bool {
        self.is_available()
    }

    fn begin_frame(&mut self, elapsed_seconds: f64) -> Option<FramePermit> {
        self.begin_frame(elapsed_seconds)
    }

    fn render(
        &mut self,
        frame_permit: FramePermit,
        scenes: &[BoatScene],
        match_seed: Option<u64>,
        world_geometry: WorldGeometry,
        render_clock: Option<(u64, f32)>,
        camera_m: Vector,
        view_height_m: f32,
    ) -> Result<(), JsValue> {
        self.render(
            frame_permit,
            scenes,
            match_seed,
            world_geometry,
            render_clock,
            camera_m,
            view_height_m,
        )
    }

    fn presented_frames(&self) -> u64 {
        self.presented_frames
    }

    fn graphics(&self) -> GraphicsSettings {
        self.graphics
    }

    fn set_graphics(&mut self, graphics: GraphicsSettings) {
        self.set_graphics(graphics);
    }

    fn drawn_resolution(&self) -> (u32, u32) {
        scene_render_size(self.config.width, self.config.height, self.render_scale)
    }

    fn best_quality_fits(&self) -> bool {
        self.resolution
            .as_ref()
            .is_some_and(ResolutionController::best_quality_fits)
    }

    fn is_too_slow(&self) -> bool {
        self.resolution
            .as_ref()
            .is_some_and(ResolutionController::is_too_slow)
    }

    fn skip_time(&mut self) {
        self.seconds_since_drawn = 0.0;
    }

    fn set_flotsam(&mut self, flotsam: Vec<crate::Flotsam>) {
        self.boat_sprites.flotsam = flotsam;
    }

    fn gulls(&self) -> &[crate::birds::Gull] {
        &self.boat_sprites.gulls.gulls
    }

    fn stop(&mut self) {
        self.terminal_error.store(true, Ordering::Release);
        self.device.destroy();
    }

    fn take_canvas_back(&mut self) {
        self.configured = false;
    }
}

type BuiltPicture = Result<Box<dyn Picture>, JsValue>;

/// What either picture is built from.
#[derive(Clone)]
struct PictureSource {
    canvas: HtmlCanvasElement,
    bake_memory_bytes: u64,
    night_trial: bool,
    bright_trial: bool,
    surf_trial: bool,
}

impl PictureSource {
    async fn build(self, graphics: GraphicsSettings) -> BuiltPicture {
        let picture: Box<dyn Picture> = if graphics.picture == PictureStyle::Simple {
            Box::new(simple::SimpleRenderer::new(self.canvas, graphics).await?)
        } else {
            if self.night_trial {
                crate::start_night_trial();
            }
            if self.bright_trial {
                crate::start_bright_trial();
            }
            if self.surf_trial {
                crate::start_surf_trial();
            }
            Box::new(Renderer::new(self.canvas, graphics, self.bake_memory_bytes).await?)
        };
        if !picture.is_available() {
            return Err(JsValue::from_str(
                "WebGPU became unavailable during startup",
            ));
        }
        Ok(picture)
    }
}

/// Works out for one slice the surf where the page will open, for the `surf`
/// trial, and tells whether more of it is left.
fn prepare_first_surf(
    (world_geometry, match_seed): (WorldGeometry, u64),
    snapshot: Option<&ServerMessage>,
) -> bool {
    const SLICE_MS: f64 = 30.0;
    let Some(&ServerMessage::Snapshot { tick, focus_m, .. }) = snapshot else {
        return true;
    };
    let slice_end_ms = now_ms() + SLICE_MS;
    crate::prepare_surf_trial(
        world_geometry,
        match_seed,
        tick as f64 / TICKS_PER_SECOND as f64,
        Vector::from(focus_m.map(|m| m as f32)),
        [2.0 * DEFAULT_VIEW_HEIGHT_M, DEFAULT_VIEW_HEIGHT_M],
        || now_ms() < slice_end_ms,
    )
}

/// Works out a frame's share of the surf about the place the camera is at or
/// flies to, for the `surf` trial.
fn continue_surf(
    (world_geometry, match_seed): (WorldGeometry, u64),
    (tick, tick_fraction): (u64, f32),
    camera_m: Vector,
    [aspect_ratio, view_height_m]: [f32; 2],
) {
    if !crate::surf_trial_on() {
        return;
    }
    let slice_end_ms = now_ms() + crate::surf_trial_slice_ms();
    crate::prepare_surf_trial(
        world_geometry,
        match_seed,
        (tick as f64 + f64::from(tick_fraction)) / TICKS_PER_SECOND as f64,
        camera_m,
        [view_width_m(aspect_ratio, view_height_m), view_height_m],
        || now_ms() < slice_end_ms,
    );
}

#[wasm_bindgen]
pub struct BrowserGame {
    client: Rc<RefCell<MultiplayerClient>>,
    /// The world as the lost connection left it, drawn until the next one that
    /// looks for the player's boat shows it.
    last_seen: Option<Rc<RefCell<MultiplayerClient>>>,
    pending_snapshot: Rc<RefCell<Option<ServerMessage>>>,
    connection_status: Rc<Cell<ConnectionStatus>>,
    transport: Rc<RefCell<Option<Session>>>,
    outbox: Rc<RefCell<Outbox>>,
    renderer: Box<dyn Picture>,
    picture_source: PictureSource,
    /// What the player wants, which `renderer` follows once it can draw it.
    graphics: GraphicsSettings,
    /// The picture that will replace `renderer`, once it is built.
    next_picture: Option<Rc<Cell<Option<BuiltPicture>>>>,
    /// The picture before `renderer`, for as long as `renderer` has yet to prove itself.
    last_picture: Option<Box<dyn Picture>>,
    picture_failed: bool,
    device: crate::Device,
    reference_view_height_m: f32,
    presented_view_height_m: f32,
    world_presented: bool,
    joining_seconds: Option<f64>,
    leaving: bool,
    camera_m: Option<Vector>,
    camera_boat_id: Option<String>,
    spawn_camera: Option<(Vector, f64)>,
    sound_sampler: crate::sound::SoundSampler,
    boat_key: String,
    last_heard_ms: f64,
    /// The newest snapshot's. One that waits for the graphics is news only once.
    heard_tick: Option<u64>,
    /// None until a frame has found the connection open, which it may have been for
    /// only a part of that frame's time.
    silent_seconds: Option<f64>,
    /// The salvage run played instead of the match.
    salvage: Option<SalvageRun>,
    /// The next run, which lives through the time before the player comes while
    /// the menu is open, and the luck of the player who waits for it.
    salvage_ahead: Option<game::salvage::Run>,
    salvage_wanted: Option<f64>,
    /// The latest run's place in `game::salvage::STARTS`.
    salvage_start: Option<usize>,
}

#[derive(Clone, Copy, PartialEq)]
enum ConnectionStatus {
    Connecting,
    Open,
    Unreachable,
    Incompatible,
    Full,
    Restarting,
    Rejected,
    Lost,
}

impl From<protocol::ProtocolError> for ConnectionStatus {
    fn from(error: protocol::ProtocolError) -> Self {
        match error {
            protocol::ProtocolError::UnsupportedVersion(_) => Self::Incompatible,
            _ => Self::Lost,
        }
    }
}

impl From<CloseReason> for ConnectionStatus {
    fn from(reason: CloseReason) -> Self {
        match reason {
            CloseReason::MatchFull => Self::Full,
            CloseReason::Restarting => Self::Restarting,
            CloseReason::InvalidMessage => Self::Rejected,
        }
    }
}

#[wasm_bindgen]
impl BrowserGame {
    /// `simple_only` leaves only the simple picture, and `slow_phone` makes it the one
    /// for players who chose none.
    #[allow(clippy::too_many_arguments)]
    pub async fn create(
        canvas: HtmlCanvasElement,
        saved_graphics: Option<String>,
        boat_key: String,
        simple_only: bool,
        slow_phone: bool,
        night_trial: bool,
        bright_trial: bool,
        surf_trial: bool,
    ) -> Result<BrowserGame, JsValue> {
        console_error_panic_hook::set_once();
        let window =
            web_sys::window().ok_or_else(|| JsValue::from_str("browser window is unavailable"))?;
        let touch_screen = window
            .match_media("(pointer: coarse)")?
            .is_some_and(|query| query.matches());
        let device = if simple_only {
            crate::Device::CompatibleOnly
        } else if touch_screen && slow_phone {
            crate::Device::SlowTouch
        } else if touch_screen {
            crate::Device::Touch
        } else {
            crate::Device::Computer
        };
        let search = window.location().search()?;
        let graphics = GraphicsSettings::from_sources(
            saved_graphics.as_deref().unwrap_or_default(),
            &search,
            device,
        );
        let navigator = js_sys::Reflect::get(&window, &JsValue::from_str("navigator"))?;
        let device_memory_gb =
            js_sys::Reflect::get(&navigator, &JsValue::from_str("deviceMemory"))?.as_f64();
        let client = Rc::new(RefCell::new(MultiplayerClient::new()));
        let pending_snapshot = Rc::new(RefCell::new(None));
        let connection_status = Rc::new(Cell::new(ConnectionStatus::Connecting));
        let transport = Rc::new(RefCell::new(None));
        let outbox = Rc::default();

        connect_webtransport(
            &boat_key,
            Rc::clone(&client),
            Rc::clone(&pending_snapshot),
            Rc::clone(&connection_status),
            Rc::clone(&transport),
            Rc::clone(&outbox),
        )?;
        build_pipelines_asynchronously(touch_screen);
        // The page's thread is mostly idle while the browser builds pipelines.
        let prepare_surf = async {
            let mut surf_left = surf_trial && graphics.picture == PictureStyle::Realistic;
            while surf_left {
                let world = {
                    let client = client.borrow();
                    client.world_geometry().zip(client.match_seed())
                };
                if let Some(world) = world {
                    surf_left = prepare_first_surf(world, pending_snapshot.borrow().as_ref());
                }
                next_task().await;
            }
            std::future::pending::<()>().await;
        };
        let picture_source = PictureSource {
            canvas,
            bake_memory_bytes: crate::baked_surface_memory_bytes(touch_screen, device_memory_gb),
            night_trial,
            bright_trial,
            surf_trial,
        };
        let build_renderer = async {
            let built = picture_source.clone().build(graphics).await;
            match built {
                Err(error) if graphics.picture == PictureStyle::Realistic => {
                    web_sys::console::error_1(&error);
                    let simple = GraphicsSettings {
                        picture: PictureStyle::Simple,
                        ..graphics
                    };
                    picture_source.clone().build(simple).await
                }
                built => built,
            }
        };
        let renderer = match select(pin!(build_renderer), pin!(prepare_surf)).await {
            Either::Left((renderer, _)) => renderer,
            Either::Right(_) => unreachable!("preparing the surf never ends"),
        }
        .inspect_err(|_| {
            // A session that opens after this closes itself.
            connection_status.set(ConnectionStatus::Lost);
            if let Some(session) = transport.borrow_mut().take() {
                session.close(0, "Client shutdown");
            }
        })?;
        let started = renderer.graphics();

        Ok(Self {
            client,
            last_seen: None,
            pending_snapshot,
            connection_status,
            transport,
            outbox,
            renderer,
            picture_source,
            graphics: started,
            next_picture: None,
            last_picture: None,
            picture_failed: started.picture != graphics.picture,
            device,
            reference_view_height_m: DEFAULT_VIEW_HEIGHT_M,
            presented_view_height_m: DEFAULT_VIEW_HEIGHT_M,
            world_presented: false,
            joining_seconds: None,
            leaving: false,
            camera_m: None,
            camera_boat_id: None,
            spawn_camera: None,
            sound_sampler: crate::sound::SoundSampler::default(),
            boat_key,
            last_heard_ms: 0.0,
            heard_tick: None,
            silent_seconds: None,
            salvage: None,
            salvage_ahead: None,
            salvage_wanted: None,
            salvage_start: None,
        })
    }

    /// Runs the next salvage run ahead for a slice of a frame, and tells whether
    /// it is ready for the player.
    fn run_salvage_ahead(&mut self) -> bool {
        /// Leaves the loading page about 25 frames a second.
        const WANTED_SLICE_MS: f64 = 30.0;
        /// Behind the menu.
        const SPARE_SLICE_MS: f64 = 3.0;
        let Some(run) = &mut self.salvage_ahead else {
            return false;
        };
        let slice_ms = if self.salvage_wanted.is_some() {
            WANTED_SLICE_MS
        } else {
            SPARE_SLICE_MS
        };
        let slice_end_ms = now_ms() + slice_ms;
        while !run.run_ahead() {
            if now_ms() >= slice_end_ms {
                return false;
            }
        }
        true
    }

    /// Chooses the next salvage run, which then runs ahead while there is time.
    /// `luck` goes from 0 up to 1 and decides which it is.
    pub fn prepare_salvage(&mut self, luck: f64) {
        if self.salvage_ahead.is_none() {
            let start = game::salvage::next_start(self.salvage_start, luck);
            self.salvage_start = Some(start);
            self.salvage_ahead = Some(game::salvage::Run::new(game::salvage::STARTS[start]));
        }
    }

    pub fn finish_salvage(&mut self) {
        if let Some(salvage) = &mut self.salvage {
            salvage.finish();
        }
    }

    /// The page was awake for `awake_seconds` of the `elapsed_seconds` since the
    /// last frame.
    pub fn frame(
        &mut self,
        elapsed_seconds: f64,
        awake_seconds: f64,
        salvage_waits: bool,
    ) -> Result<(), JsValue> {
        if !self.renderer.is_available() && !self.return_to_last_picture() {
            return Err(JsValue::from_str("WebGPU renderer is unavailable"));
        }
        self.follow_graphics();
        let nobody_sails = match &self.salvage {
            Some(salvage) => salvage.run().over(),
            None => self.shown_client().borrow().player_id().is_none(),
        };
        if let Some(luck) = self.salvage_wanted {
            if !self.run_salvage_ahead() {
                return Ok(());
            }
            self.salvage_wanted = None;
            self.salvage = self
                .salvage_ahead
                .take()
                .map(|run| SalvageRun::new(run, luck.to_bits()));
            // Its clock and its rams have nothing to do with those heard before.
            self.sound_sampler = crate::sound::SoundSampler::default();
        } else if nobody_sails {
            self.run_salvage_ahead();
        }
        if self.salvage.is_some() {
            return self.salvage_frame(elapsed_seconds, salvage_waits);
        }
        if self.connection_status.get() == ConnectionStatus::Open {
            let waiting_tick = match *self.pending_snapshot.borrow() {
                Some(ServerMessage::Snapshot { tick, .. }) => Some(tick),
                _ => None,
            };
            let silent_seconds = if waiting_tick.is_some() && waiting_tick != self.heard_tick {
                self.heard_tick = waiting_tick;
                self.last_heard_ms = js_sys::Date::now();
                0.0
            } else {
                self.silent_seconds
                    .map_or(0.0, |silent_seconds| silent_seconds + awake_seconds)
            };
            self.silent_seconds = Some(silent_seconds);
            if silent_seconds > MAXIMUM_SILENCE_SECONDS {
                self.shutdown();
                return Ok(());
            }
        }
        let frame_permit = self.renderer.begin_frame(elapsed_seconds);
        // Before the snapshot, which may hold ticks of the frame that has just passed:
        // the client replays none that it hasn't counted yet.
        let inputs = self.client.borrow_mut().take_inputs(elapsed_seconds);
        {
            let mut client = self.client.borrow_mut();
            // Replaying the prediction from a snapshot is worth its cost only
            // for a frame that draws; the replay then covers the inputs sent
            // meanwhile. Without a boat there is nothing to replay, and the
            // clock runs from the snapshot's arrival.
            if client.is_ready()
                && (frame_permit.is_some() || client.player_id().is_none())
                && let Some(snapshot) = self.pending_snapshot.borrow_mut().take()
            {
                client.accept(snapshot);
                self.last_seen = None;
            }
        }
        if let Some(last_seen) = &self.last_seen {
            last_seen.borrow_mut().take_inputs(elapsed_seconds);
        }
        let shown_client = Rc::clone(self.shown_client());
        let client = shown_client.borrow();
        let boat_id = client.player_id().map(str::to_owned);
        if boat_id != self.camera_boat_id {
            if boat_id.is_some() {
                self.spawn_camera = self.camera_m.map(|start| (start, 0.0));
                self.joining_seconds = None;
            } else {
                self.leaving = false;
                self.spawn_camera = None;
            }
            self.camera_boat_id = boat_id;
        }
        // The server ignores a join when someone else took the last place.
        if let Some(seconds) = &mut self.joining_seconds {
            *seconds += elapsed_seconds.max(0.0);
            if client.turned_away() || *seconds > 3.0 {
                self.joining_seconds = None;
            }
        }
        let target_m = client.camera_m().unwrap_or(Vector::ZERO);
        let world = client.world_geometry().unwrap_or_default();
        let aspect = self.renderer.aspect_ratio();
        let view_height_m = gameplay_view_height_m(aspect, self.reference_view_height_m);
        let (camera_m, height_m) = if let Some((start_m, elapsed)) = &mut self.spawn_camera {
            *elapsed += elapsed_seconds.max(0.0);
            crate::camera::spawn_camera_view(
                world,
                *start_m,
                target_m,
                view_height_m,
                aspect,
                (*elapsed / 2.0) as f32,
            )
        } else {
            (target_m, view_height_m)
        };
        if self.spawn_camera.is_some_and(|(_, elapsed)| elapsed >= 2.0) {
            self.spawn_camera = None;
        }
        // Before the first snapshot there is no place yet that the camera could
        // fly from to a returned boat.
        if client.tick().is_some() {
            self.camera_m = Some(camera_m);
        }
        self.presented_view_height_m = height_m;
        drop(client);
        let viewport = self.client.borrow_mut().update_viewport();
        if let Some(viewport) = viewport {
            let viewport = encode_client_message(&viewport).map_err(js_error)?;
            self.outbox.borrow_mut().viewport = Some(viewport);
            send_waiting(&self.outbox);
        }
        self.send_inputs(inputs)?;
        let Some(frame_permit) = frame_permit else {
            return Ok(());
        };
        let client = shown_client.borrow();
        // Without a world the last picture stays, as while reconnecting.
        if client.tick().is_none() {
            return Ok(());
        }
        if let (Some(match_seed), Some(clock)) = (client.match_seed(), client.render_clock()) {
            continue_surf(
                (world, match_seed),
                clock,
                target_m,
                [aspect, view_height_m],
            );
            let world = (world, match_seed);
            if let Some((start_m, elapsed)) = self.spawn_camera {
                let progress = (elapsed / 2.0) as f32;
                let flight = (start_m, target_m, progress);
                crate::work_ahead_of_flight(world, flight, view_height_m, aspect);
            } else if client.player_id().is_none() {
                crate::work_ahead_of_take_off(world, camera_m, view_height_m, aspect);
            } else {
                crate::work_ahead_of_boat(world, camera_m, view_height_m, aspect);
            }
        }
        let before = self.renderer.presented_frames();
        self.renderer.render(
            frame_permit,
            &client.scenes_at(camera_m),
            client.match_seed(),
            client.world_geometry().unwrap_or_default(),
            client.render_clock(),
            camera_m,
            height_m,
        )?;
        if self.renderer.presented_frames() > before {
            self.world_presented = true;
        }
        Ok(())
    }

    fn salvage_frame(&mut self, elapsed_seconds: f64, waits: bool) -> Result<(), JsValue> {
        let frame_permit = self.renderer.begin_frame(elapsed_seconds);
        // A waiting run is drawn as before, for a page that changes size or
        // settings, but no time passes in it.
        let elapsed_seconds = if waits {
            self.renderer.skip_time();
            0.0
        } else {
            elapsed_seconds
        };
        let Some(salvage) = &mut self.salvage else {
            return Ok(());
        };
        salvage.advance(elapsed_seconds);
        let camera_m = salvage.camera_m();
        self.camera_m = Some(camera_m);
        self.presented_view_height_m =
            gameplay_view_height_m(self.renderer.aspect_ratio(), self.reference_view_height_m);
        let Some(frame_permit) = frame_permit else {
            return Ok(());
        };
        continue_surf(
            (salvage.run().world(), game::salvage::MATCH_SEED),
            salvage.render_clock(),
            camera_m,
            [self.renderer.aspect_ratio(), self.presented_view_height_m],
        );
        crate::work_ahead_of_boat(
            (salvage.run().world(), game::salvage::MATCH_SEED),
            camera_m,
            self.presented_view_height_m,
            self.renderer.aspect_ratio(),
        );
        let before = self.renderer.presented_frames();
        self.renderer.set_flotsam(salvage.flotsam());
        self.renderer.render(
            frame_permit,
            &salvage.scenes_at(camera_m),
            Some(game::salvage::MATCH_SEED),
            salvage.run().world(),
            Some(salvage.render_clock()),
            camera_m,
            self.presented_view_height_m,
        )?;
        self.world_presented |= self.renderer.presented_frames() > before;
        Ok(())
    }

    /// Leaves the match for the salvage run that was prepared. `luck` goes from 0
    /// up to 1 and decides who comes there from now on.
    pub fn start_salvage(&mut self, luck: f64, view_height_m: f32) {
        if self.salvage.is_none() {
            self.shutdown();
        }
        self.reference_view_height_m = view_height_m;
        self.prepare_salvage(luck);
        self.salvage_wanted = Some(luck);
    }

    /// Whether the player rows and throws cargo out.
    pub fn set_salvage_actions(&mut self, oars: bool, throw: bool) {
        if let Some(salvage) = &mut self.salvage {
            salvage.set_actions(oars, throw);
        }
    }

    /// What the cargo aboard is worth and the coins earned, the shares of what the
    /// boat can carry that cargo and water take, whether the hold is full and the
    /// boat lost, as 1 or 0, the rowers' breath, how far east and north of the boat
    /// the trader lies and how high the view is, in metres, and whether the boat is
    /// aground, leaks faster than the crew bails and takes on water, and whether the
    /// crew is too busy to bail, as 1 or 0.
    pub fn salvage_state(&self) -> Option<Vec<f64>> {
        let run = self.salvage.as_ref()?.run();
        let player = run.player()?;
        let boat = &run.boats()[player];
        let trader_m = run.offset_m(
            run.motion(player).position_m,
            run.motion(run.trader()?).position_m,
        );
        Some(vec![
            boat.hold.iter().map(|piece| f64::from(piece.coins())).sum(),
            f64::from(run.coins()),
            boat.cargo_kg() / game::salvage::BUOYANCY_KG,
            boat.water_kg / game::salvage::BUOYANCY_KG,
            f64::from(u8::from(boat.full())),
            f64::from(u8::from(run.lost())),
            boat.breath(),
            trader_m.x,
            trader_m.y,
            f64::from(self.presented_view_height_m),
            f64::from(u8::from(run.aground())),
            f64::from(u8::from(boat.leaks_badly())),
            f64::from(u8::from(boat.taking_water(run.tick()))),
            f64::from(u8::from(boat.unattended(run.tick()))),
            f64::from(u8::from(run.pushes_off())),
            f64::from(u8::from(run.pushes_ashore())),
            f64::from(u8::from(run.too_heavy())),
            f64::from(u8::from(boat.just_mended(run.tick()))),
            f64::from(u8::from(boat.damage > 0.0)),
        ])
    }

    fn send_message(&self, message: &protocol::ClientMessage) -> Result<(), JsValue> {
        let message = encode_client_message(message).map_err(js_error)?;
        self.outbox.borrow_mut().messages.push_back(message);
        send_waiting(&self.outbox);
        Ok(())
    }

    fn send_inputs(&self, inputs: Vec<protocol::ClientMessage>) -> Result<(), JsValue> {
        for input in inputs {
            let waiting = &mut self.outbox.borrow_mut().inputs;
            if waiting.len() == MAXIMUM_PENDING_INPUTS {
                waiting.pop_front();
            }
            waiting.push_back(encode_client_message(&input).map_err(js_error)?);
        }
        send_waiting(&self.outbox);
        Ok(())
    }

    /// Stops steering at once, for a page that is about to draw no frames.
    pub fn release_controls(&mut self) -> Result<(), JsValue> {
        let inputs = self.client.borrow_mut().release_controls();
        self.send_inputs(inputs)
    }

    /// `salvage_waits` as for `frame`: birds that hang still are silent.
    pub fn sound_scene(
        &mut self,
        now_seconds: f64,
        playback_epoch: u32,
        salvage_waits: bool,
    ) -> Vec<f32> {
        let shown_client = Rc::clone(self.shown_client());
        let sampler = &mut self.sound_sampler;
        let mut scene = if let Some(salvage) = &self.salvage {
            salvage.sound_scene(sampler, now_seconds, playback_epoch)
        } else {
            let spectator_m = self.camera_m.unwrap_or(Vector::ZERO);
            shown_client
                .borrow()
                .sound_scene(sampler, spectator_m, now_seconds, playback_epoch)
        };
        if !scene.is_empty() && !salvage_waits {
            // From the view's centre: the listener's place except while the
            // camera flies to a new boat.
            for gull in self.renderer.gulls() {
                scene.extend([gull.position_m.x, gull.position_m.y, gull.height_m]);
            }
        }
        scene
    }

    /// Hands the settings to the picture. Another style has programs of its own, so
    /// the old picture goes on until it is built.
    fn follow_graphics(&mut self) {
        /// The browser reports errors some frames late.
        const PROOF_FRAMES: u64 = 30;
        if self.last_picture.is_some() {
            if self.renderer.presented_frames() < PROOF_FRAMES {
                return;
            }
            self.last_picture = None;
        }
        let wanted = self.graphics.picture;
        let fits = |picture: &dyn Picture| picture.graphics().picture == wanted;
        if let Some(next) = &self.next_picture {
            let Some(built) = next.take() else {
                return;
            };
            self.next_picture = None;
            match built {
                Ok(mut picture) if fits(&*picture) => {
                    picture.set_graphics(self.graphics);
                    self.last_picture = Some(mem::replace(&mut self.renderer, picture));
                }
                // The player has changed their mind.
                Ok(_) => {}
                Err(error) => {
                    web_sys::console::error_1(&error);
                    self.picture_failed = !fits(&*self.renderer);
                    self.graphics.picture = self.renderer.graphics().picture;
                    self.renderer.set_graphics(self.graphics);
                }
            }
        } else if !fits(&*self.renderer) {
            let next = Rc::new(Cell::new(None));
            self.next_picture = Some(Rc::clone(&next));
            let picture = self.picture_source.clone().build(self.graphics);
            spawn_local(async move { next.set(Some(picture.await)) });
        }
    }

    /// Returns to the picture before a new one that failed, and tells whether it is
    /// still there.
    fn return_to_last_picture(&mut self) -> bool {
        let last = self.last_picture.take();
        let Some(mut last) = last.filter(|picture| picture.is_available()) else {
            return false;
        };
        self.picture_failed = true;
        self.graphics.picture = last.graphics().picture;
        last.set_graphics(self.graphics);
        last.take_canvas_back();
        self.renderer = last;
        true
    }

    /// `building` until the picture the player chose has drawn for a moment, and
    /// `failed` if it could not, until the next choice.
    pub fn picture_change(&self) -> String {
        if self.last_picture.is_some() || self.renderer.graphics().picture != self.graphics.picture
        {
            "building".to_owned()
        } else if self.picture_failed {
            "failed".to_owned()
        } else {
            String::new()
        }
    }

    pub fn graphics_settings(&self) -> String {
        let graphics = self.graphics;
        format!(
            "picture={}&quality={}&resolution={}&fps={}",
            graphics.picture.name(),
            graphics.quality.name(),
            graphics.resolution.name(),
            graphics.frame_rate_cap.unwrap_or(0.0),
        )
    }

    /// The width and height in pixels the scene is drawn with now.
    pub fn drawn_resolution(&self) -> Vec<u32> {
        let (width, height) = self.renderer.drawn_resolution();
        vec![width, height]
    }

    pub fn set_graphics_settings(&mut self, saved: &str, overrides: &str) {
        self.graphics = GraphicsSettings::from_sources(saved, overrides, self.device);
        self.picture_failed = false;
        if self.renderer.graphics().picture == self.graphics.picture {
            self.renderer.set_graphics(self.graphics);
        }
    }

    /// Whether this phone has shown that it is too slow for the realistic picture
    /// even at the lowest quality.
    pub fn phone_is_too_slow(&self) -> bool {
        self.device == crate::Device::Touch
            && self.graphics.quality == crate::GraphicsQuality::Low
            && self.renderer.is_too_slow()
    }

    /// Starts players who chose no preset at the best one from now on, if this
    /// computer has shown room for it, and returns whether it did.
    pub fn raise_default_quality(&mut self, saved: &str, overrides: &str) -> bool {
        let raised = self.device == crate::Device::Computer && self.renderer.best_quality_fits();
        if raised {
            self.device = crate::Device::FastComputer;
            self.set_graphics_settings(saved, overrides);
        }
        raised
    }

    fn shutdown(&mut self) {
        self.connection_status.set(ConnectionStatus::Lost);
        disconnect_and_clear_pending_snapshot(
            &mut self.client.borrow_mut(),
            &mut self.pending_snapshot.borrow_mut(),
        );
        if let Some(session) = self.transport.borrow_mut().take() {
            session.close(0, "Client shutdown");
        }
    }

    pub fn dispose(&mut self) {
        self.shutdown();
        self.renderer.stop();
    }

    pub fn reconnect(&mut self) -> Result<(), JsValue> {
        self.salvage = None;
        self.salvage_wanted = None;
        self.renderer.set_flotsam(Vec::new());
        self.reference_view_height_m = DEFAULT_VIEW_HEIGHT_M;
        self.last_seen = None;
        self.world_presented = false;
        self.camera_m = None;
        self.camera_boat_id = None;
        self.spawn_camera = None;
        self.connect()
    }

    /// Connects again for the player's boat, over the world as it was last seen.
    pub fn seek_boat(&mut self) -> Result<(), JsValue> {
        self.last_seen
            .get_or_insert_with(|| Rc::clone(&self.client));
        self.connect()
    }

    /// The next connection asks for the boat under `key` instead.
    pub fn forget_boat(&mut self, key: String) {
        self.boat_key = key;
    }

    fn connect(&mut self) -> Result<(), JsValue> {
        self.shutdown();
        self.client = Rc::new(RefCell::new(MultiplayerClient::new()));
        self.pending_snapshot = Rc::new(RefCell::new(None));
        self.connection_status = Rc::new(Cell::new(ConnectionStatus::Connecting));
        self.transport = Rc::new(RefCell::new(None));
        self.outbox = Rc::default();
        self.heard_tick = None;
        self.silent_seconds = None;
        self.joining_seconds = None;
        self.leaving = false;
        connect_webtransport(
            &self.boat_key,
            Rc::clone(&self.client),
            Rc::clone(&self.pending_snapshot),
            Rc::clone(&self.connection_status),
            Rc::clone(&self.transport),
            Rc::clone(&self.outbox),
        )
    }

    fn shown_client(&self) -> &Rc<RefCell<MultiplayerClient>> {
        self.last_seen.as_ref().unwrap_or(&self.client)
    }

    pub fn players(&self) -> js_sys::Array {
        let client = self.shown_client().borrow();
        client
            .players()
            .iter()
            .map(|player| {
                let row = js_sys::Array::new();
                row.push(&JsValue::from_str(&player.id));
                row.push(&JsValue::from_str(&player.nickname));
                JsValue::from(row)
            })
            .collect()
    }

    pub fn controlled_boat_id(&self) -> Option<String> {
        self.client.borrow().player_id().map(str::to_owned)
    }

    pub fn spectate(&mut self, target: Option<String>) {
        self.client.borrow_mut().select_spectator(target);
    }

    pub fn session_state(&self) -> String {
        if self.salvage_wanted.is_some() {
            return "loading".into();
        }
        if let Some(salvage) = &self.salvage {
            let over = salvage.run().over();
            return if over { "salvaged" } else { "salvaging" }.into();
        }
        match self.connection_status.get() {
            ConnectionStatus::Connecting => "connecting",
            ConnectionStatus::Unreachable => "unreachable",
            ConnectionStatus::Incompatible => "incompatible",
            ConnectionStatus::Full => "full",
            ConnectionStatus::Restarting => "restarting",
            ConnectionStatus::Rejected => "rejected",
            ConnectionStatus::Lost => "lost",
            ConnectionStatus::Open if !self.world_presented || self.last_seen.is_some() => {
                "loading"
            }
            ConnectionStatus::Open if self.joining_seconds.is_some() => "joining",
            ConnectionStatus::Open if self.leaving => "leaving",
            ConnectionStatus::Open => match self.client.borrow().health() {
                Some(health) if health > 0.0 => "playing",
                Some(_) => "dead",
                None if self.client.borrow().boat_free => "ready",
                None => "crowded",
            },
        }
        .into()
    }

    pub fn join(&mut self, nickname: String) -> Result<(), JsValue> {
        if !matches!(self.session_state().as_str(), "ready" | "dead") {
            return Ok(());
        }
        self.joining_seconds = Some(0.0);
        self.client.borrow_mut().set_motion_intent(0.0, 0.0);
        let input_sequence = self.client.borrow().next_input_sequence;
        self.send_message(&protocol::ClientMessage::Join {
            nickname,
            input_sequence,
        })
    }

    pub fn supports_leaving_boat(&self) -> bool {
        self.client.borrow().supports_leaving_boat
    }

    pub fn leave_boat(&mut self) -> Result<(), JsValue> {
        if !self.supports_leaving_boat() || self.session_state() != "playing" {
            return Ok(());
        }
        let Some(boat_id) = self.controlled_boat_id() else {
            return Ok(());
        };
        self.leaving = true;
        self.client.borrow_mut().set_motion_intent(0.0, 0.0);
        self.send_message(&protocol::ClientMessage::LeaveBoat { boat_id })
    }

    /// When the last snapshot arrived, by the clock that also runs while the
    /// device sleeps.
    pub fn last_heard_ms(&self) -> f64 {
        self.last_heard_ms
    }

    pub fn presented_frames(&self) -> f64 {
        self.renderer.presented_frames() as f64
    }

    pub fn zoom(&mut self, wheel_delta_y: f32) {
        self.reference_view_height_m =
            zoom_view_height_m(self.reference_view_height_m, wheel_delta_y);
    }

    pub fn reset_zoom(&mut self) {
        self.reference_view_height_m = DEFAULT_VIEW_HEIGHT_M;
    }

    pub fn scale_bar_width_px(&self) -> f32 {
        scale_bar(
            self.presented_view_height_m,
            self.renderer.canvas().client_height() as f32,
        )
        .width_px
    }

    pub fn scale_bar_label(&self) -> String {
        scale_bar(
            self.presented_view_height_m,
            self.renderer.canvas().client_height() as f32,
        )
        .label
    }

    pub fn set_player_input(
        &mut self,
        keyboard_forward: f32,
        keyboard_turn: f32,
        world_x: f32,
        world_y: f32,
    ) {
        if let Some(salvage) = &mut self.salvage {
            salvage.set_player_input(keyboard_forward, keyboard_turn, world_x, world_y);
        }
        self.client.borrow_mut().set_player_input(
            keyboard_forward,
            keyboard_turn,
            world_x,
            world_y,
        );
    }

    pub fn rudder_angle_rad(&self) -> f64 {
        match &self.salvage {
            Some(salvage) => salvage.rudder_angle_rad(),
            None => self
                .shown_client()
                .borrow()
                .rudder_angle_rad()
                .unwrap_or(0.0),
        }
    }
}

fn connect_webtransport(
    boat_key: &str,
    protocol_client: Rc<RefCell<MultiplayerClient>>,
    pending_snapshot: Rc<RefCell<Option<ServerMessage>>>,
    connection_status: Rc<Cell<ConnectionStatus>>,
    transport: Rc<RefCell<Option<Session>>>,
    outbox: Rc<RefCell<Outbox>>,
) -> Result<(), JsValue> {
    let url = format!("{}{}{boat_key}", server_url()?, protocol::BOAT_KEY_QUERY);
    let url = Url::parse(&url).map_err(js_error)?;
    let certificate_hash = configured_certificate_hash()?;

    spawn_local(async move {
        let opened = open_transport(url.as_str(), certificate_hash, MAXIMUM_WAITING_DATAGRAMS);
        let session = match opened.await {
            Ok(opened) => Session::new(opened, url),
            Err(error) => {
                if connection_status.get() == ConnectionStatus::Connecting {
                    protocol_client.borrow_mut().disconnect();
                    log_transport_error(&format!("{error:?}"));
                    connection_status.set(ConnectionStatus::Unreachable);
                }
                return;
            }
        };
        if connection_status.get() != ConnectionStatus::Connecting {
            session.close(0, "Client shutdown");
            return;
        }
        transport.replace(Some(session.clone()));
        connection_status.set(ConnectionStatus::Open);
        if has_datagrams() {
            receive_datagrams(
                session.clone(),
                Rc::clone(&protocol_client),
                Rc::clone(&pending_snapshot),
                Rc::clone(&connection_status),
                Rc::clone(&transport),
            );
        }
        receive_streams(
            session.clone(),
            Rc::clone(&protocol_client),
            Rc::clone(&pending_snapshot),
            Rc::clone(&connection_status),
            Rc::clone(&transport),
        );
        watch_connection_close(
            session.clone(),
            Rc::clone(&protocol_client),
            Rc::clone(&connection_status),
            Rc::clone(&pending_snapshot),
            Rc::clone(&transport),
        );
        match Sender::open(session.clone()).await {
            Ok(sender) => {
                outbox.borrow_mut().sender = Some(sender);
                send_waiting(&outbox);
            }
            // The browser can refuse a stream while snapshots go on, and then
            // nobody could join or steer.
            Err(_) => fail_protocol(
                &session,
                &protocol_client,
                &pending_snapshot,
                &connection_status,
                &transport,
                ConnectionStatus::Lost,
            ),
        }
    });
    Ok(())
}

fn receive_datagrams(
    session: Session,
    protocol_client: Rc<RefCell<MultiplayerClient>>,
    pending_snapshot: Rc<RefCell<Option<ServerMessage>>>,
    connection_status: Rc<Cell<ConnectionStatus>>,
    transport: Rc<RefCell<Option<Session>>>,
) {
    spawn_local(async move {
        let mut parts = SnapshotParts::default();
        while let Ok(datagram) = session.recv_datagram().await {
            let Some(message) = parts.accept(&datagram) else {
                continue;
            };
            if let Err(failure) = accept_server_message(
                &message,
                &protocol_client,
                &pending_snapshot,
                &connection_status,
            ) {
                fail_protocol(
                    &session,
                    &protocol_client,
                    &pending_snapshot,
                    &connection_status,
                    &transport,
                    failure,
                );
                break;
            }
        }
    });
}

fn receive_streams(
    session: Session,
    protocol_client: Rc<RefCell<MultiplayerClient>>,
    pending_snapshot: Rc<RefCell<Option<ServerMessage>>>,
    connection_status: Rc<Cell<ConnectionStatus>>,
    transport: Rc<RefCell<Option<Session>>>,
) {
    spawn_local(async move {
        while let Ok(stream) = session.accept_uni().await {
            let session = session.clone();
            let protocol_client = Rc::clone(&protocol_client);
            let pending_snapshot = Rc::clone(&pending_snapshot);
            let connection_status = Rc::clone(&connection_status);
            let transport = Rc::clone(&transport);
            spawn_local(async move {
                let read = read_stream(stream, |message| {
                    accept_server_message(
                        message,
                        &protocol_client,
                        &pending_snapshot,
                        &connection_status,
                    )
                });
                if let Err(failure) = read.await {
                    fail_protocol(
                        &session,
                        &protocol_client,
                        &pending_snapshot,
                        &connection_status,
                        &transport,
                        failure,
                    );
                }
            });
        }
    });
}

async fn read_stream(
    mut stream: RecvStream,
    accept: impl Fn(&[u8]) -> Result<(), ConnectionStatus>,
) -> Result<(), ConnectionStatus> {
    let mut received = Vec::new();
    while let Ok(Some(chunk)) = stream.read(MAX_SERVER_MESSAGE_BYTES).await {
        received.extend_from_slice(&chunk);
        while let Some(message) = take_stream_message(&mut received, MAX_SERVER_MESSAGE_BYTES)? {
            accept(&message)?;
        }
    }
    Ok(())
}

fn accept_server_message(
    bytes: &[u8],
    protocol_client: &RefCell<MultiplayerClient>,
    pending_snapshot: &RefCell<Option<ServerMessage>>,
    connection_status: &Cell<ConnectionStatus>,
) -> Result<(), ConnectionStatus> {
    if connection_status.get() != ConnectionStatus::Open {
        return Ok(());
    }
    let (message, supports_leaving_boat) = decode_server_message_with_leave_support(bytes)?;
    match message {
        ServerMessage::Welcome { .. } => {
            let mut client = protocol_client.borrow_mut();
            if !client.is_ready() {
                client.supports_leaving_boat = supports_leaving_boat;
            }
            client.accept(message);
        }
        mut message @ ServerMessage::Snapshot { .. } => {
            // Names must survive coalescing even when a newer motion datagram wins.
            if let ServerMessage::Snapshot { tick, players, .. } = &mut message
                && let Some(players) = players.take()
            {
                protocol_client.borrow_mut().accept_roster(*tick, players);
            }
            queue_latest_snapshot(&mut pending_snapshot.borrow_mut(), message);
        }
        ServerMessage::Places { .. } => protocol_client.borrow_mut().accept(message),
        ServerMessage::Closing(reason) => return Err(reason.into()),
    }
    Ok(())
}

fn fail_protocol(
    session: &Session,
    protocol_client: &RefCell<MultiplayerClient>,
    pending_snapshot: &RefCell<Option<ServerMessage>>,
    connection_status: &Cell<ConnectionStatus>,
    transport: &RefCell<Option<Session>>,
    failure: ConnectionStatus,
) {
    if connection_status.get() != ConnectionStatus::Open {
        return;
    }
    disconnect_and_clear_pending_snapshot(
        &mut protocol_client.borrow_mut(),
        &mut pending_snapshot.borrow_mut(),
    );
    connection_status.set(failure);
    transport.borrow_mut().take();
    session.close(1, "");
}

fn watch_connection_close(
    session: Session,
    protocol_client: Rc<RefCell<MultiplayerClient>>,
    connection_status: Rc<Cell<ConnectionStatus>>,
    pending_snapshot: Rc<RefCell<Option<ServerMessage>>>,
    transport: Rc<RefCell<Option<Session>>>,
) {
    spawn_local(async move {
        let error = session.closed().await;
        transport.borrow_mut().take();
        disconnect_and_clear_pending_snapshot(
            &mut protocol_client.borrow_mut(),
            &mut pending_snapshot.borrow_mut(),
        );
        log_transport_error(&error.to_string());
        if connection_status.get() == ConnectionStatus::Open {
            connection_status.set(ConnectionStatus::Lost);
        }
    });
}

/// What the page has yet to send.
#[derive(Default)]
struct Outbox {
    /// Joining and leaving, which must arrive.
    messages: VecDeque<Vec<u8>>,
    /// What to watch, of which only the newest matters.
    viewport: Option<Vec<u8>>,
    inputs: VecDeque<Vec<u8>>,
    /// Absent until the connection is open and while it is sending.
    sender: Option<Sender>,
}

struct Sender {
    /// Carries the input where the browser has datagrams.
    datagrams: Option<Session>,
    streams: VecDeque<SendStream>,
}

impl Sender {
    async fn open(session: Session) -> Result<Self, web_transport_wasm::Error> {
        let datagrams = has_datagrams();
        let mut streams = VecDeque::new();
        for _ in 0..if datagrams { 1 } else { LANES } {
            streams.push_back(session.open_uni().await?);
        }
        let mut sender = Self {
            datagrams: datagrams.then_some(session),
            streams,
        };
        if !datagrams {
            let message = encode_client_message(&protocol::ClientMessage::NoDatagrams)
                .expect("the message is valid");
            sender.send_in_stream(&message).await?;
        }
        Ok(sender)
    }

    async fn send_in_stream(&mut self, message: &[u8]) -> Result<(), web_transport_wasm::Error> {
        self.streams.rotate_left(1);
        self.streams[0].write(&stream_message(message)).await
    }

    async fn send_input(&mut self, input: Vec<u8>) -> Result<(), web_transport_wasm::Error> {
        match &self.datagrams {
            Some(session) => session.send_datagram(Bytes::from(input)).await,
            None => self.send_in_stream(&input).await,
        }
    }
}

/// Sends what is waiting. This fails only when the connection has ended, which
/// `watch_connection_close` notices.
fn send_waiting(outbox: &Rc<RefCell<Outbox>>) {
    let Some(mut sender) = outbox.borrow_mut().sender.take() else {
        return;
    };
    let outbox = Rc::clone(outbox);
    spawn_local(async move {
        loop {
            let message = {
                let mut outbox = outbox.borrow_mut();
                outbox
                    .messages
                    .pop_front()
                    .or_else(|| outbox.viewport.take())
            };
            let sent = if let Some(message) = message {
                sender.send_in_stream(&message).await
            } else {
                let input = outbox.borrow_mut().inputs.pop_front();
                let Some(input) = input else {
                    break;
                };
                sender.send_input(input).await
            };
            if sent.is_err() {
                return;
            }
        }
        outbox.borrow_mut().sender = Some(sender);
    });
}

fn configured_certificate_hash() -> Result<Option<Vec<u8>>, JsValue> {
    let search = web_sys::window()
        .ok_or_else(|| JsValue::from_str("browser window is unavailable"))?
        .location()
        .search()?;
    let Some(value) = search
        .trim_start_matches('?')
        .split('&')
        .filter_map(|parameter| parameter.split_once('='))
        .find_map(|(key, value)| (key == "webtransportCertificateHash").then_some(value))
    else {
        return Ok(None);
    };
    let bytes = value
        .split(':')
        .map(|byte| {
            u8::from_str_radix(byte, 16)
                .map_err(|_| JsValue::from_str("invalid WebTransport certificate hash"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if bytes.len() != 32 {
        return Err(JsValue::from_str(
            "WebTransport certificate hash must contain 32 bytes",
        ));
    }
    Ok(Some(bytes))
}

fn server_url() -> Result<String, JsValue> {
    let location = web_sys::window()
        .ok_or_else(|| JsValue::from_str("browser window is unavailable"))?
        .location();
    webtransport_server_url(
        &location.hostname()?,
        &location.search()?,
        option_env!("WEBTRANSPORT_HOST"),
        option_env!("WEBTRANSPORT_PORT"),
    )
    .map_err(|error| JsValue::from_str(&error))
}

fn device_pixel_ratio() -> f64 {
    web_sys::window().map_or(1.0, |window| window.device_pixel_ratio())
}

/// The largest scene automatic resolution can ask for. The kept surface is
/// sized for it, so a change of resolution never reallocates it.
fn finest_scene_size(width: u32, height: u32, graphics: GraphicsSettings) -> (u32, u32) {
    let [_, finest] = graphics.picture_scale(device_pixel_ratio()).render_scales;
    scene_render_size(width, height, finest)
}

fn canvas_dimensions(
    canvas: &HtmlCanvasElement,
    maximum_dimension: u32,
    pixel_ratio: f64,
) -> (u32, u32) {
    bounded_canvas_dimensions(
        canvas.client_width(),
        canvas.client_height(),
        pixel_ratio,
        maximum_dimension,
    )
}

fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map_or(0.0, |performance| performance.now())
}

fn js_error(error: impl ToString) -> JsValue {
    JsValue::from_str(&error.to_string())
}
