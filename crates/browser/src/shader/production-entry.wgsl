struct SceneFragment {
    @location(0) color: vec4<f32>,
    // What boats hide behind: `drawn_surface_height_m`.
    @location(1) surface_height_m: f32,
};

struct VisionSceneFragment {
    @location(0) color: vec4<f32>,
    @location(1) surface_height_m: f32,
    @location(2) auxiliary: vec4<f32>,
};

@fragment
fn fragment_vision(input: VertexOutput) -> VisionSceneFragment {
    let surface = initialize_production_surface(input);
    let color = final_scene_color(surface.input, surface.atmosphere, surface.circle_position);
    // Read after the scene, so the adapting field's taps are not held in
    // registers through it.
    let adaptation = field_adaptation(input.css_position_px);
    return VisionSceneFragment(
        vec4<f32>(tone_map_scene_color(color.rgb, adaptation, input.css_position_px), color.a),
        drawn_surface_height_m,
        vision_auxiliary(color.rgb, color.a),
    );
}

@fragment
fn fragment(input: VertexOutput) -> SceneFragment {
    let surface = initialize_production_surface(input);
    let color = final_scene_color(surface.input, surface.atmosphere, surface.circle_position);
    let adaptation = field_adaptation(input.css_position_px);
    return SceneFragment(
        vec4<f32>(encode_display_color(tone_map_scene_color(color.rgb, adaptation, input.css_position_px)), color.a),
        drawn_surface_height_m,
    );
}

// Scene light reaching the terrain, which the adapting field pools.
@fragment
fn fragment_illumination(input: VertexOutput) -> @location(0) vec4<f32> {
    let surface = initialize_production_surface(input);
    let illumination = scene_illumination(
        surface.input.world_position_m,
        surface.atmosphere,
        surface.circle_position,
    );
    return vec4<f32>(illumination + lantern_deck_irradiance(input.position.xy), 1.0);
}

struct ProductionSurfaceInput {
    input: VertexOutput,
    atmosphere: SurfaceAtmosphereSample,
    circle_position: vec4<f32>,
};

// Sets the per-pixel state that composing terrain at `input` reads: the
// terrain the drone camera sees through its sea-level point.
fn initialize_production_surface(input: VertexOutput) -> ProductionSurfaceInput {
    // Compromise: the terrain depth holds one copy of the world, so its lookup
    // wraps offsets to the nearest copy, and a view wider than the world
    // repeats and cuts leaning land at half a lap from its centre.
    let view_offset_m = camera_relative_position_m(input.world_position_m);
    let hit_scale = terrain_hit_scale(view_offset_m);
    surface_view_offset_m = (input.world_position_m - scene.camera_and_view_m.xy) * hit_scale;
    // Compromise: the footprint narrows with the hit's height but ignores its
    // slope, which spreads a pixel over more ground, so steep land is
    // filtered as if level.
    visual_pixel_footprint_m = scene.world_phases_and_pixel_footprint_m.w * hit_scale;
    tuning = production_tuning();
    landscape_visibility = vec4<f32>(1.0);
    material_micro_octaves = scene.material_micro_octaves;
    var periodic_input = input;
    periodic_input.world_position_m = canonical_world_position(
        scene.camera_and_view_m.xy + view_offset_m * hit_scale,
    );
    surface_position_m = periodic_input.world_position_m;
    let surface_circle_position = periodic_noise_circle_position_from_canonical(
        surface_position_m,
    );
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
    return ProductionSurfaceInput(periodic_input, surface_weather.atmosphere, surface_circle_position);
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
