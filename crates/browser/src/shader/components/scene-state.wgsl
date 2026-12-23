struct SceneUniforms {
    camera_and_view_m: vec4<f32>,
    // The drone camera's height above mean sea level, then its terrain
    // depth's near-plane scale (`DroneCamera::terrain_depth_near_scale`).
    drone_camera: vec4<f32>,
    // Air temperature's, upper air temperature's and water vapour's noise
    // times.
    scalar_field_noise_times: array<vec4<u32>, 3>,
    match_seed: vec2<u32>,
    world_size_m: vec2<f32>,
    inverse_world_size_m: vec2<f32>,
    css_view_height_px: f32,
    // `GraphicsQuality::material_micro_octaves`, a uniform rather than an
    // override constant so that changing tier compiles no pipeline.
    material_micro_octaves: u32,
    world_phases_and_pixel_footprint_m: vec4<f32>,
    pressure_noise_times: array<vec4<u32>, 4>,
    ocean_current_noise_time: vec4<u32>,
    seasonal_phase_factors: vec4<f32>,
    celestial_orbit_angles: vec4<f32>,
    celestial_orbit_light: vec4<f32>,
    view_cloud_motion_m: vec4<f32>,
    // Cumulus's, the deck's and cirrus's noise times for their first three
    // octaves (`cloud_noise_time_uniforms` in crates/browser/src/lib.rs).
    cloud_noise_times: array<array<vec4<u32>, 3>, 3>,
    // Seconds the adapting field adapts over this frame, the output peak, 1
    // for HDR output, then the vision noise phase.
    exposure_and_output: vec4<f32>,
    lightning_sources: array<vec4<f32>, 4>,
    environment_field_grid_m: vec4<f32>,
    environment_field_texels: vec4<u32>,
    cloud_weather_grid_m: vec4<f32>,
    cloud_weather_texels: vec4<u32>,
    // The shortest wavelength the Sun's and the Moon's cloud shadow grids
    // resolve, then 1 while the Moon's grid is evaluated, else 0.
    cloud_shadow_grids: vec4<f32>,
    occluder_field_grid_m: array<vec4<f32>, OCCLUDER_FIELD_LAYERS>,
    occluder_field_texels: array<vec4<u32>, OCCLUDER_FIELD_LAYERS>,
    // The wave grid's first texel centre relative to the camera and its
    // spacing, then its texels and the bands it holds.
    wave_grid_m: vec4<f32>,
    wave_grid_texels: vec4<u32>,
    terrain_cache_grid_m: vec4<f32>,
    terrain_cache_texels: vec4<u32>,
    terrain_cache_level: vec4<u32>,
    baked_surface_grid_m: vec4<f32>,
    baked_surface_texels: vec4<u32>,
    baked_surface_level: vec4<u32>,
    baked_surface_other_grid_m: vec4<f32>,
    baked_surface_other_texels: vec4<u32>,
    // The background swell's clock (`SwellClock` in crates/game/src/ocean.rs)
    // and climate knots (`swell_climate_knots`), then each table band's
    // direction rotation, four to a row, then the wave table by band and
    // direction: wave-number vector, its length, and phase at the view centre.
    ocean_swell_clock: vec4<f32>,
    ocean_swell_knots: array<vec4<f32>, 30>,
    ocean_wave_band_rotations: array<vec4<f32>, WAVE_BAND_ROTATION_ROWS>,
    ocean_wave_table: array<vec4<f32>, WAVE_TABLE_MODES>,
};

// Keep synchronized with the wave table in crates/game/src/ocean.rs.
const WAVE_BANDS_PER_OCTAVE: f32 = 2.0;
const WAVE_BAND_COUNT: i32 = 26;
const WAVE_BAND_ROTATION_ROWS: u32 = 7u;
const WAVE_DIRECTIONS: u32 = 16u;
const WAVE_TABLE_MODES: u32 = 416u;
// 2π / 4096 m.
const WAVE_LOWEST_WAVENUMBER_PER_M: f32 = 0.0015339808;
const WAVE_VISITED_BANDS: u32 = 8u;
const WAVE_VISITED_DIRECTIONS: u32 = 6u;
// The wind sea's modes span these multiples of its peak wavenumber.
const WAVE_GAMEPLAY_WINDOW = vec2<f32>(0.36, 3.0);

// Keep synchronized with OCCLUDER_FIELD_LAYERS in field_grids.rs.
const OCCLUDER_FIELD_LAYERS: u32 = 5u;
// Keep the layer order synchronized with OCCLUDER_FIELD_LAYERS in field_grids.rs.
// Cloud shadow texels on their plane along the Sun, then the Moon.
const CLOUD_SHADOW_FIELD: u32 = 0u;
const LANDFORM_FIELD: u32 = 2u;
// Sun, then Moon.
const LANDFORM_HORIZON_FIELD: u32 = 3u;
// The wave grid's three layers follow the occluder layers in their texture.
const WAVE_GRID_FIELD: u32 = OCCLUDER_FIELD_LAYERS;

struct SceneTuning {
    // Relief and shadow visibility, high-light reach, then padding.
    landform_lighting: vec4<f32>,
    // Visibility, then padding.
    cloud_shadows: vec4<f32>,
};


struct RegionalCloudDrivers {
    relative_humidity: f32,
    condensation: f32,
    // The deck's cover and optical depth.
    deck_cover: f32,
    deck_optical_thickness: f32,
    // Cover of the boundary layer's stratus, which joins the deck in the
    // regional canopy.
    stratus_cover: f32,
};

struct CloudWeatherSample {
    relative_humidity: f32,
    condensation_level_m: f32,
    instability: f32,
    lift: f32,
    ascent_m: f32,
    low_coverage: f32,
    // Low cover of surface air that afternoon thermals over land lift.
    thermal_coverage: f32,
    rain: f32,
    // Carried for the water's rain rings: evaluating the weather's air there
    // kept its terms alive through the water's wave sum, raising the forced
    // scene shader's register use enough to cost it occupancy.
    liquid_precipitation_share: f32,
    stratiform: f32,
    // Convection that afternoon heating of land and warming of the air by
    // warmer water drive, each from 0 to 1, and the land share beneath.
    land_convection: f32,
    sea_convection: f32,
    land_fraction: f32,
    regional: RegionalCloudDrivers,
};

@group(0) @binding(0)
var<uniform> scene: SceneUniforms;


// Keep synchronized with `TERRAIN_ELEVATION_SCALE` in crates/game/src/lib.rs.
const TERRAIN_ELEVATION_SCALE: f32 = 3.0;
// The land density at sea level, as in crates/game/src/lib.rs.
const SHORELINE_LAND_DENSITY: f32 = 0.27;
const TERRAIN_CLIFF_SLOPE: f32 = 0.08;
override LANDFORM_SHADOW_REACH_M: f32 = 320.0;
// Lab-only worst-case timing: evaluate work that conditions normally skip, then
// select the same result. False folds away when pipelines are compiled.
override EVALUATE_ALL_BRANCHES: bool = false;
// Lab-only comparison: true thins ground cloud shadows between light heights
// 0.22 and 0.04 and holds landform shadows to 70% of their strength over the
// high-light reach at every light height.
override LEGACY_SHADOW_LOOK: bool = false;

// Entry points initialize private state so shared rendering functions work with
// either production overrides or the playground tuning uniform.
var<private> tuning: SceneTuning;
// The micro-relief field's octaves evaluated, of its six: scene entry points
// take the graphics tier's from `scene`. Entry points that don't set it, such
// as the bake, keep all six.
var<private> material_micro_octaves: u32 = 6u;
var<private> landscape_visibility: vec4<f32>;
var<private> sun_light_direction: vec3<f32>;
var<private> geocentric_moon_light_direction: vec3<f32>;
var<private> lunar_penumbra_fraction: f32;
var<private> lunar_umbra_fraction: f32;
var<private> local_aerosol_optical_depth: f32;
var<private> regional_aerosol_optical_depth: f32;
var<private> visual_pixel_footprint_m: f32;
var<private> surface_position_m: vec2<f32>;
// The offset from the view centre at which the pixel's eye ray meets the
// surface, unwrapped, so a copy of the world a wide view repeats is seen from
// where it lies on screen.
var<private> surface_view_offset_m: vec2<f32>;
var<private> surface_tidal_range_m: f32;
var<private> surface_tidal_phase_offset: f32;
var<private> surface_cloud_weather: CloudWeatherSample;
// The height above mean sea level of the surface a pixel shows: its ground,
// or the drawn waves of the water over it. Compromises: the ground is the
// detailed terrain where the eye ray meets the broad landform, the parallax
// the picture takes; and the waves take the still water's parallax, which
// misplaces them by their height times the eye ray's slope, 0.14 of it at
// the corners of a 240 m view. A pixel showing no surface keeps the lowest
// height, which hides nothing.
// Keep synchronized with `SURFACE_HEIGHT_CLEAR` in boat_sprites.rs.
var<private> drawn_surface_height_m: f32 = -65504.0;
// Luminance of the lanterns' part of `scene_illumination`.
var<private> lantern_illumination: f32;

const PI: f32 = 3.141592653589793;
const TAU: f32 = 6.283185307179586;
const CELESTIAL_DISC_ANGULAR_RADIUS_RAD: f32 = 0.00465;
const MOON_ANGULAR_RADIUS_RAD: f32 = 0.00452;
const LUNAR_DISTANCE_PLANET_RADII: f32 = 60.3;
// Above every shadow receiver; keep synchronized with field_grids.rs.
const CLOUD_SHADOW_PLANE_HEIGHT_M: f32 = 900.0;
const WEATHER_CANOPY_HEIGHT_M: f32 = 3600.0;
const TERRAIN_CLUSTER_CIRCLE_OCTAVE_COUNT: u32 = 3u;
const TERRAIN_ISLAND_CIRCLE_OCTAVE_COUNT: u32 = 3u;
const TERRAIN_REGIONAL_CIRCLE_OCTAVE_COUNT: u32 = 3u;
const FINE_TERRAIN_CIRCLE_OCTAVE_COUNT: u32 = 0u;
// Each seeded noise field owns sixteen octave streams; distinct identifiers give
// every field and octave an independent lattice. Keep the fields `game` also
// samples synchronized with crates/game/src/lib.rs.
const TERRAIN_CLUSTER_NOISE_FIELD: u32 = 1u;
const TERRAIN_ISLAND_NOISE_FIELD: u32 = 2u;
const TERRAIN_RUGGEDNESS_NOISE_FIELD: u32 = 3u;
const TERRAIN_COASTAL_SUBSTRATE_NOISE_FIELD: u32 = 4u;
const TERRAIN_LAND_RELIEF_NOISE_FIELD: u32 = 5u;
const TERRAIN_LAND_MICRO_RELIEF_NOISE_FIELD: u32 = 6u;
const TERRAIN_SHOAL_NOISE_FIELD: u32 = 7u;
const TERRAIN_REEF_NOISE_FIELD: u32 = 8u;
const TERRAIN_OUTER_REEF_NOISE_FIELD: u32 = 9u;
const TIDE_RESPONSE_NOISE_FIELD: u32 = 10u;
const TIDE_LAG_NOISE_FIELD: u32 = 11u;
const SURFACE_AIR_TEMPERATURE_NOISE_FIELD: u32 = 12u;
const AIR_TEMPERATURE_500_HPA_NOISE_FIELD: u32 = 13u;
const WATER_VAPOR_NOISE_FIELD: u32 = 14u;
const OCEAN_CURRENT_NOISE_FIELD: u32 = 15u;
const PRESSURE_BAND_NOISE_FIELDS = array<u32, 4>(16u, 17u, 18u, 19u);
const ROCK_GEOLOGY_NOISE_FIELD: u32 = 20u;
const ROCK_SURFACE_HEIGHT_NOISE_FIELD: u32 = 21u;
const MATERIAL_MICRO_RELIEF_NOISE_FIELD: u32 = 22u;
const ICE_FINE_NOISE_FIELD: u32 = 23u;
const FLOE_WARP_NOISE_FIELD: u32 = 24u;
const SEA_ICE_FINE_NOISE_FIELD: u32 = 25u;
const FLOE_CRACK_NOISE_FIELD: u32 = 26u;
const VEGETATION_NOISE_FIELD: u32 = 27u;
const CANOPY_DETAIL_NOISE_FIELD: u32 = 28u;
const LAND_SURFACE_NOISE_FIELD: u32 = 29u;
const SEA_ICE_POND_NOISE_FIELD: u32 = 30u;
const DECORATIVE_WATER_NOISE_FIELD: u32 = 31u;
const CUMULUS_NOISE_FIELD: u32 = 32u;
const DECK_NOISE_FIELD: u32 = 33u;
const CIRRUS_NOISE_FIELD: u32 = 34u;
const SAND_RIPPLE_NOISE_FIELD: u32 = 35u;
const SEA_ICE_BRASH_NOISE_FIELD: u32 = 36u;
const TERRAIN_VALLEY_NOISE_FIELD: u32 = 37u;
const TERRAIN_GULLY_NOISE_FIELD: u32 = 38u;
// Keep this CC0 OpenSimplex2 gradient order synchronized with `game` so CPU and
// WGSL hashes select the same direction for authoritative terrain.
const SIMPLEX_GRADIENT_DIRECTIONS = array<vec2<f32>, 24>(
    vec2<f32>(0.9914449, 0.1305262),
    vec2<f32>(0.9238795, 0.3826834),
    vec2<f32>(0.7933533, 0.6087614),
    vec2<f32>(0.6087614, 0.7933533),
    vec2<f32>(0.3826834, 0.9238795),
    vec2<f32>(0.1305262, 0.9914449),
    vec2<f32>(-0.1305262, 0.9914449),
    vec2<f32>(-0.3826834, 0.9238795),
    vec2<f32>(-0.6087614, 0.7933533),
    vec2<f32>(-0.7933533, 0.6087614),
    vec2<f32>(-0.9238795, 0.3826834),
    vec2<f32>(-0.9914449, 0.1305262),
    vec2<f32>(-0.9914449, -0.1305262),
    vec2<f32>(-0.9238795, -0.3826834),
    vec2<f32>(-0.7933533, -0.6087614),
    vec2<f32>(-0.6087614, -0.7933533),
    vec2<f32>(-0.3826834, -0.9238795),
    vec2<f32>(-0.1305262, -0.9914449),
    vec2<f32>(0.1305262, -0.9914449),
    vec2<f32>(0.3826834, -0.9238795),
    vec2<f32>(0.6087614, -0.7933533),
    vec2<f32>(0.7933533, -0.6087614),
    vec2<f32>(0.9238795, -0.3826834),
    vec2<f32>(0.9914449, -0.1305262),
);
