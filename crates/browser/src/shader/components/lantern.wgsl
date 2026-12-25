const LANTERN_RADIUS_M: f32 = 0.01;
const LANTERN_REACH_M: f32 = 12.0;
// A 2000 K blackbody integrated against CIE 1931 and normalized to Y=1.
const LANTERN_COLOR: vec3<f32> = vec3<f32>(2.520254, 0.6469782, 0.020432288);

struct LanternEmitter {
    light: vec4<f32>,
    cockpit_height_flux_and_spread: vec4<f32>,
};

struct LanternFrame {
    metadata: vec4<u32>,
    cell_scale: vec4<f32>,
    sources: array<LanternEmitter>,
};
@group(0) @binding(17) var<storage, read> lantern_frame: LanternFrame;
@group(0) @binding(18) var lantern_shadow_atlas: texture_depth_2d;
@group(0) @binding(19) var<storage, read> lantern_cells: array<u32>;
@group(0) @binding(20) var lantern_shadow_sampler: sampler_comparison;

struct LanternFace {
    axes: vec2<f32>,
    depth_per_m: f32,
    index: u32,
};

fn lantern_face(ray: vec3<f32>) -> LanternFace {
    let a = abs(ray);
    let is_x = a.x >= max(a.y, a.z);
    let is_y = a.y >= a.z;
    let x_axes = vec2<f32>(select(ray.z, -ray.z, ray.x >= 0.0), -ray.y);
    let y_axes = vec2<f32>(ray.x, select(-ray.z, ray.z, ray.y >= 0.0));
    let z_axes = vec2<f32>(select(-ray.x, ray.x, ray.z >= 0.0), -ray.y);
    let axes = select(select(z_axes, y_axes, is_y), x_axes, is_x);
    let axis = select(select(4u, 2u, is_y), 0u, is_x);
    let sign = select(select(ray.z, ray.y, is_y), ray.x, is_x);
    return LanternFace(axes, max(a.x, max(a.y, a.z)), axis + select(1u, 0u, sign >= 0.0));
}

const LANTERN_DISC_TAPS = array<vec2<f32>, 8>(
    vec2<f32>(0.353553, 0.0), vec2<f32>(0.0, 0.353553),
    vec2<f32>(-0.353553, 0.0), vec2<f32>(0.0, -0.353553),
    vec2<f32>(0.612372, 0.612372), vec2<f32>(-0.612372, 0.612372),
    vec2<f32>(-0.612372, -0.612372), vec2<f32>(0.612372, -0.612372),
);

struct LanternTexel {
    pixel: vec2<f32>,
    depth_per_m: f32,
    origin: vec2<u32>,
};

fn lantern_texel(ray: vec3<f32>, index: u32) -> LanternTexel {
    let face = lantern_face(ray);
    let major = face.depth_per_m;
    let uv = vec2<f32>(0.5, -0.5) * face.axes / major + 0.5;
    let size = lantern_frame.metadata.z;
    let tile = index * 6u + face.index;
    // LanternMaps uses 16 columns or a single row containing fewer than 16 tiles.
    let origin = vec2<u32>(tile % 16u, tile / 16u) * size;
    return LanternTexel(clamp(uv * f32(size), vec2<f32>(0.5), vec2<f32>(f32(size) - 0.5)), major, origin);
}

fn lantern_blocker(ray: vec3<f32>, index: u32) -> f32 {
    let texel = lantern_texel(ray, index);
    let depth = textureLoad(lantern_shadow_atlas, vec2<i32>(texel.origin) + vec2<i32>(texel.pixel), 0);
    if depth == 1.0 { return 1e9; }
    return LANTERN_RADIUS_M / (texel.depth_per_m * (1.0 - depth * (1.0 - LANTERN_RADIUS_M / LANTERN_REACH_M)));
}

fn lantern_receiver_plane_distance(delta: vec3<f32>, direction: vec3<f32>, normal: vec3<f32>, distance: f32) -> f32 {
    let cosine = dot(normal, direction);
    if abs(cosine) < 0.01 { return distance; }
    let intersection = dot(normal, delta) / cosine;
    return select(distance, intersection, intersection > 0.0);
}

fn lantern_sample_visibility(ray: vec3<f32>, index: u32, distance: f32) -> f32 {
    let texel = lantern_texel(ray, index);
    let position = (vec2<f32>(texel.origin) + texel.pixel) / vec2<f32>(textureDimensions(lantern_shadow_atlas));
    let depth = (1.0 - LANTERN_RADIUS_M / max(texel.depth_per_m * (distance - 0.001), LANTERN_RADIUS_M))
        / (1.0 - LANTERN_RADIUS_M / LANTERN_REACH_M);
    return textureSampleCompareLevel(lantern_shadow_atlas, lantern_shadow_sampler, position, min(depth, 1.0));
}

fn lantern_boat_visibility(delta: vec3<f32>, normal: vec3<f32>, index: u32) -> f32 {
    let distance = length(delta);
    if distance <= LANTERN_RADIUS_M { return 1.0; }
    let ray = delta / distance;
    let reference = select(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, 1.0, 0.0), abs(ray.z) > 0.95);
    let right = normalize(cross(reference, ray));
    let up = cross(ray, right);
    let center_blocker = lantern_blocker(ray, index);

    // Cage and cap geometry bound the near blockers this search can resolve.
    // In the parallel-plane approximation, angular penumbra radius is
    // emitter radius × (1 / blocker distance − 1 / receiver distance).
    let inverse_distance = 1.0 / distance;
    let search = LANTERN_RADIUS_M * max(1.0 / 0.045 - inverse_distance, 0.0);
    var penumbra = LANTERN_RADIUS_M * max(1.0 / center_blocker - inverse_distance, 0.0);
    for (var i = 0u; i < 8u; i++) {
        let tap = LANTERN_DISC_TAPS[i];
        let offset = search * (tap.x * right + tap.y * up);
        let direction = ray + offset;
        let blocker = lantern_blocker(direction, index);
        let receiver_depth = lantern_receiver_plane_distance(delta, direction, normal, distance);
        if blocker + 0.001 < receiver_depth {
            let spread = LANTERN_RADIUS_M * max(1.0 / blocker - inverse_distance, 0.0);
            if spread >= length(offset) {
                penumbra = max(penumbra, spread);
            }
        }
    }
    if penumbra == 0.0 {
        return lantern_sample_visibility(ray, index, distance);
    }

    var visibility = 0.0;
    for (var i = 0u; i < 8u; i++) {
        let tap = LANTERN_DISC_TAPS[i];
        let direction = ray + penumbra * (tap.x * right + tap.y * up);
        let receiver_depth = lantern_receiver_plane_distance(delta, direction, normal, distance);
        visibility += lantern_sample_visibility(direction, index, receiver_depth);
    }
    return visibility / 8.0;
}

fn lantern_cell_range(position: vec2<f32>) -> vec2<u32> {
    let cells = lantern_frame.metadata.w;
    let p = (position + lantern_frame.cell_scale.xy) * lantern_frame.cell_scale.zw;
    let cell = vec2<u32>(clamp(p, vec2<f32>(0.0), vec2<f32>(f32(cells - 1u))));
    let offset = 2u * (cell.y * cells + cell.x);
    return vec2<u32>(lantern_cells[offset], lantern_cells[offset + 1u]);
}

fn lantern_terrain_visibility(receiver: CelestialReceiverLight, delta: vec3<f32>) -> f32 {
    // The cached broad landform bounds this visibility's spatial precision.
    // Sample its lattice along the finite ray, capped at the horizon marcher budget.
    let spacing = min(scene.occluder_field_grid_m[LANDFORM_FIELD].z, scene.occluder_field_grid_m[LANDFORM_FIELD].w);
    let steps = min(u32(ceil(length(delta.xy) / spacing)), LANDFORM_HORIZON_MAX_STEPS);
    for (var step = 0u; step < steps; step++) {
        let fraction = (f32(step) + 0.5) / f32(steps);
        let height = receiver.height_m + delta.z * fraction;
        if sampled_broad_landform_elevation_m(receiver.position_m + delta.xy * fraction) > height { return 0.0; }
    }
    return 1.0;
}

// A one-candela source loses all but a small grazing contribution on
// horizontal receivers at fleet spacing. Fade distant lamps before culling.
struct LanternLight {
    direction: vec3<f32>,
    // On a surface that faces the lamp with nothing in between, in lux over
    // `ZENITH_DAYLIGHT_LUX`.
    irradiance: f32,
};

fn lantern_light(position: vec3<f32>, normal: vec3<f32>, index: u32) -> LanternLight {
    let source = lantern_frame.sources[index].light;
    let delta = source.xyz - position;
    let distance = max(length(delta), LANTERN_RADIUS_M);
    let direction = delta / distance;
    if distance >= LANTERN_REACH_M || dot(normal, direction) <= 0.0 {
        return LanternLight(direction, 0.0);
    }
    var reach = 1.0 - smoothstep(8.0, LANTERN_REACH_M, distance);
    if NIGHT_TRIAL { reach = 1.0 - smoothstep(3.0, NIGHT_TRIAL_REACH_M, distance); }
    return LanternLight(direction, reach
        * lantern_irradiance_lux(delta, LANTERN_RADIUS_M, source.w) / ZENITH_DAYLIGHT_LUX);
}

// A thousandth of the darkest night's light. What a surface returns of a lamp
// below this no eye tells from nothing, so its shadow isn't looked up.
const LANTERN_UNSEEN_LIGHT: f32 = 1e-3 * NIGHT_SKY_LIGHT;

// The share of lamp `index`'s light that boats and land leave at `position`.
fn lantern_visibility(position: vec3<f32>, receiver: CelestialReceiverLight, normal: vec3<f32>, index: u32) -> f32 {
    if NIGHT_TRIAL { return 1.0; }
    let delta = lantern_frame.sources[index].light.xyz - position;
    let visibility = lantern_boat_visibility(-delta, normal, index);
    if visibility == 0.0 { return 0.0; }
    return visibility * lantern_terrain_visibility(receiver, delta);
}

fn lantern_matte_light(receiver: CelestialReceiverLight, normal: vec3<f32>) -> vec3<f32> {
    if lantern_frame.metadata.x == 0u { return vec3<f32>(0.0); }
    let position = vec3<f32>(camera_relative_position_m(receiver.position_m), receiver.height_m);
    let entries = lantern_cell_range(position.xy);
    var total = 0.0;
    for (var entry = entries.x; entry < entries.y; entry++) {
        let index = lantern_cells[entry];
        let light = lantern_light(position, normal, index);
        let returned = light.irradiance * max(dot(normal, light.direction), 0.0);
        if returned > LANTERN_UNSEEN_LIGHT || EVALUATE_ALL_BRANCHES {
            total += returned * lantern_visibility(position, receiver, normal, index);
        }
    }
    return LANTERN_COLOR * total;
}

// Integrate each cockpit's incident flux over the illumination texel.
// A Gaussian with the deck footprint's variance keeps its contribution
// continuous even when the footprint spans less than a single texel.
fn lantern_deck_irradiance(pixel: vec2<f32>) -> vec3<f32> {
    let count = lantern_frame.metadata.x;
    if count == 0u { return vec3<f32>(0.0); }
    let view = scene.camera_and_view_m.zw;
    let cell_size = view / f32(ILLUMINATION_TEXELS);
    let center = (pixel / f32(ILLUMINATION_TEXELS) - 0.5)
        * view * vec2<f32>(1.0, -1.0);
    var total = 0.0;
    for (var index = 0u; index < count; index++) {
        let emitter = lantern_frame.sources[index];
        let field = emitter.cockpit_height_flux_and_spread;
        let scale = 1.0 - field.x / scene.drone_camera.x;
        let offset = center * scale - emitter.light.xy;
        let half_cell = 0.5 * cell_size * scale;
        if any(abs(offset) > half_cell + 4.0 * field.z) { continue; }
        let lo = (offset - half_cell) / field.z;
        let hi = (offset + half_cell) / field.z;
        let fraction = vec2<f32>(
            standard_normal_cdf(hi.x) - standard_normal_cdf(lo.x),
            standard_normal_cdf(hi.y) - standard_normal_cdf(lo.y));
        total += field.y * fraction.x * fraction.y / (cell_size.x * cell_size.y * scale * scale);
    }
    return LANTERN_COLOR * (total / ZENITH_DAYLIGHT_LUX);
}
