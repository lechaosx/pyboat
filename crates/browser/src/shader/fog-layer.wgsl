// The fog below the camera, drawn into the picture of cloud-layer.wgsl.

struct FogOctave {
    // `FogOctave` in crates/game/src/fog.rs.
    ages_s: vec2<f32>,
    weights: vec2<f32>,
    keys: vec2<u32>,
    wavelength_m: f32,
    amplitude: f32,
};
@group(1) @binding(1) var<uniform> fog_octaves: array<FogOctave, 8>;

// Keep synchronized with crates/game/src/fog.rs.
const FOG_PATCH_OCTAVES: u32 = 2u;
const STIRRED_WARMING_C_PER_M2_S2: f32 = 0.0025;
// How far an octave of wisps folds the finer ones, per square of its wavelength.
const FOG_FOLD: f32 = 0.008;
// The weather is even enough for these cells of the view.
// Compromise: in views of several kilometres they blur the weather's edges.
const FOG_CELLS: vec2<u32> = vec2<u32>(16u, 9u);

struct FogLayer {
    // The air's water above saturation, in spreads of the cloud scheme.
    excess: f32,
    // The top over an excess of one spread, and the optical depth.
    top_m: f32,
    optical_depth: f32,
};

fn fog_layer(atmosphere: SurfaceAtmosphereSample, wind_m_s: vec2<f32>) -> FogLayer {
    let temperature_c = weather_air_temperature_c_from_atmosphere(
        atmosphere.temperature_anomaly.value,
        atmosphere.climate,
    ) + STIRRED_WARMING_C_PER_M2_S2 * dot(wind_m_s, wind_m_s);
    let parcel = parcel_condensation(temperature_c, SEA_LEVEL_PRESSURE_HPA);
    let temperature_k = temperature_c + 273.15;
    let spread = 1.0 - SURFACE_CRITICAL_RELATIVE_HUMIDITY;
    let top_m = spread / (parcel.saturation_growth_per_c * DRY_ADIABATIC_LAPSE_RATE_C_PER_M
        - 1.0 / (DRY_AIR_SCALE_HEIGHT_M_PER_K * temperature_k));
    let water_kg_m3 = 1.0e-3 * parcel.latent_heating_factor * spread * parcel.saturation_g_kg
        * 100.0 * SEA_LEVEL_PRESSURE_HPA / (DRY_AIR_GAS_CONSTANT_J_KG_K * temperature_k);
    let inverse_radius_per_m = parcel.liquid_share / 10.0e-6
        + (1.0 - parcel.liquid_share) / 30.0e-6;
    return FogLayer(
        (atmosphere.water_vapor_g_kg - parcel.saturation_g_kg) / (spread * parcel.saturation_g_kg),
        top_m,
        1.5 * 1.5 * water_kg_m3 * top_m * inverse_radius_per_m / WATER_DENSITY_KG_M3,
    );
}

// The share of the scene that fog of this optical depth covers, and how white
// it is, of the light on it. Keep synchronized with `fog_cover` in
// crates/browser/src/fog.rs.
//
// Compromise: a real bank hides a boat altogether, and under a low Sun even
// thin fog outshines what lies below. So that boats and coasts close by stay
// findable, the cover saturates, all light takes the mean path of diffuse light,
// 1.66 times the depth, and what is covered shows no brighter than white.
fn fog_cover(optical_depth: f32) -> vec2<f32> {
    let depth = max(optical_depth, 1e-6);
    let cover = 1.0 - exp(-depth / (1.0 + depth / 0.7));
    let reflectance = two_stream_reflectance((1.0 - CLOUD_ASYMMETRY) * 1.66 * depth);
    return vec2<f32>(cover, 1.0 - exp(-reflectance / cover));
}

struct FogVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) offset_m: vec2<f32>,
    @location(1) @interpolate(linear) css_position_px: vec2<f32>,
    @location(2) wind_m_s: vec2<f32>,
    // `FogLayer`.
    @location(3) layer: vec3<f32>,
    @location(4) ground_albedo: f32,
};

@vertex
fn vertex_fog(@builtin(vertex_index) index: u32) -> FogVertex {
    let cell = vec2<u32>(index / 6u % FOG_CELLS.x, index / 6u / FOG_CELLS.x);
    let clip = (2.0 * vec2<f32>(cell) + 1.0 + shred_corner(index % 6u)) / vec2<f32>(FOG_CELLS) - 1.0;
    let offset_m = 0.5 * clip * scene.camera_and_view_m.zw;
    let position_m = canonical_world_position(scene.camera_and_view_m.xy + offset_m);
    let atmosphere = surface_atmosphere_sample_from_noise(
        position_m,
        environment_field_sample(position_m).atmosphere,
    );
    let wind_m_s = resolved_surface_wind_m_s_from_pressure(position_m, atmosphere.pressure);
    let layer = fog_layer(atmosphere, wind_m_s);
    return FogVertex(
        vec4<f32>(clip, 0.0, 1.0),
        offset_m,
        (vec2<f32>(0.5, -0.5) * clip + 0.5) * scene.css_view_height_px
            * vec2<f32>(scene.camera_and_view_m.z / scene.camera_and_view_m.w, 1.0),
        wind_m_s,
        vec3<f32>(layer.excess, layer.top_m, layer.optical_depth),
        sampled_ground_bounce_conditions(position_m).albedo,
    );
}

// `FogPattern` in crates/game/src/fog.rs, with every octave.
fn fog_pattern(position_m: vec2<f32>, wind_m_s: vec2<f32>, finest_m: f32) -> vec2<f32> {
    var pattern = vec2<f32>(0.0);
    var fold_m = vec2<f32>(0.0);
    for (var index = 0u; index < 8u; index++) {
        let octave = fog_octaves[index];
        let amplitude = octave.amplitude
            * clamp(log2(octave.wavelength_m / finest_m), 0.0, 1.0);
        if amplitude <= 0.0 { break; }
        var value = 0.0;
        var slope = vec2<f32>(0.0);
        for (var turn = 0u; turn < 2u; turn++) {
            let sample = terrain_simplex_noise(
                octave.keys[turn],
                canonical_world_position(position_m + fold_m - octave.ages_s[turn] * wind_m_s),
                octave.wavelength_m,
            );
            value += octave.weights[turn] * sample.value;
            slope += octave.weights[turn] * sample.gradient;
        }
        if index < FOG_PATCH_OCTAVES {
            pattern.x += amplitude * value;
        } else {
            pattern.y += amplitude * value;
            fold_m += FOG_FOLD * octave.wavelength_m * octave.wavelength_m
                * vec2<f32>(-slope.y, slope.x);
        }
    }
    return pattern;
}

@fragment
fn fragment_fog(input: FogVertex) -> CloudFragment {
    let clear = CloudFragment(vec4<f32>(0.0), vec4<f32>(0.0));
    // Browsers refuse a derivative after a return that only some pixels take.
    let pixel_m = length(dpdx(input.offset_m));
    if input.layer.x < -1.5 && !EVALUATE_ALL_BRANCHES { return clear; }
    let pattern = fog_pattern(
        scene.camera_and_view_m.xy + input.offset_m,
        input.wind_m_s,
        6.0 * pixel_m,
    );
    let excess = max(input.layer.x + pattern.x, 0.0);
    if excess <= 0.0 && !EVALUATE_ALL_BRANCHES { return clear; }
    let top_m = max(input.layer.y * excess, 0.001);
    let css_view_px = scene.css_view_height_px
        * vec2<f32>(scene.camera_and_view_m.z / scene.camera_and_view_m.w, 1.0);
    let texel = vec2<i32>(input.css_position_px / css_view_px * vec2<f32>(textureDimensions(surface_height)));
    let above = clamp(1.0 - max(textureLoad(surface_height, texel, 0).r, 0.0) / top_m, 0.0, 1.0);
    let depth = above * input.layer.z * excess * excess * exp(pattern.y);
    let cover = fog_cover(depth);
    let opacity = cover.x;
    let adaptation = field_adaptation(input.css_position_px);
    // What the fog scatters onward from the scene arrives in the light's color.
    // Compromise: the light is that below the fog, as the eye pools it. Above a
    // place that clouds or land shade, real fog can be many times brighter and
    // would hide it, and lightning would show in it.
    let color = adapted_unlit_color(vec3<f32>(mix(input.ground_albedo, 1.0, cover.y)), adaptation);
    return CloudFragment(
        opacity * vec4<f32>(encode_display_color(tone_map_scene_color(color, adaptation, input.css_position_px)), 1.0),
        opacity * vision_auxiliary(color, 1.0),
    );
}
