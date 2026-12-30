struct SceneFragment {
    @location(0) color: vec4<f32>,
    // What boats hide behind: `drawn_surface_height_m`.
    @location(1) surface_height_m: f32,
    @location(2) auxiliary: vec4<f32>,
};

// The weather and the light at sea level cost a pixel much of its work, so the
// scene's mesh evaluates them at its corners and pixels interpolate them. The
// corners divide the environment grid's cells and keep their places in the
// world as the camera moves. In all but wide views they stand close enough to
// follow the steepest change, the air clearing within tens of metres of where
// the deck starts to rain. High land stands away from where its line of sight
// meets the sea, so a corner takes the weather and light where its own line of
// sight ends.
// Compromise: the sea in a cell that high land leans into takes some of that
// land's.
struct SceneVertex {
    @builtin(position) position: vec4<f32>,
    // World position, then position in CSS pixels, as `VertexOutput` has them.
    @location(0) place: vec4<f32>,
    // `sun_light_direction`, then rain.
    @location(1) sun: vec4<f32>,
    // `geocentric_moon_light_direction`, then the liquid share of precipitation.
    @location(2) moon: vec4<f32>,
    // The tide's response and lag, then the pressure gradient.
    @location(3) tide_and_pressure: vec4<f32>,
    // Temperature anomaly, water vapour, local aerosol depth, regional relative
    // humidity.
    @location(4) air: vec4<f32>,
    // Seasonal latitude factor, annual mean, seasonal range, diurnal range.
    @location(5) climate: vec4<f32>,
    // Diurnal temperature factor, then `RegionalCloudDrivers`' deck cover, deck
    // depth and stratus cover.
    @location(6) canopy_drivers: vec4<f32>,
    // `AtmosphericAmbientLight`, in the order of its fields but for the clear
    // sky's visible part, which follows from the canopy's cover.
    @location(7) clear_sky: vec4<f32>,
    @location(8) canopy: vec4<f32>,
    @location(9) canopy_scattered: vec4<f32>,
    @location(10) source_shares: vec4<f32>,
    @location(11) split: vec4<f32>,
    // The Sun's colour, then `VertexOutput.pixel_footprint_m`.
    @location(12) sun_color: vec4<f32>,
    // The Moon's colour, then `VertexOutput.veiled`.
    @location(13) moon_color: vec4<f32>,
};

// The light at sea level at the pixel.
var<private> sea_level_light: SurfaceLight;

// A triangle strip along each row of cells, one instance each. Rows of the
// second and third pictures `view_vertex` draws start at `PICTURE_ROW` and twice
// that.
// Keep synchronized with `FieldGrids::scene_strips` in field_grids.rs.
const PICTURE_ROW: u32 = 65536u;

// Cells along each side of an environment grid texel. Wide views get larger
// cells, because their many corners would cost more than their pixels save.
// Keep synchronized with `FieldGrids::scene_strips` in field_grids.rs.
fn cells_per_texel(view_height_m: f32, texel_m: f32) -> f32 {
    if view_height_m <= 16.0 * texel_m { return 4.0; }
    if view_height_m <= 32.0 * texel_m { return 2.0; }
    return 1.0;
}

@vertex
fn vertex_scene(
    @builtin(vertex_index) index: u32,
    @builtin(instance_index) instance: u32,
) -> SceneVertex {
    let view_m = scene.camera_and_view_m.zw;
    let grid = scene.environment_field_grid_m;
    let cell_m = grid.zw / cells_per_texel(view_m.y, grid.w);
    let first = floor((-0.5 * view_m - grid.xy) / cell_m);
    let corner = vec2<f32>(vec2<u32>(index / 2u, instance % PICTURE_ROW + index % 2u));
    let offset_m = grid.xy + (first + corner) * cell_m;
    let base = view_vertex(
        VertexInput(2.0 * offset_m / view_m, vec3<f32>(0.0), 1.0),
        instance / PICTURE_ROW,
    );
    _ = place_production_surface(base);
    let atmosphere = initialize_production_weather();
    let weather = surface_cloud_weather;
    let climate = atmosphere.climate;
    let ambient = sea_level_light.ambient;
    return SceneVertex(
        base.position,
        vec4<f32>(base.world_position_m, base.css_position_px),
        vec4<f32>(sun_light_direction, weather.rain),
        vec4<f32>(geocentric_moon_light_direction, weather.liquid_precipitation_share),
        vec4<f32>(
            surface_tide_sample.response.value,
            surface_tide_sample.lag.value,
            atmosphere.pressure.gradient_m_s,
        ),
        vec4<f32>(
            atmosphere.temperature_anomaly.value,
            atmosphere.water_vapor_g_kg,
            local_aerosol_optical_depth,
            weather.regional.relative_humidity,
        ),
        vec4<f32>(
            climate.seasonal_latitude_factor,
            climate.annual_mean_air_temperature_c,
            climate.seasonal_temperature_range_c,
            climate.diurnal_temperature_range_c,
        ),
        vec4<f32>(
            climate.diurnal_temperature_factor,
            weather.regional.deck_cover,
            weather.regional.deck_optical_thickness,
            weather.regional.stratus_cover,
        ),
        vec4<f32>(ambient.clear_sky_light, ambient.split.diffuse_share),
        vec4<f32>(ambient.canopy, ambient.beam_transmittance.x),
        vec4<f32>(ambient.canopy_scattered, ambient.beam_transmittance.y),
        vec4<f32>(ambient.clear_sky_source_shares, ambient.canopy_scattered_beams),
        vec4<f32>(ambient.split.direct, ambient.split.normal),
        vec4<f32>(sea_level_light.sun_color, base.pixel_footprint_m),
        vec4<f32>(sea_level_light.moon_color, base.veiled),
    );
}

@fragment
fn fragment_vision(input: SceneVertex) -> SceneFragment {
    let css_position_px = input.place.zw;
    let placed = place_scene_vertex(input);
    let atmosphere = interpolated_weather(input);
    // One program draws the light alone too: a second one would hold almost all
    // of this one again and lengthen every start by seconds.
    let illumination = placed.veiled < 0.0;
    var color = final_scene_color(
        placed,
        atmosphere,
        periodic_noise_circle_position_from_canonical(surface_position_m),
        illumination,
    );
    if illumination {
        let fragment = illumination_fragment(placed, atmosphere, color.rgb);
        return SceneFragment(
            fragment.light + vec4<f32>(0.0, 0.0, 0.0, scene.fog_reflectance),
            fragment.lanterns,
            fragment.air,
        );
    }
    color = vec4<f32>(mix(color.rgb, seen_through_air(color.rgb, css_position_px), placed.veiled), color.a);
    // Read after the scene, so the adapting field's taps are not held in
    // registers through it.
    let adaptation = field_adaptation(css_position_px);
    return SceneFragment(
        vec4<f32>(tone_map_scene_color(color.rgb, adaptation, css_position_px), color.a),
        drawn_surface_height_m,
        vision_auxiliary(color.rgb, color.a),
    );
}

@fragment
fn fragment(input: SceneVertex) -> SceneFragment {
    let css_position_px = input.place.zw;
    let color = production_scene_color(input);
    let adaptation = field_adaptation(css_position_px);
    return SceneFragment(
        vec4<f32>(encode_display_color(tone_map_scene_color(color.rgb, adaptation, css_position_px)), color.a),
        drawn_surface_height_m,
        vision_auxiliary(color.rgb, color.a),
    );
}

fn place_scene_vertex(vertex: SceneVertex) -> VertexOutput {
    return place_production_surface(VertexOutput(
        vertex.position,
        vec3<f32>(0.0),
        vertex.place.xy,
        1.0,
        vertex.place.zw,
        vertex.sun_color.w,
        vertex.moon_color.w,
    ));
}

fn production_scene_color(vertex: SceneVertex) -> vec4<f32> {
    let input = place_scene_vertex(vertex);
    let atmosphere = interpolated_weather(vertex);
    let color = final_scene_color(
        input,
        atmosphere,
        periodic_noise_circle_position_from_canonical(surface_position_m),
        false,
    );
    let seen = seen_through_air(color.rgb, input.css_position_px);
    return vec4<f32>(mix(color.rgb, seen, input.veiled), color.a);
}

// Sets what `initialize_production_weather` does from the mesh's corners.
fn interpolated_weather(vertex: SceneVertex) -> SurfaceAtmosphereSample {
    var atmosphere: SurfaceAtmosphereSample;
    atmosphere.pressure.gradient_m_s = vertex.tide_and_pressure.zw;
    atmosphere.temperature_anomaly.value = vertex.air.x;
    atmosphere.water_vapor_g_kg = vertex.air.y;
    // The solar phase jumps where it wraps, so it is not interpolated.
    atmosphere.climate = SurfaceClimateSample(
        surface_latitude_degrees_at(surface_position_m),
        vertex.climate.x,
        vertex.climate.y,
        vertex.climate.z,
        vertex.climate.w,
        surface_local_solar_phase(),
        vertex.canopy_drivers.x,
    );
    surface_cloud_weather.rain = vertex.sun.w;
    surface_cloud_weather.liquid_precipitation_share = vertex.moon.w;
    surface_cloud_weather.regional.relative_humidity = vertex.air.w;
    surface_cloud_weather.regional.deck_cover = vertex.canopy_drivers.y;
    surface_cloud_weather.regional.deck_optical_thickness = vertex.canopy_drivers.z;
    surface_cloud_weather.regional.stratus_cover = vertex.canopy_drivers.w;
    var tide: SurfaceTideSample;
    tide.response.value = vertex.tide_and_pressure.x;
    tide.lag.value = vertex.tide_and_pressure.y;
    initialize_surface_tide_from_sample(tide);
    sun_light_direction = vertex.sun.xyz;
    geocentric_moon_light_direction = vertex.moon.xyz;
    lunar_penumbra_fraction = scene.celestial_orbit_light.y;
    lunar_umbra_fraction = scene.celestial_orbit_light.z;
    local_aerosol_optical_depth = vertex.air.z;
    // It falls within tens of metres of where the deck starts to rain, so land
    // takes it from its smoother causes.
    regional_aerosol_optical_depth = regional_aerosol_optical_depth_at(surface_cloud_weather.regional);
    let clear_sky_fraction = 1.0 - regional_canopy_conditions(surface_cloud_weather).sky_fraction;
    sea_level_light = SurfaceLight(
        AtmosphericAmbientLight(
            vertex.clear_sky.xyz,
            clear_sky_fraction * vertex.clear_sky.xyz,
            vertex.source_shares.xy,
            vertex.canopy.xyz,
            vertex.canopy_scattered.xyz,
            vertex.source_shares.zw,
            CelestialLightSplit(vertex.split.xy, vertex.split.zw, vertex.clear_sky.w),
            vec2<f32>(vertex.canopy.w, vertex.canopy_scattered.w),
        ),
        vertex.sun_color.xyz,
        vertex.moon_color.xyz,
    );
    return atmosphere;
}

// Water takes the light at sea level. Land has its own at its height, which
// the Sun reaches earlier and leaves later.
fn scene_surface_light(
    is_land: bool,
    canopy: RegionalCanopyConditions,
    receiver: CelestialReceiverLight,
) -> SurfaceLight {
    var light = sea_level_light;
    if is_land || EVALUATE_ALL_BRANCHES {
        let land_light = surface_light_at(canopy, receiver);
        if is_land {
            light = land_light;
        }
    }
    return light;
}

// Sets the per-pixel state that composing terrain at `input` reads, except for
// the weather and light: the terrain the drone camera sees through its
// sea-level point.
fn place_production_surface(input: VertexOutput) -> VertexOutput {
    // Compromise: the terrain depth holds one copy of the world, so its lookup
    // wraps offsets to the nearest copy, and a view wider than the world
    // repeats and cuts leaning land at half a lap from its centre.
    let view_offset_m = camera_relative_position_m(input.world_position_m);
    let hit_scale = terrain_hit_scale(view_offset_m);
    surface_view_offset_m = (input.world_position_m - scene.camera_and_view_m.xy) * hit_scale;
    // Compromise: the footprint narrows with the hit's height but ignores its
    // slope, which spreads a pixel over more ground, so steep land is
    // filtered as if level.
    visual_pixel_footprint_m = input.pixel_footprint_m * hit_scale;
    tuning = production_tuning();
    landscape_visibility = vec4<f32>(1.0);
    var periodic_input = input;
    periodic_input.world_position_m = canonical_world_position(
        scene.camera_and_view_m.xy + view_offset_m * hit_scale,
    );
    surface_position_m = periodic_input.world_position_m;
    return periodic_input;
}

// Sets the weather and light at `surface_position_m`.
fn initialize_production_weather() -> SurfaceAtmosphereSample {
    let fields = environment_field_sample(surface_position_m);
    let surface_weather = cloud_weather_field_from_environment_fields(
        surface_position_m,
        fields,
    );
    surface_cloud_weather = surface_weather.weather;
    initialize_surface_tide_from_sample(fields.tide);
    initialize_celestial_lighting();
    local_aerosol_optical_depth = local_aerosol_optical_depth_at(surface_cloud_weather);
    regional_aerosol_optical_depth = regional_aerosol_optical_depth_at(surface_cloud_weather.regional);
    sea_level_light = surface_light_at(
        regional_canopy_conditions(surface_cloud_weather),
        celestial_receiver_light_at_height(0.0),
    );
    return surface_weather.atmosphere;
}

fn environment_feature_visibility() -> vec4<f32> {
    return vec4<f32>(1.0);
}

fn material_feature_visibility() -> vec4<f32> {
    return vec4<f32>(1.0);
}

fn effect_feature_visibility() -> vec4<f32> {
    return vec4<f32>(1.0);
}

fn lighting_feature_visibility() -> vec4<f32> {
    return vec4<f32>(1.0);
}

fn direct_light_visibility() -> vec2<f32> {
    return vec2<f32>(1.0);
}

fn fragment_layer_visibility() -> vec4<f32> {
    return vec4<f32>(1.0);
}

fn air_visibility() -> f32 {
    return 1.0;
}

fn fragment_light_visibility() -> vec4<f32> {
    return vec4<f32>(1.0);
}

fn land_material_color_visibility() -> vec4<f32> {
    return vec4<f32>(1.0);
}

fn solid_material_color_visibility() -> vec4<f32> {
    return vec4<f32>(1.0);
}

fn water_material_color_visibility() -> vec3<f32> {
    return vec3<f32>(1.0);
}
