// Clouds below the camera, each at its real height. Drawn at a share of the
// view's size and laid over it afterwards.

// The height above mean sea level of the surface each scene pixel shows.
@group(1) @binding(0) var surface_height: texture_2d<f32>;

const SCUD_NOISE_FIELD: u32 = 94u;
// How much weaker each octave is than the one twice its size. Cloud outlines
// have the fractal dimension 1.35 (Lovejoy 1982, Science 216), which is that
// of 2^(1.35 - 2).
const SCUD_PERSISTENCE: f32 = 0.637;
// Compromise: the densest shreds would hide a boat, so they are thinner than
// real ones.
const SCUD_OPTICAL_DEPTH: f32 = 1.3;
// How much longer than wide a shred is.
const SCUD_STRETCH: f32 = 1.6;
// How far upwind of its middle a shred is densest, in half lengths.
const SCUD_CORE: f32 = -0.35;
// A shred's cells along the wind and across it. The light changes little within
// one, so it is worked out at their corners alone. Keep synchronized with
// SHRED_VERTICES in cloud_layer.rs.
const SHRED_CELLS: vec2<u32> = vec2<u32>(8u, 4u);
// Texels along each side of a cloud shadow layer. Keep synchronized with
// OCCLUDER_FIELD_TEXELS in field_grids.rs.
const CLOUD_SHADOW_TEXELS: f32 = 512.0;

struct ShredInput {
    // The middle's offset from the view centre, its height, half its width.
    @location(0) offset_height_radius_m: vec4<f32>,
    @location(1) wind_m_s: vec2<f32>,
    @location(2) noise_time: vec4<u32>,
    @location(3) body: f32,
};

struct ShredVertex {
    @builtin(position) position: vec4<f32>,
    // From the shred's middle, along the wind and across it, in half widths.
    @location(0) place: vec2<f32>,
    // The same in metres from its densest place.
    @location(1) from_core_m: vec2<f32>,
    @location(2) world_m: vec3<f32>,
    @location(3) @interpolate(linear) css_position_px: vec2<f32>,
    @location(4) @interpolate(flat) noise_time: vec4<u32>,
    @location(5) @interpolate(flat) body: f32,
    @location(6) light: vec3<f32>,
    @location(7) ground_albedo: f32,
};

// The light on a white level surface at `height_m`. Sets `surface_position_m`.
fn light_at_layer(offset_m: vec2<f32>, height_m: f32) -> vec3<f32> {
    surface_position_m = canonical_world_position(scene.camera_and_view_m.xy + offset_m);
    surface_view_offset_m = offset_m;
    tuning = production_tuning();
    let fields = environment_field_sample(surface_position_m);
    surface_cloud_weather = cloud_weather_field_from_environment_fields(surface_position_m, fields).weather;
    initialize_celestial_lighting();
    local_aerosol_optical_depth = local_aerosol_optical_depth_at(surface_cloud_weather);
    regional_aerosol_optical_depth = regional_aerosol_optical_depth_at(surface_cloud_weather.regional);
    let receiver = celestial_receiver_light_at_height(height_m);
    let light = surface_light_at(regional_canopy_conditions(surface_cloud_weather), receiver);
    let whole = vec3<f32>(1.0);
    let response = SurfaceLightResponse(whole, whole, whole,
        vec3<f32>(light.ambient.split.direct.x), vec3<f32>(light.ambient.split.direct.y));
    return fragment_surface_light(receiver, vec2<f32>(1.0), vec2<f32>(1.0), response,
        light, sampled_ground_bounce_conditions(surface_position_m), vec4<f32>(1.0), 1.0)
        + lightning_matte_light(receiver, vec3<f32>(0.0, 0.0, 1.0));
}

// A corner of the shred's quad, of two triangles: along the wind and across
// it, in half widths.
fn shred_corner(index: u32) -> vec2<f32> {
    return array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0),
        vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
    )[index];
}

fn shred_reach_m(input: ShredInput, corner: vec2<f32>) -> vec2<f32> {
    return input.offset_height_radius_m.w * corner * vec2<f32>(SCUD_STRETCH, 1.0);
}

fn shred_from_core_m(input: ShredInput, reach_m: vec2<f32>) -> vec2<f32> {
    return reach_m - shred_reach_m(input, vec2<f32>(SCUD_CORE, 0.0));
}

fn shred_offset_m(input: ShredInput, reach_m: vec2<f32>) -> vec2<f32> {
    let speed_m_s = length(input.wind_m_s);
    let wind = select(vec2<f32>(1.0, 0.0), input.wind_m_s / speed_m_s, speed_m_s > 0.0);
    return input.offset_height_radius_m.xy + wind * reach_m.x + vec2<f32>(-wind.y, wind.x) * reach_m.y;
}

@vertex
fn vertex_shred(@builtin(vertex_index) index: u32, input: ShredInput) -> ShredVertex {
    let cell = vec2<u32>(index / 6u % SHRED_CELLS.x, index / 6u / SHRED_CELLS.x);
    let place = (2.0 * vec2<f32>(cell) + 1.0 + shred_corner(index % 6u)) / vec2<f32>(SHRED_CELLS) - 1.0;
    let reach_m = shred_reach_m(input, place);
    let world_m = vec3<f32>(shred_offset_m(input, reach_m), input.offset_height_radius_m.z);
    let scale = 1.0 - world_m.z / scene.drone_camera.x;
    let clip = 2.0 * world_m.xy / scene.camera_and_view_m.zw;
    let css_view_px = vec2<f32>(
        scene.css_view_height_px * scene.camera_and_view_m.z / scene.camera_and_view_m.w,
        scene.css_view_height_px,
    );
    let light = light_at_layer(world_m.xy, world_m.z);
    return ShredVertex(
        vec4<f32>(clip, 0.5 * scale, scale),
        place,
        shred_from_core_m(input, reach_m),
        world_m,
        (vec2<f32>(0.5, -0.5) * clip / scale + 0.5) * css_view_px,
        input.noise_time,
        input.body,
        light,
        sampled_ground_bounce_conditions(surface_position_m).albedo,
    );
}

struct CloudFragment {
    @location(0) color: vec4<f32>,
    @location(1) auxiliary: vec4<f32>,
};

// A noise of about unit range whose features are about `size_m` across.
fn shred_noise(octave: u32, position_m: vec2<f32>, size_m: f32, time: NoiseTime) -> f32 {
    return 2.0 * simplex_noise_value_4d(
        noise_key(SCUD_NOISE_FIELD, octave),
        spatiotemporal_simplex_domain_4d(vec4<f32>(position_m / (2.0 * size_m), 0.0, 0.0), time),
    );
}

// Where the cloud at `from_core_m` was before the faster wind above drew it out
// downwind, twice as long at `doubled_m` from the core.
fn drawn_out(from_core_m: vec2<f32>, doubled_m: f32) -> vec2<f32> {
    let lee_m = max(from_core_m.x, 0.0);
    return vec2<f32>(min(from_core_m.x, 0.0) + doubled_m * log(1.0 + lee_m / doubled_m), from_core_m.y);
}

// The optical depth straight through a shred at `place` half widths and
// `from_core_m` from its densest place, along the wind and across it, without
// detail finer than `shortest_m`.
fn shred_optical_depth(
    place: vec2<f32>,
    from_core_m: vec2<f32>,
    body: f32,
    time: NoiseTime,
    shortest_m: f32,
) -> f32 {
    let from_core = place.x - SCUD_CORE;
    let along = from_core / select(1.0 + SCUD_CORE, 1.0 - SCUD_CORE, from_core > 0.0);
    let inside = 1.0 - along * along - place.y * place.y;
    if inside <= 0.0 {
        return 0.0;
    }
    // Bend the outline but not the detail, which would comb it into fur.
    let bend_m = 25.0 * vec2<f32>(
        shred_noise(9u, from_core_m, 110.0, time), shred_noise(10u, from_core_m, 110.0, time));
    let outline_m = drawn_out(from_core_m, 70.0) + bend_m;
    let broad = shred_noise(0u, outline_m, 110.0, time) + 0.6 * shred_noise(1u, outline_m, 55.0, time);
    let formed = 1.1 * inside - 1.35 + body + 0.7 * broad;
    // The broad noise's rare peaks level off, or they would show as pale, round
    // spots without detail.
    let bulk = min(formed, 0.6) + 0.6 * (1.0 - exp(-max(formed - 0.6, 0.0) / 0.6));
    // Where the cloud thins out, its smallest puffs evaporate first.
    let persistence = SCUD_PERSISTENCE * mix(0.5, 1.0, smoothstep(-0.6, 0.3, bulk));
    let detail_m = drawn_out(from_core_m, 250.0);
    var fine = 0.0;
    var amplitude = 1.0;
    var size_m = 36.0;
    for (var octave = 0u; octave < 7u; octave++) {
        if size_m <= shortest_m { break; }
        fine += amplitude * clamp(log2(size_m / shortest_m), 0.0, 1.0)
            * shred_noise(octave + 2u, detail_m, size_m, scaled_noise_time(time, 1i << octave));
        amplitude *= persistence;
        size_m *= 0.5;
    }
    // Drier air frays the edges more than the core.
    let dense = max(bulk + (0.55 - 0.3 * smoothstep(0.0, 0.8, bulk)) * fine, 0.0);
    return SCUD_OPTICAL_DEPTH * smoothstep(0.0, 0.3, inside)
        * dense * dense / (dense + mix(0.4, 1.5, smoothstep(-0.2, 1.0, along)));
}

@fragment
fn fragment_shred(input: ShredVertex) -> CloudFragment {
    // Land that reaches the shred stands out of it.
    let css_view_px = scene.css_view_height_px * vec2<f32>(scene.camera_and_view_m.z / scene.camera_and_view_m.w, 1.0);
    let surface = vec2<i32>(input.css_position_px / css_view_px * vec2<f32>(textureDimensions(surface_height)));
    let clear_m = input.world_m.z - textureLoad(surface_height, surface, 0).r;
    let optical_depth = smoothstep(0.0, 25.0, clear_m) * shred_optical_depth(
        input.place,
        input.from_core_m,
        input.body,
        noise_time(input.noise_time),
        2.0 * length(dpdx(input.world_m.xy)),
    );
    let opacity = 1.0 - exp(-optical_depth);
    // The thinnest edges round to none, which would divide by zero below.
    if opacity <= 0.0 {
        return CloudFragment(vec4<f32>(0.0), vec4<f32>(0.0));
    }
    // Compromise: all light on scud counts as diffuse, though a beam's path
    // depends on its height. Scud forms under rain clouds, where nearly all
    // light is diffuse.
    let returned = cloud_diffuse_reflectance(optical_depth);
    let color = input.light * (returned + (opacity - returned) * input.ground_albedo) / opacity;
    let adaptation = field_adaptation(input.css_position_px);
    return CloudFragment(
        opacity * vec4<f32>(encode_display_color(tone_map_scene_color(color, adaptation, input.css_position_px)), 1.0),
        opacity * vision_auxiliary(color, 1.0),
    );
}

struct ShredShadowVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) place: vec2<f32>,
    @location(1) from_core_m: vec2<f32>,
    @location(2) @interpolate(flat) noise_time: vec4<u32>,
    @location(3) @interpolate(flat) body: f32,
    @location(4) @interpolate(flat) shortest_m: f32,
    // The beam's path through a level layer over its depth.
    @location(5) @interpolate(flat) slant: f32,
    // The texels of the lattice that this frame reads.
    @location(6) @interpolate(flat) texels: vec2<f32>,
};

// Lays the shred on the cloud shadow lattice along the light: the Sun for the
// first six vertices, the Moon for the next.
// This shadow has no direct version to compare with, since the scene's shaders
// don't know the shreds. Cloud and shadow get their shape from the same
// `shred_optical_depth` instead, and a test checks where the shadow falls.
@vertex
fn vertex_shred_shadow(@builtin(vertex_index) index: u32, input: ShredInput) -> ShredShadowVertex {
    let source_index = index / 6u;
    let corner = shred_corner(index % 6u);
    let reach_m = shred_reach_m(input, corner);
    let height_m = input.offset_height_radius_m.z;
    surface_position_m = canonical_world_position(scene.camera_and_view_m.xy + shred_offset_m(input, reach_m));
    initialize_celestial_lighting();
    let receiver = celestial_receiver_light_at_height(height_m);
    let light = celestial_source_light(receiver, source_index);
    let beam = cloud_shadow_direction(receiver, light);
    let plane_m = projected_cloud_position(surface_position_m, height_m, CLOUD_SHADOW_PLANE_HEIGHT_M, beam);
    let grid = scene.occluder_field_grid_m[CLOUD_SHADOW_FIELD + source_index];
    let slant = 1.0 / max(beam.z, 0.1);
    let penumbra_m = 2.0 * light.angular_radius_rad * height_m * slant;
    let texel = (camera_relative_position_m(plane_m) - grid.xy) / grid.zw + 0.5;
    let clip = vec2<f32>(2.0, -2.0) * texel / CLOUD_SHADOW_TEXELS + vec2<f32>(-1.0, 1.0);
    return ShredShadowVertex(
        vec4<f32>(clip, 0.5, select(0.0, 1.0, light.amount > 0.0)),
        corner,
        shred_from_core_m(input, reach_m),
        input.noise_time,
        input.body,
        max(2.0 * grid.z, penumbra_m),
        slant,
        vec2<f32>(scene.occluder_field_texels[CLOUD_SHADOW_FIELD + source_index].xy),
    );
}

@fragment
fn fragment_shred_shadow(input: ShredShadowVertex) -> @location(0) f32 {
    if any(input.position.xy >= input.texels) {
        return 0.0;
    }
    return input.slant * shred_optical_depth(
        input.place, input.from_core_m, input.body, noise_time(input.noise_time), input.shortest_m);
}
