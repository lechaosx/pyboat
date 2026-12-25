struct BoatShadowFrame {
    matrices: array<mat4x4<f32>, 2>,
    enabled: vec2<f32>,
    // The Sun's coverage map's level plane: its origin's x and y, the inverse
    // of its span, and its height. An inverse span of zero leaves it unused.
    coverage: vec4<f32>,
    // The wake field's corner from the view centre and its inverse width and
    // height in metres. An inverse width of zero leaves it unread.
    wake: vec4<f32>,
    // The Sun's direction while the coverage map holds birds, zero otherwise.
    bird_sun: vec4<f32>,
    // The fish layer's corner from the view centre and its inverse width and
    // height in metres. An inverse width of zero leaves it unread.
    fish: vec4<f32>,
    // For the `surf` trial: its field's corner from the view centre and texels
    // per metre, 0 while none shows; its foam's pattern, as `foam_water` in
    // surf_trial.rs gives it; and the lattice of its tongues on the sand.
    surf_trial: vec4<f32>,
    surf_trial_water: vec4<f32>,
    surf_trial_lobes: vec4<f32>,
};
@group(0) @binding(9) var boat_shadow_maps: texture_depth_2d_array;
@group(0) @binding(10) var<uniform> boat_shadow_frame: BoatShadowFrame;
@group(0) @binding(14) var boat_sun_coverage_map: texture_2d<f32>;
@group(0) @binding(15) var boat_sun_coverage_sampler: sampler;
@group(0) @binding(16) var boat_sun_coverage_smear_sampler: sampler;

// Where the Sun's beam through `position_m` crosses the coverage map's plane,
// in the map's texture coordinates.
fn boat_sun_coverage_uv(position_m: vec3<f32>, sun: vec3<f32>) -> vec2<f32> {
    let map = boat_shadow_frame.coverage;
    return (position_m.xy + (map.w - position_m.z) * sun.xy / sun.z - map.xy) * map.z;
}

// The share of the Sun's beam the boats leave at `uv` on the coverage map,
// averaged over a normal spread of `sigma_m` across its plane.
fn boat_sun_coverage(uv: vec2<f32>, sigma_m: f32) -> f32 {
    let texels_per_m = boat_shadow_frame.coverage.z * f32(textureDimensions(boat_sun_coverage_map).x);
    let level = boat_sun_coverage_level(sigma_m * texels_per_m);
    return textureSampleLevel(boat_sun_coverage_map, boat_sun_coverage_sampler, uv, level).r;
}

// The share of the Sun's beam the boats leave at `uv` on the coverage map.
// The filter targets standard deviations `along_m` along the unit
// `direction` on the map plane and `across_m` across it, with `along_m >= across_m`.
fn boat_sun_coverage_smeared(uv: vec2<f32>, direction: vec2<f32>, along_m: f32, across_m: f32) -> f32 {
    let texels = f32(textureDimensions(boat_sun_coverage_map).x);
    let texels_per_m = boat_shadow_frame.coverage.z * texels;
    // The major gradient uses the length L of a box adding variance L² / 12,
    // as observed on RADV. The anisotropic kernel and mip blend vary by GPU,
    // so the exact spread is a hardware approximation. Without anisotropic
    // filtering the major gradient gives a rounder, fainter shadow.
    let minor = exp2(boat_sun_coverage_level(across_m * texels_per_m));
    let excess = (along_m * along_m - across_m * across_m) * texels_per_m * texels_per_m;
    let major = max(sqrt(12.0 * excess), minor);
    return textureSampleGrad(
        boat_sun_coverage_map,
        boat_sun_coverage_smear_sampler,
        uv,
        direction * (major / texels),
        vec2<f32>(-direction.y, direction.x) * (minor / texels),
    ).r;
}

// The coverage map's level that spreads it by a normal `sigma` texels of
// level 0 wide. A level l spreads the map by its texels' boxes, 1/12, by
// each tent halving 3/4 of its finer texel squared, and by bilinear reading
// 4^l / 6: a variance of 5/12 4^l - 1/6. Blending two levels blends their
// variances, so the blend between the levels that bracket σ² matches it.
fn boat_sun_coverage_level(sigma: f32) -> f32 {
    let variance = sigma * sigma;
    let base = floor(max(0.5 * log2(2.4 * variance + 0.4), 0.0));
    let scale = exp2(2.0 * base);
    return base + max(variance - (5.0 / 12.0 * scale - 1.0 / 6.0), 0.0) / (1.25 * scale);
}
var<private> boat_shadow_receiver_normal: vec3<f32>;

fn boat_shadow_transmittance(position_m: vec3<f32>, source_index: u32) -> f32 {
    if boat_shadow_frame.enabled[source_index] == 0.0 {
        return 1.0;
    }
    let projected = (boat_shadow_frame.matrices[source_index] * vec4<f32>(position_m, 1.0)).xyz;
    if any(abs(projected.xy) > vec2<f32>(1.0)) || projected.z < 0.0 {
        return 1.0;
    }
    let size = vec2<i32>(textureDimensions(boat_shadow_maps));
    var depth_gradient = vec2<f32>(0.0);
    if dot(boat_shadow_receiver_normal, boat_shadow_receiver_normal) > 0.0 {
        let normal = boat_shadow_receiver_normal;
        let axis = select(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, 1.0, 0.0), abs(normal.z) > 0.9);
        let tangent = cross(normal, axis);
        let other = cross(normal, tangent);
        let da = (boat_shadow_frame.matrices[source_index] * vec4<f32>(tangent, 0.0)).xyz;
        let db = (boat_shadow_frame.matrices[source_index] * vec4<f32>(other, 0.0)).xyz;
        let determinant = da.x * db.y - da.y * db.x;
        if abs(determinant) > 1e-12 {
            depth_gradient = vec2<f32>(da.z * db.y - db.z * da.y, db.z * da.x - da.z * db.x) / determinant;
        }
    }
    let texel = (vec2<f32>(0.5, -0.5) * projected.xy + 0.5) * vec2<f32>(size) - 0.5;
    let origin = vec2<i32>(floor(texel));
    let weight = fract(texel);
    var visibility = vec4<f32>(0.0);
    for (var corner = 0u; corner < 4u; corner++) {
        let offset = vec2<i32>(i32(corner & 1u), i32(corner >> 1u));
        let p = clamp(origin + offset, vec2<i32>(0), size - 1);
        let depth = textureLoad(boat_shadow_maps, p, i32(source_index), 0);
        // Compare at each texel's centre on the receiver's own plane; a single
        // centre depth makes sloping cloth shadow itself across the PCF taps.
        let sample_offset = (vec2<f32>(p) - texel) * vec2<f32>(2.0, -2.0) / vec2<f32>(size);
        let receiver_depth = projected.z + dot(depth_gradient, sample_offset);
        // Cleared texels stay empty even for receivers past the caster far plane.
        visibility[corner] = select(0.0, 1.0, depth == 1.0 || receiver_depth <= depth);
    }
    return mix(mix(visibility.x, visibility.y, weight.x), mix(visibility.z, visibility.w, weight.x), weight.y);
}
