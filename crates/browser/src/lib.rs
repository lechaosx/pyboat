#[cfg(feature = "playground")]
mod playground_boat;
#[cfg(all(feature = "playground", target_arch = "wasm32"))]
mod playground_boat_web;
#[cfg(feature = "playground")]
pub use playground_boat::PlaygroundBoat;
#[cfg(feature = "playground")]
mod places;
#[cfg(feature = "playground")]
pub use places::{
    NAMED_PLACES, PLACE_QUANTITIES, PlaceConditions, PlaceView, describe_place, find_place,
};
use std::collections::HashMap;

mod baked_surface;
mod boat_asset;
mod boat_texture;
mod camera;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod cargo_mesh;
mod cloth;
pub use boat_asset::{
    BOAT_IMAGES, BoatSpriteVertex, DrawnBoatPose, HULL_IMAGE, MAST_FITTING_RADIUS_M, RIG_IMAGE,
    boat_mesh, boat_mesh_with_cloth, drawn_boat_pose, hull_sprite_mesh, rope_curve, sail_mesh,
    sail_mesh_with_cloth, tilted_by_deck, windsock_mesh, windsock_mesh_with_cloth,
};
pub use boat_texture::{SpriteMip, sprite_mip_chain};
pub use camera::DroneCamera;
pub use cloth::{ClothMotion, ClothPose, ClothPresentation};
mod exposure;
mod field_grids;
#[cfg(any(target_arch = "wasm32", test))]
mod frame_queue;
mod graphics;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod open_water;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use open_water::{
    OPEN_WATER_LAYOUT_ENTRY, OPEN_WATER_TEXTURE_SIZE, OpenWaterTexture, open_water_entry,
    open_water_grid,
};
#[cfg(target_arch = "wasm32")]
use open_water::{work_ahead_of_boat, work_ahead_of_flight, work_ahead_of_take_off};
mod salvage;
pub use salvage::{Flotsam, SalvageRun};
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod scud;
#[cfg(feature = "playground")]
pub use scud::ScudField;
mod storm;
pub use storm::{LightningEvent, StormField, lightning_sources};
#[cfg(any(target_arch = "wasm32", test))]
mod sound;
mod terrain_cache;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod trader_mesh;
pub use baked_surface::{
    BAKED_SURFACE_COLOR_LAYERS, BAKED_SURFACE_LEVELS, BakedSurface, BakedSurfaceFrame,
    BakedSurfaceResize, BakedSurfaceSizes, baked_surface_sizes,
};
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use baked_surface::{BakedSurfacePass, BakedSurfaceTextures};
pub use exposure::{
    ADAPTED_BRIGHTNESS_EXPONENT, AdaptationClock, SETTLED_ADAPTATION_SECONDS, exposure_target,
    eye_misses_finer_than_half_scale,
};
pub use field_grids::{
    ENVIRONMENT_FIELD_LAYERS, ENVIRONMENT_FIELD_TEXTURE_TEXELS, FieldGrid, FieldGridHistory,
    FieldGridTuning, FieldGrids, LANDFORM_HORIZON_LAYER, OCCLUDER_FIELD_LAYERS,
    OCCLUDER_FIELD_TEXELS, OCCLUDER_FIELD_TEXTURE_LAYERS, ScenePicture, WAVE_GRID_LAYER,
    clear_sky_diffuse_fraction, field_grids, moon_clear_sky_share,
};
pub use graphics::{
    Caustics, Device, FrameClock, FramePacer, GraphicsDetail, GraphicsQuality, GraphicsSettings,
    MINIMUM_RENDER_SCALE, PictureScale, PictureStyle, Resolution, ResolutionController,
    baked_surface_memory_bytes, scene_render_size,
};
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use terrain_cache::TerrainCachePass;
pub use terrain_cache::{TerrainCache, TerrainCacheFrame};

use game::{
    CloudFieldTimeCoordinates, NoiseTime, OCEAN_WAVE_BAND_COUNT, OCEAN_WAVE_DIRECTIONS,
    OceanWaveForcing, OceanWaveMode, SeaComponents, WorldEnvironment,
    cloud_field_time_coordinates_interpolated, dinghy_parameters, procedural_match_environment,
    procedural_world_environment, procedural_world_environment_interpolated, sailor_targets,
    salvage::Goods,
};
use protocol::{BoatSnapshot, ClientMessage, ServerMessage};
use rapier2d_f64::glamx::Vec2 as Vector;
use rapier2d_f64::prelude::{Rotation as PhysicsRotation, Vector as PhysicsVector};
use simulation::{
    BoatMotion, BoatParameters, Environment, HullParameters, MotionIntent, SharedSimulation,
    TICKS_PER_SECOND, WorldGeometry, apparent_flow, hull_outline_m,
};

#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod adapting_field;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod bed_light;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod bird_sprites;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod birds;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod boat_shadows;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod boat_sprites;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod bright_trial;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod cloud_layer;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod fish;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod fish_pass;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod fog;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use fog::fog_reflectance;
#[cfg(any(target_arch = "wasm32", feature = "playground", test))]
mod lantern;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod lantern_maps;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod night_trial;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod surf_trial;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use adapting_field::{ADAPTING_FIELD_TEXELS, AdaptingField, ILLUMINATION_TEXELS};
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use bed_light::{BedLightInput, BedLightMap, BedLightPass};
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use boat_shadows::{BoatShadowMaps, BoatShadowUniforms, boat_shadow_uniforms};
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use boat_sprites::{
    BoatSprites, SURFACE_HEIGHT_CLEAR, SURFACE_HEIGHT_FORMAT, boat_picture_layout,
    surface_height_texture,
};
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use bright_trial::start_bright_trial;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use cloud_layer::{CloudLayerPass, cloud_shadow_layout, cloud_shadows};
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use night_trial::{night_trial_shader, start_night_trial};
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use surf_trial::{
    prepare_surf_trial, start_surf_trial, surf_trial_on, surf_trial_shader, surf_trial_slice_ms,
};
#[cfg(test)]
mod diagnostics;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod terrain_depth;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use terrain_depth::TerrainDepth;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod simple_trial;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use simple_trial::{SimpleTrialFrame, SimpleTrialPicture};
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod wave_tiles;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use wave_tiles::{WaveTileUniforms, WaveTiles, wave_tile_buffer_sizes, wave_tile_uniforms};
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod vision;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod wake;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
mod wake_field;
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use vision::{VISION_COLOR_FORMAT, VISION_LUMINANCE_FORMAT, VisionPass, VisionTargets};
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use wake::{WakeFieldFrame, WakeVertex, foam_shares};
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub use wake_field::WakeField;
pub const VISION_SHADER: &str = include_str!(concat!(env!("OUT_DIR"), "/vision.wgsl"));
#[cfg(target_arch = "wasm32")]
mod web;

pub const DEFAULT_VIEW_HEIGHT_M: f32 = 15.0;
/// How long a foundering wreck takes to go under, mast and all.
pub const FOUNDERING_SECONDS: f64 = 6.0;
/// The time in which a foundering wreck loses all but 1/e of its way.
/// Compromise: an estimate that stands in for the water it takes on and drags
/// along. Below a wave's period, it keeps the wreck from gliding on with the
/// velocity the last wave happened to give it.
const FOUNDERING_STOP_SECONDS: f64 = 1.0;

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) const MAX_SERVER_MESSAGE_BYTES: usize = 32 * 1024;

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn queue_latest_snapshot(pending: &mut Option<ServerMessage>, snapshot: ServerMessage) {
    let ServerMessage::Snapshot { tick, .. } = &snapshot else {
        return;
    };
    let should_replace = pending.as_ref().is_none_or(|pending| match pending {
        ServerMessage::Snapshot {
            tick: pending_tick, ..
        } => tick >= pending_tick,
        _ => true,
    });
    if should_replace {
        *pending = Some(snapshot);
    }
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn disconnect_and_clear_pending_snapshot(
    client: &mut MultiplayerClient,
    pending: &mut Option<ServerMessage>,
) {
    pending.take();
    client.disconnect();
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn webtransport_server_url(
    hostname: &str,
    search: &str,
    configured_hostname: Option<&str>,
    deployment_port: Option<&str>,
) -> Result<String, String> {
    let hostname = configured_hostname.unwrap_or(hostname);
    if hostname.is_empty() {
        return Err("WebTransport hostname must not be empty".to_owned());
    }
    let configured_port = search
        .trim_start_matches('?')
        .split('&')
        .filter_map(|parameter| parameter.split_once('='))
        .find_map(|(key, value)| (key == "webtransportPort").then_some(value));
    let port = configured_port
        .or(deployment_port)
        .map_or(Ok(8765), |value| {
            value
                .parse::<u16>()
                .ok()
                .filter(|port| *port > 0)
                .ok_or_else(|| {
                    "WebTransport port must be an integer from 1 through 65535".to_owned()
                })
        })?;
    Ok(format!("https://{hostname}:{port}/game"))
}

#[cfg(any(target_arch = "wasm32", feature = "playground", test))]
pub(crate) const SCENE_SHADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/scene-production.wgsl"));
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub(crate) const TERRAIN_DEPTH_SHADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/terrain-depth.wgsl"));
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub(crate) const BED_LIGHT_MAP_SHADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/bed-light-map.wgsl"));
#[cfg(feature = "playground")]
pub(crate) const PLAYGROUND_DIRECT_TERRAIN_DEPTH_SHADER: &str = include_str!(concat!(
    env!("OUT_DIR"),
    "/terrain-depth-playground-direct.wgsl"
));
#[cfg(any(target_arch = "wasm32", feature = "playground", test))]
pub(crate) const OCCLUDER_FIELD_SHADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/occluder-fields.wgsl"));

#[cfg(any(target_arch = "wasm32", feature = "playground", test))]
pub(crate) const LANDFORM_HORIZON_SHADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/landform-horizons.wgsl"));

#[cfg(any(target_arch = "wasm32", feature = "playground", test))]
pub(crate) const TERRAIN_CACHE_SHADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/terrain-cache.wgsl"));

#[cfg(any(target_arch = "wasm32", feature = "playground", test))]
pub(crate) const BAKED_SURFACE_SHADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/baked-surface.wgsl"));

#[cfg(any(feature = "playground", test))]
pub(crate) const PLAYGROUND_BAKED_SURFACE_SHADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/baked-surface-playground.wgsl"));

#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub(crate) const ENVIRONMENT_FIELD_SHADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/environment-fields.wgsl"));

#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub(crate) const WAVE_TILE_SHADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/wave-tiles.wgsl"));

#[cfg(any(target_arch = "wasm32", feature = "playground"))]
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub(crate) const ADAPTING_FIELD_BLUR_SHADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/adapting-field-blur.wgsl"));

#[cfg(any(feature = "playground", test))]
pub(crate) const PLAYGROUND_SCENE_SHADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/scene-playground.wgsl"));

#[cfg(any(feature = "playground", test))]
const PLAYGROUND_DIRECT_SCENE_SHADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/scene-playground-direct.wgsl"));

#[cfg(any(feature = "playground", test))]
pub(crate) const PLAYGROUND_OCCLUDER_FIELD_SHADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/occluder-fields-playground.wgsl"));

#[cfg(any(feature = "playground", test))]
pub(crate) const PLAYGROUND_LANDFORM_HORIZON_SHADER: &str = include_str!(concat!(
    env!("OUT_DIR"),
    "/landform-horizons-playground.wgsl"
));

#[cfg(any(all(target_arch = "wasm32", feature = "playground"), test))]
pub(crate) const PLAYGROUND_STARTUP_SHADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/scene-playground-startup.wgsl"));

#[cfg(any(feature = "playground", test))]
include!(concat!(env!("OUT_DIR"), "/diagnostic-shaders.rs"));

#[cfg(feature = "playground")]
pub fn production_scene_shader_source() -> &'static str {
    SCENE_SHADER
}

#[cfg(feature = "playground")]
pub fn occluder_field_shader_source() -> &'static str {
    OCCLUDER_FIELD_SHADER
}

#[cfg(feature = "playground")]
pub fn landform_horizon_shader_source() -> &'static str {
    LANDFORM_HORIZON_SHADER
}

#[cfg(feature = "playground")]
pub fn terrain_cache_shader_source() -> &'static str {
    TERRAIN_CACHE_SHADER
}

#[cfg(feature = "playground")]
pub fn baked_surface_shader_source() -> &'static str {
    BAKED_SURFACE_SHADER
}

#[cfg(feature = "playground")]
pub fn bed_light_map_shader_source() -> &'static str {
    BED_LIGHT_MAP_SHADER
}

#[cfg(feature = "playground")]
pub fn playground_baked_surface_shader_source() -> &'static str {
    PLAYGROUND_BAKED_SURFACE_SHADER
}

#[cfg(feature = "playground")]
pub fn environment_field_shader_source() -> &'static str {
    ENVIRONMENT_FIELD_SHADER
}

#[cfg(feature = "playground")]
pub fn playground_scene_shader_source() -> &'static str {
    PLAYGROUND_SCENE_SHADER
}

#[cfg(feature = "playground")]
pub fn playground_direct_scene_shader_source() -> &'static str {
    PLAYGROUND_DIRECT_SCENE_SHADER
}

#[cfg(feature = "playground")]
pub fn playground_occluder_field_shader_source() -> &'static str {
    PLAYGROUND_OCCLUDER_FIELD_SHADER
}

#[cfg(feature = "playground")]
pub fn playground_landform_horizon_shader_source() -> &'static str {
    PLAYGROUND_LANDFORM_HORIZON_SHADER
}

#[cfg(feature = "playground")]
pub fn playground_diagnostic_shader_source(name: &str) -> Option<&'static str> {
    generated_playground_diagnostic_shader(name)
}
const TICK_SECONDS: f64 = 1.0 / TICKS_PER_SECOND as f64;
/// The most of a long frame that is simulated and sent.
const MAXIMUM_FRAME_SECONDS: f64 = 0.25;
/// How far boats are drawn ahead of the newest snapshot. Beyond it their places
/// follow the snapshots' uneven arrival, so it has to hold the round trip and
/// the unevenness of a slow connection.
const MAXIMUM_REPLAY_COMMANDS: usize = 30;
/// Has to agree with the server's `ORDER_LAPSE_TICKS`, after which a silent
/// player's order lapses, so that a boat drawn without news drifts as its
/// original does. Compromise: when only the way from the server is cut, the
/// original still obeys, and the drawn boat jumps to it once news return.
const ORDER_LAPSE_SECONDS: f64 = 1.0;
const MAXIMUM_PREDICTION_SECONDS: f64 = MAXIMUM_REPLAY_COMMANDS as f64 * TICK_SECONDS;
const CORRECTION_SECONDS: f64 = 0.1;
const WINDSOCK_FULL_EXTENSION_SPEED_M_S: f32 = 7.716_666_7;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldGeometrySample {
    pub raw_center_m: [f32; 2],
    pub canonical_center_m: [f32; 2],
    pub normalized_world: [f32; 2],
    pub latitude_degrees: f32,
    pub local_solar_phase: f32,
}

#[cfg(any(target_arch = "wasm32", test))]
#[derive(Default)]
pub(crate) struct ViewCloudMotion {
    pub(crate) low_offset_m: [f64; 2],
    pub(crate) upper_offset_m: [f64; 2],
}

#[cfg(any(target_arch = "wasm32", test))]
impl ViewCloudMotion {
    pub(crate) fn advance(&mut self, elapsed_seconds: f64, low_wind: Vector, upper_wind: Vector) {
        let elapsed_seconds = elapsed_seconds.max(0.0);
        let low_wind = [f64::from(low_wind.x), f64::from(low_wind.y)];
        let upper_wind = [f64::from(upper_wind.x), f64::from(upper_wind.y)];
        for axis in 0..2 {
            self.low_offset_m[axis] += elapsed_seconds * low_wind[axis];
            self.upper_offset_m[axis] += elapsed_seconds * upper_wind[axis];
        }
    }
}

pub fn seasonal_phase_factors(season_phase: f32) -> [f32; 4] {
    let weather_angle = std::f32::consts::TAU * (season_phase - 0.34);
    let ground_angle = std::f32::consts::TAU * (season_phase - 0.38);
    let water_angle = std::f32::consts::TAU * (season_phase - 0.425);
    [
        weather_angle.sin(),
        ground_angle.sin(),
        ground_angle.cos(),
        water_angle.sin(),
    ]
}

/// The noise time `coordinate` as noise.wgsl's `noise_time` reads it.
pub fn noise_time_uniform(coordinate: f64) -> [u32; 4] {
    let time = NoiseTime::new(coordinate);
    [
        time.lattice[0] as u32,
        time.lattice[1] as u32,
        time.space_shift.to_bits(),
        time.time.to_bits(),
    ]
}

/// The noise times of the first three octaves of cumulus, the deck, and
/// cirrus at half the deck's time. Turbulent eddies turn over in a time that
/// grows with their size to the 2/3 power, so each halving of the wavelength
/// evolves 2^(2/3) times faster.
pub fn cloud_noise_time_uniforms(time: CloudFieldTimeCoordinates) -> [[[u32; 4]; 3]; 3] {
    [time.cumulus, time.upper, 0.5 * time.upper].map(|coordinate| {
        std::array::from_fn(|octave| {
            noise_time_uniform(coordinate * (2.0 * octave as f64 / 3.0).exp2())
        })
    })
}

pub const OCEAN_WAVE_BAND_ROTATION_ROWS: usize = OCEAN_WAVE_BAND_COUNT.div_ceil(4);

/// The wave modes as the scene shader reads them, each as its wave-number
/// vector, its length, and its phase at the view centre `camera_m` at the
/// world clock, in `[0, TAU)`: the background swell's clock and climate
/// knots, then each table band's direction rotation, four to a row, then the
/// wave table.
#[derive(Clone, Copy)]
pub struct OceanWaveUniforms {
    pub swell_clock: [f32; 4],
    pub swell_knots: [[f32; 4]; 30],
    pub band_rotations: [[f32; 4]; OCEAN_WAVE_BAND_ROTATION_ROWS],
    pub table: [[[f32; 4]; OCEAN_WAVE_DIRECTIONS]; OCEAN_WAVE_BAND_COUNT],
}

// Phases fold in double precision about the view centre, so the shader adds
// only k · (x - x_view) to them in small single-precision numbers.
pub fn ocean_wave_uniforms(
    world_geometry: WorldGeometry,
    match_seed: u64,
    world_tick: u64,
    world_tick_fraction: f32,
    camera_m: [f32; 2],
) -> OceanWaveUniforms {
    let uniform = |mode: &OceanWaveMode| {
        [
            mode.wave_number_x_per_m as f32,
            mode.wave_number_y_per_m as f32,
            mode.wave_number_per_m as f32,
            (mode.wave_number_x_per_m * f64::from(camera_m[0])
                + mode.wave_number_y_per_m * f64::from(camera_m[1])
                + mode.phase_rad)
                .rem_euclid(std::f64::consts::TAU) as f32,
        ]
    };
    let table = game::ocean_wave_table(world_geometry, match_seed, world_tick, world_tick_fraction);
    OceanWaveUniforms {
        swell_clock: [
            table.swell_clock.season as f32,
            table.swell_clock.steepness as f32,
            table.swell_clock.period as f32,
            table.swell_clock.direction as f32,
        ],
        swell_knots: game::swell_climate_knots(),
        band_rotations: std::array::from_fn(|row| {
            std::array::from_fn(|column| {
                table
                    .band_rotation_rad
                    .get(4 * row + column)
                    .copied()
                    .unwrap_or(0.0) as f32
            })
        }),
        table: table
            .modes
            .each_ref()
            .map(|band| band.each_ref().map(uniform)),
    }
}

pub fn sample_world_geometry(
    geometry: WorldGeometry,
    raw_center_m: [f32; 2],
    global_day_phase: f32,
) -> WorldGeometrySample {
    WorldGeometrySample {
        raw_center_m,
        canonical_center_m: geometry
            .wrap_position_m(raw_center_m.map(f64::from))
            .map(|v| v as f32),
        normalized_world: geometry
            .normalized_world_coordinates(raw_center_m.map(f64::from))
            .map(|v| v as f32),
        latitude_degrees: geometry.latitude_degrees(f64::from(raw_center_m[1])) as f32,
        local_solar_phase: geometry
            .local_solar_phase(f64::from(global_day_phase), f64::from(raw_center_m[0]))
            as f32,
    }
}

pub fn sample_production_world_environment(
    geometry: WorldGeometry,
    match_seed: u64,
    tick: u64,
    center_m: Vector,
) -> WorldEnvironment {
    procedural_world_environment(geometry, match_seed, tick, center_m)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewCloudState {
    pub low_wind_velocity_m_s: Vector,
    pub upper_wind_velocity_m_s: Vector,
    pub cloud_time_coordinates: CloudFieldTimeCoordinates,
}

pub fn sample_view_cloud_state(
    geometry: WorldGeometry,
    match_seed: u64,
    tick: u64,
    tick_fraction: f32,
    center_m: Vector,
) -> ViewCloudState {
    let weather = procedural_world_environment_interpolated(
        geometry,
        match_seed,
        tick,
        tick_fraction,
        center_m,
    )
    .weather;
    ViewCloudState {
        low_wind_velocity_m_s: weather.wind_velocity_m_s - weather.surface_gust_velocity_m_s,
        upper_wind_velocity_m_s: weather.upper_wind_velocity_m_s,
        cloud_time_coordinates: cloud_field_time_coordinates_interpolated(tick, tick_fraction),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BoatScene {
    pub id: Option<String>,
    pub hull: HullParameters,
    pub hull_m: [Vector; 15],
    pub velocity_m_s: Vector,
    pub sail_m: [Vector; 2],
    pub sail_luff_m: f32,
    #[cfg(feature = "playground")]
    pub(crate) sail_canvas: f32,
    pub rudder_m: [Vector; 2],
    pub tiller_end_m: Vector,
    pub apparent_wind_velocity_m_s: Vector,
    /// The sea the boat floats on, or `None` on still water.
    pub sea: Option<SeaComponents>,
    pub windsock: Option<Windsock>,
    pub is_local: bool,
    pub recently_damaged: bool,
    pub wreck: bool,
    /// How long the wreck has been going under; zero afloat.
    pub foundering_seconds: f32,
    /// How much deeper than empty it lies in the water.
    pub sinkage_m: f32,
    /// The tangent of the angle by which its own sail leans it, to port.
    pub heel: f32,
    /// How full of water it is, up to 1.
    pub flooded: f32,
    /// Whether it is the salvage run's trader.
    pub trader: bool,
    /// How far its oars are through a stroke, up to 1, while they pull.
    pub stroke: Option<f32>,
    pub hold: Vec<Goods>,
    /// How far the last piece of the hold has slid, forward and to port.
    pub slid_m: Vector,
    /// A piece on its way aboard: where it came alongside, forward and to port,
    /// and the share of the way.
    pub lift: Option<(Goods, Vector, f32)>,
    /// Where the piece at the end of its line floats, in the world.
    pub hooked_m: Option<Vector>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Windsock {
    pub anchor_m: Vector,
    pub apparent_wind_velocity_m_s: Vector,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReplicatedBoat {
    pub snapshot: BoatSnapshot,
}

#[derive(Clone, Copy)]
struct InputCommand {
    sequence: i64,
    intent: MotionIntent,
}

#[derive(Clone, Copy)]
struct PredictedBoat {
    index: usize,
    intent: MotionIntent,
    wreck: bool,
}

/// A wreck that has left the match, whose sinking only this client draws.
struct FounderingWreck {
    id: String,
    motion: BoatMotion,
    since_seconds: f64,
}

#[derive(Clone, Copy)]
struct MotionCorrection {
    position_m: PhysicsVector,
    velocity_m_s: PhysicsVector,
    angle_rad: f64,
    angular_velocity_rad_s: f64,
    sail_angle_rad: f64,
    sail_angular_velocity_rad_s: f64,
    rudder_angle_rad: f64,
    rudder_angular_velocity_rad_s: f64,
}

pub struct MultiplayerClient {
    player_id: Option<String>,
    spectator_focus_m: PhysicsVector,
    players: Vec<protocol::PlayerSummary>,
    players_tick: Option<u64>,
    spectator_target: Option<String>,
    match_seed: Option<u64>,
    world_geometry: Option<WorldGeometry>,
    #[cfg(target_arch = "wasm32")]
    supports_leaving_boat: bool,
    boat_free: bool,
    places_tick: u64,
    session_state: ClientSessionState,
    boats: HashMap<String, ReplicatedBoat>,
    impacts: Vec<protocol::HullImpact>,
    tick: Option<u64>,
    prediction_tick: u64,
    motion_intent: MotionIntent,
    next_input_sequence: i64,
    input_history: Vec<InputCommand>,
    input_accumulator_seconds: f64,
    next_viewport_sequence: i64,
    /// The watched boat the server was last told, none to begin with.
    sent_spectator_target: Option<String>,
    time_seconds: f64,
    snapshot_at_seconds: f64,
    prediction: SharedSimulation,
    predicted_boats: HashMap<String, PredictedBoat>,
    foundering_wrecks: Vec<FounderingWreck>,
    corrections: HashMap<String, MotionCorrection>,
    correction_started_at_seconds: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClientSessionState {
    AwaitingWelcome,
    Active,
    Disconnected,
}

impl Default for MultiplayerClient {
    fn default() -> Self {
        Self::new()
    }
}

impl MultiplayerClient {
    pub fn new() -> Self {
        Self {
            player_id: None,
            spectator_focus_m: PhysicsVector::ZERO,
            players: Vec::new(),
            players_tick: None,
            spectator_target: None,
            match_seed: None,
            world_geometry: None,
            #[cfg(target_arch = "wasm32")]
            supports_leaving_boat: false,
            boat_free: true,
            places_tick: 0,
            session_state: ClientSessionState::AwaitingWelcome,
            boats: HashMap::new(),
            impacts: Vec::new(),
            tick: None,
            prediction_tick: 0,
            motion_intent: MotionIntent::default(),
            next_input_sequence: 1,
            input_history: Vec::new(),
            input_accumulator_seconds: 0.0,
            next_viewport_sequence: 1,
            sent_spectator_target: None,
            time_seconds: 0.0,
            snapshot_at_seconds: 0.0,
            prediction: SharedSimulation::new(),
            predicted_boats: HashMap::new(),
            foundering_wrecks: Vec::new(),
            corrections: HashMap::new(),
            correction_started_at_seconds: 0.0,
        }
    }

    pub fn accept(&mut self, message: ServerMessage) {
        match message {
            ServerMessage::Welcome {
                player_id: _,
                match_seed,
                world_geometry,
            } => {
                if self.session_state != ClientSessionState::AwaitingWelcome {
                    return;
                }
                self.match_seed = Some(match_seed);
                self.world_geometry = Some(world_geometry);
                self.session_state = ClientSessionState::Active;
            }
            ServerMessage::Snapshot {
                tick,
                controlled_boat_id,
                focus_m,
                players,
                boats,
                removed_player_ids: _,
                impacts,
            } => {
                if self.session_state != ClientSessionState::Active {
                    return;
                }
                if let Some(players) = players {
                    self.accept_roster(tick, players);
                }
                if self.tick.is_some_and(|current| tick < current) {
                    return;
                }
                let controlled_boat_id =
                    controlled_boat_id.filter(|id| boats.iter().any(|boat| &boat.id == id));
                if self.player_id != controlled_boat_id {
                    self.player_id = controlled_boat_id;
                    self.input_history.clear();
                    self.motion_intent = MotionIntent::default();
                    self.predicted_boats.clear();
                    self.corrections.clear();
                    // Sinking later leaves the view on the wreck.
                    if self.player_id.is_some() {
                        self.spectator_target = None;
                    }
                }
                self.spectator_focus_m = PhysicsVector::from(focus_m);
                let previous_motion = self
                    .boats
                    .keys()
                    .filter_map(|player_id| {
                        self.render_motion(player_id)
                            .map(|motion| (player_id.clone(), motion))
                    })
                    .collect::<HashMap<_, _>>();
                let visible_player_ids = boats
                    .iter()
                    .map(|snapshot| snapshot.id.clone())
                    .collect::<Vec<_>>();
                self.start_foundering(&previous_motion, &visible_player_ids);
                self.boats.clear();
                for snapshot in boats {
                    self.boats
                        .insert(snapshot.id.clone(), ReplicatedBoat { snapshot });
                }
                self.impacts = impacts;
                self.tick = Some(tick);
                self.snapshot_at_seconds = self.time_seconds;
                self.rebuild_prediction(&visible_player_ids);
                self.start_correction(previous_motion, &visible_player_ids);
            }
            ServerMessage::Places { tick, boat_free } => {
                if tick >= self.places_tick {
                    self.places_tick = tick;
                    self.boat_free = boat_free;
                }
            }
            ServerMessage::Closing(_) => {}
        }
    }

    pub(crate) fn accept_roster(&mut self, tick: u64, players: Vec<protocol::PlayerSummary>) {
        if self.session_state != ClientSessionState::Disconnected
            && self.players_tick.is_none_or(|previous| tick >= previous)
        {
            self.players = players;
            self.players_tick = Some(tick);
            if self
                .spectator_target
                .as_ref()
                .is_some_and(|target| !self.players.iter().any(|player| &player.id == target))
            {
                self.spectator_target = None;
            }
        }
    }

    pub fn select_spectator(&mut self, target: Option<String>) {
        if self.health().is_some_and(|health| health > 0.0) {
            return;
        }
        self.spectator_target = target;
    }

    pub fn players(&self) -> &[protocol::PlayerSummary] {
        &self.players
    }

    pub fn player_id(&self) -> Option<&str> {
        self.player_id.as_deref()
    }

    /// Whether the match is full and the player has no boat in it. The news that
    /// the last boat is taken can overtake the snapshot that gives it to them.
    pub fn turned_away(&self) -> bool {
        !self.boat_free
            && self.player_id.is_none()
            && self.tick.is_some_and(|tick| tick >= self.places_tick)
    }

    pub fn match_seed(&self) -> Option<u64> {
        self.match_seed
    }

    pub fn world_geometry(&self) -> Option<WorldGeometry> {
        self.world_geometry
    }

    pub(crate) fn is_ready(&self) -> bool {
        self.session_state == ClientSessionState::Active
    }

    pub fn disconnect(&mut self) {
        self.session_state = ClientSessionState::Disconnected;
        self.input_history.clear();
    }

    pub fn tick(&self) -> Option<u64> {
        self.tick
    }

    pub fn boat(&self, player_id: &str) -> Option<&ReplicatedBoat> {
        self.boats.get(player_id)
    }

    pub fn set_motion_intent(&mut self, forward: f32, turn: f32) {
        self.motion_intent = MotionIntent {
            forward: f64::from(forward.clamp(-1.0, 1.0)),
            turn: f64::from(turn.clamp(-1.0, 1.0)),
        };
    }

    pub fn update_viewport(&mut self) -> Option<ClientMessage> {
        if !self.is_ready() || self.sent_spectator_target == self.spectator_target {
            return None;
        }
        self.sent_spectator_target
            .clone_from(&self.spectator_target);
        let sequence = self.next_viewport_sequence;
        self.next_viewport_sequence += 1;
        Some(ClientMessage::Viewport {
            sequence,
            spectator_target: self.spectator_target.clone(),
        })
    }

    pub fn set_player_input(
        &mut self,
        keyboard_forward: f32,
        keyboard_turn: f32,
        world_x: f32,
        world_y: f32,
    ) {
        self.motion_intent = player_motion_intent(
            self.local_motion().map(|motion| motion.angle_rad),
            keyboard_forward,
            keyboard_turn,
            world_x,
            world_y,
        );
    }

    pub fn take_inputs(&mut self, elapsed_seconds: f64) -> Vec<ClientMessage> {
        let elapsed_seconds = elapsed_seconds.max(0.0);
        self.time_seconds += elapsed_seconds;
        self.foundering_wrecks
            .retain(|wreck| self.time_seconds - wreck.since_seconds < FOUNDERING_SECONDS);
        self.input_accumulator_seconds += elapsed_seconds;
        let local_wreck = self
            .player_id
            .as_ref()
            .and_then(|player_id| self.boats.get(player_id))
            .is_some_and(|boat| boat.snapshot.wreck);
        let mut inputs = Vec::new();
        while self.input_accumulator_seconds >= TICK_SECONDS {
            self.input_accumulator_seconds -= TICK_SECONDS;
            let simulated = self.input_accumulator_seconds < MAXIMUM_FRAME_SECONDS;
            if self.is_ready() && self.player_id.is_some() && !local_wreck {
                let command = InputCommand {
                    sequence: self.next_input_sequence,
                    intent: self.motion_intent,
                };
                if self.input_history.len() == MAXIMUM_REPLAY_COMMANDS {
                    self.input_history.remove(0);
                }
                self.input_history.push(command);
                if simulated {
                    inputs.push(ClientMessage::Input {
                        sequence: command.sequence,
                        forward: command.intent.forward as f32,
                        turn: command.intent.turn as f32,
                    });
                }
                // Also counts the ticks left out, because the server goes on
                // counting: the numbers are this client's clock.
                self.next_input_sequence += 1;
            }
            if simulated {
                self.advance_prediction(self.motion_intent);
                if self.player_id.is_none() {
                    self.prediction_tick += 1;
                }
            }
        }
        inputs
    }

    /// Neutral inputs to send at once: several, because datagrams can be lost
    /// and the server keeps steering by the last one it got.
    pub fn release_controls(&mut self) -> Vec<ClientMessage> {
        self.set_motion_intent(0.0, 0.0);
        let inputs = self.take_inputs(3.0 * TICK_SECONDS);
        // The next frame's time holds these ticks as well.
        self.input_accumulator_seconds -= 3.0 * TICK_SECONDS;
        inputs
    }

    pub fn camera_m(&self) -> Option<Vector> {
        self.tick?;
        let position_m = self
            .local_motion()
            .filter(|_| {
                self.spectator_target.is_none() || self.health().is_some_and(|health| health > 0.0)
            })
            .map(|motion| motion.position_m)
            .unwrap_or(self.spectator_focus_m);
        Some(PhysicsVector::from(self.world_geometry?.wrap_position_m(position_m.into())).as_vec2())
    }

    /// The tick and the part of the next that waves, clouds and light are drawn at.
    pub fn render_clock(&self) -> Option<(u64, f32)> {
        self.tick?;
        Some((
            self.prediction_tick,
            (self.input_accumulator_seconds / TICK_SECONDS).clamp(0.0, 1.0) as f32,
        ))
    }

    pub fn health(&self) -> Option<f32> {
        let player_id = self.player_id.as_ref()?;
        Some(self.boats.get(player_id)?.snapshot.health)
    }

    pub fn rudder_angle_rad(&self) -> Option<f64> {
        Some(self.local_motion()?.rudder_angle_rad)
    }

    pub fn scenes(&self) -> Vec<BoatScene> {
        self.scenes_at(self.camera_m().unwrap_or(Vector::ZERO))
    }

    pub fn scenes_at(&self, camera_m: Vector) -> Vec<BoatScene> {
        let camera_m = camera_m.as_dvec2();
        let mut boats = self.boats.values().collect::<Vec<_>>();
        boats.sort_by(|first, second| {
            let first_is_local = self.player_id() == Some(first.snapshot.id.as_str());
            let second_is_local = self.player_id() == Some(second.snapshot.id.as_str());
            second_is_local
                .cmp(&first_is_local)
                .then_with(|| first.snapshot.id.cmp(&second.snapshot.id))
        });
        let floating = boats.into_iter().filter_map(|boat| {
            self.render_motion(&boat.snapshot.id).map(|motion| {
                let mut scene = self.scene_at(camera_m, &boat.snapshot.id, motion);
                scene.is_local = self.player_id() == Some(boat.snapshot.id.as_str());
                if scene.is_local {
                    scene.windsock = self.match_seed.map(|_| Windsock {
                        anchor_m: scene.hull_m[0],
                        apparent_wind_velocity_m_s: scene.apparent_wind_velocity_m_s,
                    });
                }
                scene.recently_damaged = !boat.snapshot.wreck
                    && boat.snapshot.last_hit_tick.is_some_and(|last_hit_tick| {
                        self.tick
                            .is_some_and(|tick| tick.saturating_sub(last_hit_tick) <= 6)
                    });
                scene.wreck = boat.snapshot.wreck;
                scene
            })
        });
        let foundering = self.foundering_wrecks.iter().map(|wreck| {
            let seconds = self.time_seconds - wreck.since_seconds;
            let mut motion = wreck.motion;
            let way_left = (-seconds / FOUNDERING_STOP_SECONDS).exp();
            motion.position_m += motion.velocity_m_s * (FOUNDERING_STOP_SECONDS * (1.0 - way_left));
            motion.velocity_m_s *= way_left;
            let mut scene = self.scene_at(camera_m, &wreck.id, motion);
            scene.wreck = true;
            scene.foundering_seconds = seconds as f32;
            scene
        });
        floating.chain(foundering).collect()
    }

    fn scene_at(&self, camera_m: PhysicsVector, id: &str, motion: BoatMotion) -> BoatScene {
        let parameters = dinghy_parameters();
        let mut scene = match self.match_seed {
            Some(match_seed) => boat_scene_at(
                self.world_geometry.unwrap_or_default(),
                match_seed,
                self.prediction_tick,
                camera_m,
                parameters,
                motion,
            ),
            None => boat_scene(parameters, motion),
        };
        scene.id = Some(id.to_owned());
        scene
    }

    /// Starts sinking each wreck that `visible_player_ids` no longer holds
    /// though it lay where the server sends every boat, so that only foundering
    /// can have taken it out of the match.
    fn start_foundering(
        &mut self,
        previous_motion: &HashMap<String, BoatMotion>,
        visible_player_ids: &[String],
    ) {
        self.foundering_wrecks
            .retain(|wreck| !visible_player_ids.contains(&wreck.id));
        let world_geometry = self.world_geometry.unwrap_or_default();
        for (id, &motion) in previous_motion {
            let offset_m =
                PhysicsVector::from(world_geometry.minimum_image_displacement_m(
                    (motion.position_m - self.spectator_focus_m).into(),
                ));
            if self.boats[id].snapshot.wreck
                && !visible_player_ids.contains(id)
                && offset_m.length() < protocol::VISIBILITY_RADIUS_M
            {
                self.foundering_wrecks.push(FounderingWreck {
                    id: id.clone(),
                    motion,
                    since_seconds: self.time_seconds,
                });
            }
        }
    }

    fn local_motion(&self) -> Option<BoatMotion> {
        let player_id = self.player_id.as_ref()?;
        self.render_motion(player_id)
    }

    fn rebuild_prediction(&mut self, visible_player_ids: &[String]) {
        self.prediction_tick = self.tick.unwrap_or(0);
        let Some(local_id) = self.player_id.as_ref() else {
            return;
        };
        let Some(local) = self.boats.get(local_id) else {
            return;
        };
        let Some(acknowledged_input) = local.snapshot.acknowledged_input else {
            return;
        };

        let mut prediction =
            SharedSimulation::new_with_world_geometry(self.world_geometry.unwrap_or_default());
        let mut predicted_boats = HashMap::new();
        for player_id in visible_player_ids {
            let boat = &self.boats[player_id];
            let (Some(forward), Some(turn)) = (boat.snapshot.forward, boat.snapshot.turn) else {
                continue;
            };
            let index = prediction.add_boat(dinghy_parameters(), snapshot_motion(&boat.snapshot));
            predicted_boats.insert(
                player_id.clone(),
                PredictedBoat {
                    index,
                    intent: MotionIntent {
                        forward: f64::from(forward),
                        turn: f64::from(turn),
                    },
                    wreck: boat.snapshot.wreck,
                },
            );
        }
        self.prediction = prediction;
        self.predicted_boats = predicted_boats;
        self.prediction_tick = self.tick.unwrap_or(0);

        let replay = self
            .input_history
            .iter()
            .filter(|command| command.sequence > acknowledged_input)
            .rev()
            .take(MAXIMUM_REPLAY_COMMANDS)
            .copied()
            .collect::<Vec<_>>();
        for command in replay.into_iter().rev() {
            self.advance_prediction(command.intent);
        }
        self.input_history
            .retain(|command| command.sequence > acknowledged_input);
    }

    fn advance_prediction(&mut self, local_intent: MotionIntent) {
        let Some(local_id) = self.player_id.as_ref() else {
            return;
        };
        let Some(match_seed) = self.match_seed else {
            return;
        };
        let Some(local) = self.predicted_boats.get_mut(local_id) else {
            return;
        };
        local.intent = local_intent;
        let orders_lapsed = self.time_seconds - self.snapshot_at_seconds >= ORDER_LAPSE_SECONDS;

        let mut environments = vec![Environment::default(); self.predicted_boats.len()];
        let mut targets = vec![None; self.predicted_boats.len()];
        for boat in self.predicted_boats.values_mut() {
            let motion = self.prediction.motion(boat.index);
            let environment = procedural_match_environment(
                self.world_geometry.unwrap_or_default(),
                match_seed,
                self.prediction_tick,
                motion.position_m,
                motion.angle_rad,
            );
            environments[boat.index] = environment;
            if !boat.wreck {
                targets[boat.index] = Some(sailor_targets(
                    dinghy_parameters(),
                    motion,
                    environment,
                    if orders_lapsed {
                        MotionIntent::default()
                    } else {
                        boat.intent
                    },
                ));
            }
        }
        self.prediction
            .advance_controlled_with_environments(&environments, &targets);
        self.prediction_tick += 1;
    }

    fn start_correction(
        &mut self,
        previous_motion: HashMap<String, BoatMotion>,
        visible_player_ids: &[String],
    ) {
        self.corrections.clear();
        self.correction_started_at_seconds = self.time_seconds;
        for player_id in visible_player_ids {
            let Some(previous) = previous_motion.get(player_id) else {
                continue;
            };
            let Some(current) = self.predicted_motion(player_id) else {
                continue;
            };
            self.corrections.insert(
                player_id.clone(),
                MotionCorrection {
                    position_m: PhysicsVector::from(
                        self.world_geometry
                            .unwrap_or_default()
                            .minimum_image_displacement_m(
                                (previous.position_m - current.position_m).into(),
                            ),
                    ),
                    velocity_m_s: previous.velocity_m_s - current.velocity_m_s,
                    angle_rad: shortest_angle(previous.angle_rad - current.angle_rad),
                    angular_velocity_rad_s: previous.angular_velocity_rad_s
                        - current.angular_velocity_rad_s,
                    sail_angle_rad: shortest_angle(
                        previous.sail_angle_rad - current.sail_angle_rad,
                    ),
                    sail_angular_velocity_rad_s: previous.sail_angular_velocity_rad_s
                        - current.sail_angular_velocity_rad_s,
                    rudder_angle_rad: shortest_angle(
                        previous.rudder_angle_rad - current.rudder_angle_rad,
                    ),
                    rudder_angular_velocity_rad_s: previous.rudder_angular_velocity_rad_s
                        - current.rudder_angular_velocity_rad_s,
                },
            );
        }
    }

    fn predicted_motion(&self, player_id: &str) -> Option<BoatMotion> {
        let fraction_seconds = self.input_accumulator_seconds.clamp(0.0, TICK_SECONDS);
        let (mut motion, seconds) = if let Some(boat) = self.predicted_boats.get(player_id) {
            (self.prediction.motion(boat.index), fraction_seconds)
        } else {
            let boat = self.boats.get(player_id)?;
            // Both sides of the physics bubble render at the replay clock;
            // receipt time omits the unacknowledged input's prediction lead.
            let seconds = self.prediction_tick.saturating_sub(self.tick?) as f64 * TICK_SECONDS
                + fraction_seconds;
            (
                snapshot_motion(&boat.snapshot),
                seconds.min(MAXIMUM_PREDICTION_SECONDS),
            )
        };
        motion.position_m += motion.velocity_m_s * seconds;
        motion.position_m = PhysicsVector::from(
            self.world_geometry
                .unwrap_or_default()
                .wrap_position_m(motion.position_m.into()),
        );
        motion.angle_rad += motion.angular_velocity_rad_s * seconds;
        motion.sail_angle_rad += motion.sail_angular_velocity_rad_s * seconds;
        motion.rudder_angle_rad += motion.rudder_angular_velocity_rad_s * seconds;
        Some(motion)
    }

    fn render_motion(&self, player_id: &str) -> Option<BoatMotion> {
        let mut motion = self.predicted_motion(player_id)?;
        if let Some(correction) = self.corrections.get(player_id) {
            let elapsed_seconds = self.time_seconds - self.correction_started_at_seconds;
            let (position_m, velocity_m_s) = cubic_vector_correction(
                correction.position_m,
                correction.velocity_m_s,
                elapsed_seconds,
            );
            let (angle_rad, angular_velocity_rad_s) = cubic_correction(
                correction.angle_rad,
                correction.angular_velocity_rad_s,
                elapsed_seconds,
            );
            let (sail_angle_rad, sail_angular_velocity_rad_s) = cubic_correction(
                correction.sail_angle_rad,
                correction.sail_angular_velocity_rad_s,
                elapsed_seconds,
            );
            let (rudder_angle_rad, rudder_angular_velocity_rad_s) = cubic_correction(
                correction.rudder_angle_rad,
                correction.rudder_angular_velocity_rad_s,
                elapsed_seconds,
            );
            motion.position_m += position_m;
            motion.velocity_m_s += velocity_m_s;
            motion.angle_rad += angle_rad;
            motion.angular_velocity_rad_s += angular_velocity_rad_s;
            motion.sail_angle_rad += sail_angle_rad;
            motion.sail_angular_velocity_rad_s += sail_angular_velocity_rad_s;
            motion.rudder_angle_rad += rudder_angle_rad;
            motion.rudder_angular_velocity_rad_s += rudder_angular_velocity_rad_s;
        }
        motion.position_m = PhysicsVector::from(
            self.world_geometry
                .unwrap_or_default()
                .wrap_position_m(motion.position_m.into()),
        );
        Some(motion)
    }
}

pub fn gameplay_view_height_m(aspect_ratio: f32, reference_height_m: f32) -> f32 {
    // Preserve the original 16:9 desktop framing while keeping its sea-level
    // area on other displays. Zoom stores this reference height, not screen height.
    (f64::from(reference_height_m) * ((16.0 / 9.0) / f64::from(aspect_ratio)).sqrt())
        .min(f64::from(f32::MAX)) as f32
}

pub fn bounded_canvas_dimensions(
    css_width_px: i32,
    css_height_px: i32,
    device_scale: f64,
    maximum_dimension: u32,
) -> (u32, u32) {
    let device_scale = if device_scale.is_finite() && device_scale > 0.0 {
        device_scale
    } else {
        1.0
    };
    let requested_width = (f64::from(css_width_px.max(1)) * device_scale)
        .floor()
        .max(1.0);
    let requested_height = (f64::from(css_height_px.max(1)) * device_scale)
        .floor()
        .max(1.0);
    let maximum_dimension = f64::from(maximum_dimension.max(1));
    let reduction = (maximum_dimension / requested_width.max(requested_height)).min(1.0);
    let bounded = |dimension: f64| {
        (dimension * reduction)
            .floor()
            .clamp(1.0, maximum_dimension) as u32
    };
    (bounded(requested_width), bounded(requested_height))
}

pub fn view_width_m(aspect_ratio: f32, view_height_m: f32) -> f32 {
    (f64::from(view_height_m) * f64::from(aspect_ratio)).min(f64::from(f32::MAX)) as f32
}

pub fn visual_pixel_footprint_m(view_height_m: f32, render_height_px: u32) -> f32 {
    view_height_m / render_height_px as f32
}

pub fn zoom_view_height_m(view_height_m: f32, wheel_delta_y: f32) -> f32 {
    let zoomed_view_height_m = view_height_m * (wheel_delta_y * 0.001).exp();
    if zoomed_view_height_m.is_finite() && zoomed_view_height_m > 0.0 {
        zoomed_view_height_m
    } else {
        view_height_m
    }
}

pub struct ScaleBar {
    pub distance_m: f32,
    pub width_px: f32,
    pub label: String,
}

// Keep the 1-2-5 selection synchronized with `updateScaleBar` in
// `playground/src/main.ts`; gameplay and the lab share one physical-scale convention.
pub fn scale_bar(view_height_m: f32, viewport_height_px: f32) -> ScaleBar {
    let target_distance_m = f64::from(view_height_m) * 120.0 / f64::from(viewport_height_px);
    let magnitude_m = 10.0_f64.powf(target_distance_m.log10().floor());
    let normalized_distance = target_distance_m / magnitude_m;
    let readable_multiplier = if normalized_distance < 1.5 {
        1.0
    } else if normalized_distance < 3.5 {
        2.0
    } else if normalized_distance < 7.5 {
        5.0
    } else {
        10.0
    };
    let distance_m = (readable_multiplier * magnitude_m).min(f64::from(f32::MAX)) as f32;
    let label = if distance_m >= 1_000.0 {
        format!("{:.0} km", distance_m / 1_000.0)
    } else if distance_m >= 1.0 {
        format!("{distance_m:.0} m")
    } else if distance_m >= 0.01 {
        format!("{:.0} cm", distance_m * 100.0)
    } else if distance_m >= 0.001 {
        format!("{:.0} mm", distance_m * 1_000.0)
    } else if distance_m >= 0.000_001 {
        format!("{:.0} µm", distance_m * 1_000_000.0)
    } else {
        format!("{:.0} nm", distance_m * 1_000_000_000.0)
    };
    ScaleBar {
        distance_m,
        width_px: (f64::from(distance_m) / f64::from(view_height_m) * f64::from(viewport_height_px))
            .min(f64::from(f32::MAX)) as f32,
        label,
    }
}

pub fn windsock_extension(apparent_wind_speed_m_s: f32) -> f32 {
    (apparent_wind_speed_m_s.max(0.0) / WINDSOCK_FULL_EXTENSION_SPEED_M_S).min(1.0)
}

pub fn player_motion_intent(
    angle_rad: Option<f64>,
    keyboard_forward: f32,
    keyboard_turn: f32,
    world_x: f32,
    world_y: f32,
) -> MotionIntent {
    let mut forward = keyboard_forward.clamp(-1.0, 1.0);
    let mut turn = keyboard_turn.clamp(-1.0, 1.0);
    let world_motion = PhysicsVector::new(f64::from(world_x), f64::from(world_y));
    let length = world_motion.length();
    let magnitude = length.min(1.0);
    if magnitude != 0.0
        && let Some(angle_rad) = angle_rad
    {
        let local_direction =
            PhysicsRotation::new(-angle_rad).transform_vector(world_motion / length);
        let square_scale = local_direction.x.abs().max(local_direction.y.abs());
        forward += (local_direction.x / square_scale * magnitude) as f32;
        turn += (local_direction.y / square_scale * magnitude) as f32;
    }
    MotionIntent {
        forward: f64::from(forward.clamp(-1.0, 1.0)),
        turn: f64::from(turn.clamp(-1.0, 1.0)),
    }
}

/// A boat in its wind and sea, on the camera's side of the world's seam.
fn boat_scene_at(
    world_geometry: WorldGeometry,
    match_seed: u64,
    tick: u64,
    camera_m: PhysicsVector,
    parameters: BoatParameters,
    mut motion: BoatMotion,
) -> BoatScene {
    motion.position_m = camera_m
        + PhysicsVector::from(
            world_geometry.minimum_image_displacement_m((motion.position_m - camera_m).into()),
        );
    let sample = procedural_world_environment(
        world_geometry,
        match_seed,
        tick,
        motion.position_m.as_vec2(),
    );
    let mut scene = boat_scene(parameters, motion);
    scene.apparent_wind_velocity_m_s = apparent_flow(
        sample.environment.true_wind_velocity_m_s,
        motion.velocity_m_s,
    )
    .as_vec2();
    scene.sea = Some(sample.sea);
    scene
}

pub fn boat_scene(parameters: BoatParameters, motion: BoatMotion) -> BoatScene {
    let hull_rotation = PhysicsRotation::new(motion.angle_rad);
    let hull_m = hull_outline_m(parameters.hull)
        .map(|point| motion.position_m + hull_rotation.transform_vector(point));
    let mast_m = motion.position_m + hull_rotation.transform_vector(parameters.mast_position_m);
    let sail_end_m = mast_m
        + PhysicsRotation::new(motion.angle_rad + motion.sail_angle_rad)
            .transform_vector(PhysicsVector::new(-parameters.boom_length_m, 0.0));
    let rudder_hinge_m =
        motion.position_m + hull_rotation.transform_vector(parameters.rudder_position_m);
    let rudder_end_m = rudder_hinge_m
        + PhysicsRotation::new(motion.angle_rad + motion.rudder_angle_rad)
            .transform_vector(PhysicsVector::new(-parameters.rudder_draw_length_m, 0.0));
    BoatScene {
        id: None,
        hull: parameters.hull,
        hull_m: hull_m.map(|point| point.as_vec2()),
        velocity_m_s: motion.velocity_m_s.as_vec2(),
        sail_m: [mast_m.as_vec2(), sail_end_m.as_vec2()],
        sail_luff_m: (2.0 * parameters.sail_area_m2 / parameters.boom_length_m) as f32,
        #[cfg(feature = "playground")]
        sail_canvas: 1.0,
        rudder_m: [rudder_hinge_m.as_vec2(), rudder_end_m.as_vec2()],
        tiller_end_m: (rudder_hinge_m
            + PhysicsRotation::new(motion.angle_rad + motion.rudder_angle_rad)
                .transform_vector(PhysicsVector::new(parameters.tiller_length_m, 0.0)))
        .as_vec2(),
        apparent_wind_velocity_m_s: Vector::ZERO,
        sea: None,
        windsock: None,
        is_local: false,
        recently_damaged: false,
        wreck: false,
        foundering_seconds: 0.0,
        sinkage_m: 0.0,
        heel: 0.0,
        flooded: 0.0,
        hold: Vec::new(),
        slid_m: Vector::ZERO,
        lift: None,
        hooked_m: None,
        trader: false,
        stroke: None,
    }
}

fn snapshot_motion(snapshot: &BoatSnapshot) -> BoatMotion {
    BoatMotion {
        position_m: PhysicsVector::new(snapshot.x, snapshot.y),
        velocity_m_s: PhysicsVector::new(snapshot.vx, snapshot.vy),
        angle_rad: snapshot.angle,
        angular_velocity_rad_s: snapshot.angular_velocity,
        sail_angle_rad: snapshot.sail,
        sail_angular_velocity_rad_s: snapshot.sail_angular_velocity,
        rudder_angle_rad: snapshot.rudder,
        rudder_angular_velocity_rad_s: snapshot.rudder_angular_velocity,
    }
}

fn shortest_angle(angle_rad: f64) -> f64 {
    (angle_rad + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI
}

fn cubic_correction(
    displacement: f64,
    velocity_difference: f64,
    elapsed_seconds: f64,
) -> (f64, f64) {
    let progress = (elapsed_seconds / CORRECTION_SECONDS).clamp(0.0, 1.0);
    let progress_squared = progress * progress;
    let progress_cubed = progress_squared * progress;
    let displacement_basis = 2.0 * progress_cubed - 3.0 * progress_squared + 1.0;
    let velocity_basis = progress_cubed - 2.0 * progress_squared + progress;
    let displacement_derivative = (6.0 * progress_squared - 6.0 * progress) / CORRECTION_SECONDS;
    let velocity_derivative = 3.0 * progress_squared - 4.0 * progress + 1.0;
    (
        displacement * displacement_basis
            + velocity_difference * CORRECTION_SECONDS * velocity_basis,
        displacement * displacement_derivative + velocity_difference * velocity_derivative,
    )
}

fn cubic_vector_correction(
    displacement: PhysicsVector,
    velocity_difference: PhysicsVector,
    elapsed_seconds: f64,
) -> (PhysicsVector, PhysicsVector) {
    let (x, vx) = cubic_correction(displacement.x, velocity_difference.x, elapsed_seconds);
    let (y, vy) = cubic_correction(displacement.y, velocity_difference.y, elapsed_seconds);
    (PhysicsVector::new(x, y), PhysicsVector::new(vx, vy))
}

/// The sea at the view centre: what raises it, and the surface water's orbital
/// displacement, which the short-wave tiles ride: the whole sea's there, swell
/// included, as the boats' orbital velocity takes it.
#[derive(Clone, Copy, Debug)]
pub struct ViewSea {
    pub forcing: OceanWaveForcing,
    pub orbital_displacement_m: [f64; 2],
}

pub fn view_sea(
    world_geometry: WorldGeometry,
    match_seed: u64,
    world_tick: u64,
    world_tick_fraction: f32,
    camera_m: [f32; 2],
) -> ViewSea {
    let centre = Vector::new(camera_m[0], camera_m[1]);
    let environment = procedural_world_environment_interpolated(
        world_geometry,
        match_seed,
        world_tick,
        world_tick_fraction,
        centre,
    );
    ViewSea {
        forcing: environment.wave_forcing,
        orbital_displacement_m: game::sea_orbital_displacement_m(
            world_geometry,
            match_seed,
            world_tick,
            world_tick_fraction,
            centre,
            &environment.sea,
        )
        .to_array(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composed_input_predicts_the_same_intent_sent_to_the_server() {
        let mut client = MultiplayerClient::new();
        client.accept(ServerMessage::Welcome {
            player_id: "player".into(),
            match_seed: 42,
            world_geometry: WorldGeometry::default(),
        });
        client.accept(ServerMessage::Snapshot {
            tick: 1,
            controlled_boat_id: Some("player".into()),
            focus_m: [0.0, 0.0],
            players: None,
            boats: vec![BoatSnapshot {
                id: "player".into(),
                nickname: "Sailor".into(),
                health: 100.0,
                last_hit_tick: None,
                wreck: false,
                x: 0.0,
                y: 0.0,
                vx: 0.0,
                vy: 0.0,
                angle: 0.37,
                angular_velocity: 0.0,
                sail: 0.0,
                sail_angular_velocity: 0.0,
                rudder: 0.0,
                rudder_angular_velocity: 0.0,
                forward: Some(0.0),
                turn: Some(0.0),
                acknowledged_input: Some(0),
            }],
            removed_player_ids: Vec::new(),
            impacts: Vec::new(),
        });
        client.set_player_input(0.12, -0.21, 0.31, -0.47);
        let messages = client.take_inputs(TICK_SECONDS);
        let [ClientMessage::Input { forward, turn, .. }] = messages.as_slice() else {
            panic!("one fixed tick must emit one input");
        };
        let expected = MotionIntent {
            forward: f64::from(*forward),
            turn: f64::from(*turn),
        };
        assert_eq!(client.motion_intent, expected);
        assert_eq!(client.input_history.last().unwrap().intent, expected);
    }

    #[test]
    fn reconciliation_replays_local_and_remote_inputs_across_flow_directions() {
        let geometry = WorldGeometry::default();
        let seed = 7;
        let tick = 3600;
        let intent = MotionIntent {
            forward: 0.0,
            turn: 0.25,
        };
        for headway in [-2.0, 0.0, 2.0] {
            let snapshots = [0.0, 20.0]
                .into_iter()
                .enumerate()
                .map(|(index, x)| {
                    let position = PhysicsVector::new(x, 0.0);
                    let water = procedural_match_environment(geometry, seed, tick, position, 0.0)
                        .true_water_velocity_m_s;
                    BoatSnapshot {
                        id: format!("player-{index}"),
                        nickname: "Sailor".into(),
                        health: 100.0,
                        last_hit_tick: None,
                        wreck: false,
                        x,
                        y: 0.0,
                        vx: water.x + headway,
                        vy: water.y,
                        angle: 0.0,
                        angular_velocity: 0.0,
                        sail: 0.0,
                        sail_angular_velocity: 0.0,
                        rudder: 0.0,
                        rudder_angular_velocity: 0.0,
                        forward: Some(0.0),
                        turn: Some(0.25),
                        acknowledged_input: (index == 0).then_some(0),
                    }
                })
                .collect::<Vec<_>>();
            let mut reference = SharedSimulation::new_with_world_geometry(geometry);
            for snapshot in &snapshots {
                reference.add_boat(dinghy_parameters(), snapshot_motion(snapshot));
            }
            let initial = ServerMessage::Snapshot {
                tick,
                controlled_boat_id: Some("player-0".into()),
                focus_m: [0.0, 0.0],
                players: None,
                boats: snapshots,
                removed_player_ids: Vec::new(),
                impacts: Vec::new(),
            };
            let mut client = MultiplayerClient::new();
            client.accept(ServerMessage::Welcome {
                player_id: "player-0".into(),
                match_seed: seed,
                world_geometry: geometry,
            });
            client.accept(initial.clone());
            client.set_motion_intent(intent.forward as f32, intent.turn as f32);
            client.take_inputs(TICK_SECONDS);
            let advance_reference = |reference: &mut SharedSimulation, tick| {
                let mut environments = Vec::new();
                let mut targets = Vec::new();
                for index in 0..2 {
                    let motion = reference.motion(index);
                    let environment = procedural_match_environment(
                        geometry,
                        seed,
                        tick,
                        motion.position_m,
                        motion.angle_rad,
                    );
                    environments.push(environment);
                    targets.push(Some(sailor_targets(
                        dinghy_parameters(),
                        motion,
                        environment,
                        intent,
                    )));
                }
                reference.advance_controlled_with_environments(&environments, &targets);
            };
            advance_reference(&mut reference, tick);
            client.accept(initial);
            for index in 0..2 {
                assert_eq!(
                    client.predicted_motion(&format!("player-{index}")).unwrap(),
                    reference.motion(index)
                );
            }
            client.disconnect();
            client.take_inputs(TICK_SECONDS);
            let environments = (0..2)
                .map(|index| {
                    procedural_match_environment(
                        geometry,
                        seed,
                        tick + 1,
                        reference.motion(index).position_m,
                        reference.motion(index).angle_rad,
                    )
                })
                .collect::<Vec<_>>();
            let targets = [0, 1].map(|index| {
                Some(sailor_targets(
                    dinghy_parameters(),
                    reference.motion(index),
                    environments[index],
                    intent,
                ))
            });
            reference.advance_controlled_with_environments(&environments, &targets);
            assert_eq!(
                client.predicted_motion("player-0").unwrap(),
                reference.motion(0)
            );
        }
    }

    #[test]
    fn authoritative_motion_retains_sub_float_precision_in_prediction() {
        let expected = [
            16_384.000_123_456_f64,
            2_048.000_012_345,
            3.000_000_123,
            -4.000_000_321,
            0.500_000_012_3,
            0.100_000_001_23,
            0.200_000_012_3,
            -0.100_000_001_23,
            -0.300_000_012_3,
            0.200_000_001_23,
        ];
        let mut client = MultiplayerClient::new();
        client.accept(ServerMessage::Welcome {
            player_id: "player".into(),
            match_seed: 42,
            world_geometry: WorldGeometry::default(),
        });
        client.accept(ServerMessage::Snapshot {
            tick: 1,
            controlled_boat_id: Some("player".into()),
            focus_m: [0.0, 0.0],
            players: None,
            boats: vec![BoatSnapshot {
                id: "player".into(),
                nickname: "Sailor".into(),
                health: 100.0,
                last_hit_tick: None,
                wreck: false,
                x: expected[0],
                y: expected[1],
                vx: expected[2],
                vy: expected[3],
                angle: expected[4],
                angular_velocity: expected[5],
                sail: expected[6],
                sail_angular_velocity: expected[7],
                rudder: expected[8],
                rudder_angular_velocity: expected[9],
                forward: Some(0.0),
                turn: Some(0.0),
                acknowledged_input: Some(0),
            }],
            removed_player_ids: Vec::new(),
            impacts: Vec::new(),
        });
        let motion = client.predicted_motion("player").unwrap();
        let actual = [
            motion.position_m.x,
            motion.position_m.y,
            motion.velocity_m_s.x,
            motion.velocity_m_s.y,
            motion.angle_rad,
            motion.angular_velocity_rad_s,
            motion.sail_angle_rad,
            motion.sail_angular_velocity_rad_s,
            motion.rudder_angle_rad,
            motion.rudder_angular_velocity_rad_s,
        ];
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 1.0e-12);
        }
    }

    fn snapshot(tick: u64) -> ServerMessage {
        ServerMessage::Snapshot {
            tick,
            controlled_boat_id: None,
            focus_m: [0.0, 0.0],
            players: None,
            boats: Vec::new(),
            removed_player_ids: Vec::new(),
            impacts: Vec::new(),
        }
    }

    #[test]
    fn released_controls_are_sent_without_waiting_for_a_tick() {
        let mut client = MultiplayerClient::new();
        client.accept(ServerMessage::Welcome {
            player_id: "player".into(),
            match_seed: 42,
            world_geometry: WorldGeometry::default(),
        });
        client.accept(ServerMessage::Snapshot {
            tick: 1,
            controlled_boat_id: Some("player".into()),
            focus_m: [0.0, 0.0],
            players: None,
            boats: vec![BoatSnapshot {
                id: "player".into(),
                nickname: "Sailor".into(),
                health: 100.0,
                last_hit_tick: None,
                wreck: false,
                x: 0.0,
                y: 0.0,
                vx: 0.0,
                vy: 0.0,
                angle: 0.0,
                angular_velocity: 0.0,
                sail: 0.0,
                sail_angular_velocity: 0.0,
                rudder: 0.0,
                rudder_angular_velocity: 0.0,
                forward: Some(0.0),
                turn: Some(0.0),
                acknowledged_input: Some(0),
            }],
            removed_player_ids: Vec::new(),
            impacts: Vec::new(),
        });
        client.set_player_input(1.0, -1.0, 0.0, 0.0);

        let Some(ClientMessage::Input { forward, turn, .. }) = client.release_controls().pop()
        else {
            panic!("released controls must reach the server");
        };
        assert_eq!([forward, turn], [0.0, 0.0]);
    }

    #[test]
    fn a_new_boat_ends_watching_another_captain() {
        let mut client = MultiplayerClient::new();
        client.accept(ServerMessage::Welcome {
            player_id: "spectator".into(),
            match_seed: 42,
            world_geometry: WorldGeometry::default(),
        });
        client.accept(snapshot(1));
        client.select_spectator(Some("other".into()));
        client.update_viewport();

        let mut joined = snapshot(2);
        if let ServerMessage::Snapshot {
            controlled_boat_id,
            boats,
            ..
        } = &mut joined
        {
            *controlled_boat_id = Some("own".into());
            boats.push(BoatSnapshot {
                id: "own".into(),
                nickname: "Sailor".into(),
                health: 100.0,
                last_hit_tick: None,
                wreck: false,
                x: 0.0,
                y: 0.0,
                vx: 0.0,
                vy: 0.0,
                angle: 0.0,
                angular_velocity: 0.0,
                sail: 0.0,
                sail_angular_velocity: 0.0,
                rudder: 0.0,
                rudder_angular_velocity: 0.0,
                forward: None,
                turn: None,
                acknowledged_input: Some(0),
            });
        }
        client.accept(joined);

        assert!(matches!(
            client.update_viewport(),
            Some(ClientMessage::Viewport {
                spectator_target: None,
                ..
            })
        ));
    }

    #[test]
    fn roster_arrives_independently_of_newer_motion_and_rejects_stale_names() {
        let mut client = MultiplayerClient::new();
        client.accept(ServerMessage::Welcome {
            player_id: "spectator".into(),
            match_seed: 42,
            world_geometry: WorldGeometry::default(),
        });
        client.accept(snapshot(12));
        let mut roster = snapshot(10);
        let players = vec![protocol::PlayerSummary {
            id: "boat".into(),
            nickname: "Captain".into(),
        }];
        if let ServerMessage::Snapshot { players: field, .. } = &mut roster {
            *field = Some(players.clone());
        }
        client.accept(roster);
        assert_eq!(client.players(), players);
        assert_eq!(client.tick(), Some(12));
        let mut stale = snapshot(9);
        if let ServerMessage::Snapshot { players, .. } = &mut stale {
            *players = Some(Vec::new());
        }
        client.accept(stale);
        assert_eq!(client.players(), players);
    }

    #[test]
    fn pending_snapshot_keeps_the_highest_received_tick() {
        let mut pending = None;

        queue_latest_snapshot(&mut pending, snapshot(7));
        queue_latest_snapshot(&mut pending, snapshot(5));
        assert_eq!(pending, Some(snapshot(7)));

        queue_latest_snapshot(&mut pending, snapshot(9));
        assert_eq!(pending, Some(snapshot(9)));
    }

    #[test]
    fn snapshot_before_welcome_does_not_initialize_replication() {
        let mut client = MultiplayerClient::new();

        client.accept(snapshot(7));

        assert_eq!(client.tick(), None);
        assert_eq!(client.world_geometry(), None);
    }

    #[test]
    fn disconnected_client_ignores_late_welcome_and_snapshot() {
        let mut client = MultiplayerClient::new();
        client.accept(ServerMessage::Welcome {
            player_id: "player-1".to_owned(),
            match_seed: 42,
            world_geometry: WorldGeometry::default(),
        });
        client.disconnect();

        client.accept(snapshot(7));
        client.accept(ServerMessage::Welcome {
            player_id: "player-2".to_owned(),
            match_seed: 99,
            world_geometry: WorldGeometry::default(),
        });

        assert_eq!(client.tick(), None);
        assert_eq!(client.player_id(), None);
        assert_eq!(client.match_seed(), Some(42));
        assert_eq!(client.update_viewport(), None);
    }

    #[test]
    fn webtransport_url_uses_the_configured_server_port() {
        assert_eq!(
            webtransport_server_url("localhost", "?webtransportPort=9000", None, None).unwrap(),
            "https://localhost:9000/game",
        );
        assert_eq!(
            webtransport_server_url("localhost", "", None, None).unwrap(),
            "https://localhost:8765/game",
        );
        assert!(webtransport_server_url("localhost", "?webtransportPort=0", None, None).is_err());
    }

    #[test]
    fn webtransport_url_uses_the_deployed_backend_from_pages() {
        assert_eq!(
            webtransport_server_url(
                "player.github.io",
                "",
                Some("boats.example.com"),
                Some("443")
            )
            .unwrap(),
            "https://boats.example.com:443/game",
        );
        assert_eq!(
            webtransport_server_url("player.github.io", "", Some("boats.example.com"), None)
                .unwrap(),
            "https://boats.example.com:8765/game",
        );
        assert_eq!(
            webtransport_server_url(
                "localhost",
                "?webtransportPort=9000",
                Some("boats.example.com"),
                Some("443"),
            )
            .unwrap(),
            "https://boats.example.com:9000/game",
        );
    }

    #[test]
    fn webtransport_url_rejects_an_empty_deployment_host() {
        assert!(webtransport_server_url("player.github.io", "", Some(""), None).is_err());
    }

    #[test]
    fn disconnect_discards_a_queued_snapshot() {
        let mut client = MultiplayerClient::new();
        client.accept(ServerMessage::Welcome {
            player_id: "player-1".to_owned(),
            match_seed: 42,
            world_geometry: WorldGeometry::default(),
        });
        let mut pending = Some(snapshot(7));

        disconnect_and_clear_pending_snapshot(&mut client, &mut pending);

        assert_eq!(pending, None);
        assert_eq!(client.update_viewport(), None);
    }

    #[test]
    fn production_shader_exposes_only_the_game_interface() {
        let module = naga::front::wgsl::parse_str(SCENE_SHADER).unwrap();
        let entry_points: Vec<_> = module
            .entry_points
            .iter()
            .map(|entry| (entry.stage, entry.name.as_str()))
            .collect();
        assert_eq!(
            entry_points,
            [
                (naga::ShaderStage::Vertex, "vertex"),
                (naga::ShaderStage::Vertex, "vertex_scene"),
                (naga::ShaderStage::Fragment, "fragment_vision"),
                (naga::ShaderStage::Fragment, "fragment"),
                (naga::ShaderStage::Fragment, "fragment_illumination"),
            ],
        );
        assert!(module.global_variables.iter().all(|(_, variable)| {
            variable
                .binding
                .as_ref()
                .is_none_or(|binding| binding.group == 0)
        }));

        let occluder_fields = naga::front::wgsl::parse_str(OCCLUDER_FIELD_SHADER).unwrap();
        let occluder_entry_points: Vec<_> = occluder_fields
            .entry_points
            .iter()
            .map(|entry| (entry.stage, entry.name.as_str()))
            .collect();
        assert_eq!(
            occluder_entry_points,
            [
                (naga::ShaderStage::Compute, "generate_occluder_fields"),
                (naga::ShaderStage::Compute, "generate_wave_grid"),
            ],
        );

        let landform_horizons = naga::front::wgsl::parse_str(LANDFORM_HORIZON_SHADER).unwrap();
        let landform_horizon_entry_points: Vec<_> = landform_horizons
            .entry_points
            .iter()
            .map(|entry| (entry.stage, entry.name.as_str()))
            .collect();
        assert_eq!(
            landform_horizon_entry_points,
            [(naga::ShaderStage::Compute, "generate_landform_horizons")],
        );

        let terrain_cache = naga::front::wgsl::parse_str(TERRAIN_CACHE_SHADER).unwrap();
        let terrain_cache_entry_points: Vec<_> = terrain_cache
            .entry_points
            .iter()
            .map(|entry| (entry.stage, entry.name.as_str()))
            .collect();
        assert_eq!(
            terrain_cache_entry_points,
            [(naga::ShaderStage::Compute, "generate_terrain_cache")],
        );

        for source in [BAKED_SURFACE_SHADER, PLAYGROUND_BAKED_SURFACE_SHADER] {
            let baked_surface = naga::front::wgsl::parse_str(source).unwrap();
            let baked_surface_entry_points: Vec<_> = baked_surface
                .entry_points
                .iter()
                .map(|entry| (entry.stage, entry.name.as_str()))
                .collect();
            assert_eq!(
                baked_surface_entry_points,
                [(naga::ShaderStage::Compute, "generate_baked_surface")],
            );
        }
    }

    #[test]
    fn playground_shaders_expose_only_their_selected_interfaces() {
        let startup = naga::front::wgsl::parse_str(PLAYGROUND_STARTUP_SHADER).unwrap();
        let startup_entry_points: Vec<_> = startup
            .entry_points
            .iter()
            .map(|entry| (entry.stage, entry.name.as_str()))
            .collect();
        assert_eq!(
            startup_entry_points,
            [
                (naga::ShaderStage::Vertex, "vertex"),
                (naga::ShaderStage::Fragment, "fragment_playground_startup"),
            ],
        );

        let scene = naga::front::wgsl::parse_str(PLAYGROUND_SCENE_SHADER).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&scene)
        .unwrap();
        let scene_entry_points: Vec<_> = scene
            .entry_points
            .iter()
            .map(|entry| (entry.stage, entry.name.as_str()))
            .collect();
        assert_eq!(
            scene_entry_points,
            [
                (naga::ShaderStage::Vertex, "vertex"),
                (naga::ShaderStage::Fragment, "fragment_playground_vision"),
                (naga::ShaderStage::Fragment, "fragment_playground_scene"),
                (
                    naga::ShaderStage::Fragment,
                    "fragment_playground_neutral_scene"
                ),
                (
                    naga::ShaderStage::Fragment,
                    "fragment_playground_illumination"
                ),
            ],
        );

        let occluder_fields =
            naga::front::wgsl::parse_str(PLAYGROUND_OCCLUDER_FIELD_SHADER).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&occluder_fields)
        .unwrap();
        assert_eq!(occluder_fields.entry_points.len(), 2);

        let landform_horizons =
            naga::front::wgsl::parse_str(PLAYGROUND_LANDFORM_HORIZON_SHADER).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&landform_horizons)
        .unwrap();
        assert_eq!(landform_horizons.entry_points.len(), 1);

        let direct = naga::front::wgsl::parse_str(PLAYGROUND_DIRECT_SCENE_SHADER).unwrap();
        assert_eq!(direct.entry_points.len(), 4);

        for &name in diagnostics::DIAGNOSTIC_ENTRY_POINTS {
            let source = generated_playground_diagnostic_shader(name).unwrap();
            let diagnostic = naga::front::wgsl::parse_str(source).unwrap();
            let diagnostic_entry_points: Vec<_> = diagnostic
                .entry_points
                .iter()
                .map(|entry| (entry.stage, entry.name.as_str()))
                .collect();
            let fragment_name = format!("fragment_{name}");
            assert_eq!(
                diagnostic_entry_points,
                [
                    (naga::ShaderStage::Vertex, "vertex"),
                    (naga::ShaderStage::Fragment, fragment_name.as_str()),
                ],
            );
        }
    }

    #[test]
    fn multiplayer_input_history_keeps_only_replayable_commands() {
        let mut client = MultiplayerClient::new();
        client.accept(ServerMessage::Welcome {
            player_id: "player-1".to_owned(),
            match_seed: 42,
            world_geometry: WorldGeometry::default(),
        });

        client.accept(ServerMessage::Snapshot {
            tick: 1,
            controlled_boat_id: Some("player".into()),
            focus_m: [0.0, 0.0],
            players: None,
            boats: vec![BoatSnapshot {
                id: "player".into(),
                nickname: "Sailor".into(),
                health: 100.0,
                last_hit_tick: None,
                wreck: false,
                x: 0.0,
                y: 0.0,
                vx: 0.0,
                vy: 0.0,
                angle: 0.37,
                angular_velocity: 0.0,
                sail: 0.0,
                sail_angular_velocity: 0.0,
                rudder: 0.0,
                rudder_angular_velocity: 0.0,
                forward: Some(0.0),
                turn: Some(0.0),
                acknowledged_input: Some(0),
            }],
            removed_player_ids: Vec::new(),
            impacts: Vec::new(),
        });
        for _ in 0..10 {
            client.take_inputs(MAXIMUM_FRAME_SECONDS);
        }

        assert_eq!(client.input_history.len(), MAXIMUM_REPLAY_COMMANDS);
        assert_eq!(client.input_history[0].sequence, 121);
        assert_eq!(client.input_history[29].sequence, 150);

        // A frozen page sends no more than a frame's commands, but their numbers
        // go on with the time that has passed.
        let inputs = client.take_inputs(2.0);
        assert!(inputs.len() <= 16, "{} commands at once", inputs.len());
        let Some(ClientMessage::Input { sequence, .. }) = inputs.last() else {
            panic!("a long frame must emit commands");
        };
        assert!((269..=270).contains(sequence), "command {sequence}");
    }

    #[test]
    fn cloud_motion_advances_once_by_each_frame_interval() {
        let mut motion = ViewCloudMotion::default();
        let low_wind = Vector::new(2.0, -1.0);
        let upper_wind = Vector::new(-3.0, 4.0);

        motion.advance(0.5, low_wind, upper_wind);
        motion.advance(0.25, low_wind, upper_wind);

        assert_eq!(motion.low_offset_m, [1.5, -0.75]);
        assert_eq!(motion.upper_offset_m, [-2.25, 3.0]);
    }

    #[test]
    fn cloud_motion_preserves_the_double_precision_frame_interval() {
        let mut motion = ViewCloudMotion::default();
        let elapsed_seconds = 1.0_f64 / 60.0 + 1.0e-12;

        motion.advance(elapsed_seconds, Vector::new(1.0, 0.0), Vector::ZERO);

        assert_eq!(motion.low_offset_m[0], elapsed_seconds);
    }

    #[test]
    fn the_message_limit_fits_the_largest_match_snapshot() {
        let boat = BoatSnapshot {
            id: "player-18446744073709551615".to_owned(),
            nickname: "🛥".repeat(24),
            health: 100.0,
            last_hit_tick: Some(u64::MAX),
            wreck: true,
            x: f64::MAX,
            y: f64::MAX,
            vx: f64::MAX,
            vy: f64::MAX,
            angle: f64::MAX,
            angular_velocity: f64::MAX,
            sail: f64::MAX,
            sail_angular_velocity: f64::MAX,
            rudder: f64::MAX,
            rudder_angular_velocity: f64::MAX,
            forward: Some(1.0),
            turn: Some(1.0),
            acknowledged_input: Some(i64::MAX),
        };
        let boats: Vec<_> = (0..64)
            .map(|index| BoatSnapshot {
                id: format!("player-{}", u64::MAX - index),
                ..boat.clone()
            })
            .collect();
        let snapshot = ServerMessage::Snapshot {
            tick: u64::MAX,
            controlled_boat_id: Some(boats[0].id.clone()),
            focus_m: [f64::MAX; 2],
            players: Some(
                boats
                    .iter()
                    .map(|boat| protocol::PlayerSummary {
                        id: boat.id.clone(),
                        nickname: boat.nickname.clone(),
                    })
                    .collect(),
            ),
            boats,
            removed_player_ids: Vec::new(),
            impacts: vec![
                protocol::HullImpact {
                    id: u64::MAX,
                    tick: u64::MAX,
                    position_m: [f64::MAX; 2],
                    impulse_n_s: f32::MAX
                };
                16
            ],
        };
        let encoded = protocol::encode_server_message(&snapshot).unwrap();
        assert!(
            encoded.len() <= MAX_SERVER_MESSAGE_BYTES,
            "a snapshot of {} bytes",
            encoded.len()
        );
    }

    #[test]
    fn render_clock_keeps_fractional_progress_between_simulation_ticks() {
        let mut client = MultiplayerClient::new();
        client.accept(ServerMessage::Welcome {
            player_id: "player-1".to_owned(),
            match_seed: 42,
            world_geometry: WorldGeometry::default(),
        });
        client.accept(snapshot(0));

        client.take_inputs(TICK_SECONDS * 0.5);

        assert_eq!(client.render_clock(), Some((0, 0.5)));
    }

    #[test]
    fn render_clock_starts_with_the_first_authoritative_snapshot() {
        let mut client = MultiplayerClient::new();
        client.accept(ServerMessage::Welcome {
            player_id: "player-1".to_owned(),
            match_seed: 42,
            world_geometry: WorldGeometry::default(),
        });

        assert_eq!(client.render_clock(), None);
        client.accept(ServerMessage::Snapshot {
            tick: 900_000,
            controlled_boat_id: Some("player-1".into()),
            focus_m: [0.0, 0.0],
            players: None,
            boats: vec![BoatSnapshot {
                id: "player-1".to_owned(),
                nickname: "Sailor".into(),
                health: 100.0,
                last_hit_tick: None,
                wreck: false,
                x: 0.0,
                y: 0.0,
                vx: 0.0,
                vy: 0.0,
                angle: 0.0,
                angular_velocity: 0.0,
                sail: 0.0,
                sail_angular_velocity: 0.0,
                rudder: 0.0,
                rudder_angular_velocity: 0.0,
                forward: Some(0.0),
                turn: Some(0.0),
                acknowledged_input: Some(0),
            }],
            removed_player_ids: Vec::new(),
            impacts: Vec::new(),
        });
        assert_eq!(client.render_clock(), Some((900_000, 0.0)));
    }

    #[test]
    fn long_running_presentation_clock_keeps_subframe_resolution() {
        let mut client = MultiplayerClient::new();
        client.time_seconds = 1_000_000.0;

        client.take_inputs(1.0 / 120.0);

        assert!((client.time_seconds - (1_000_000.0 + 1.0 / 120.0)).abs() < 1.0e-9);
    }

    #[test]
    fn visual_pixel_footprint_follows_view_height_and_render_height() {
        assert_eq!(visual_pixel_footprint_m(480.0, 960), 0.5);
        assert_eq!(visual_pixel_footprint_m(480.0, 1), 480.0);
    }
}
