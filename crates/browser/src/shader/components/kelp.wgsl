// Floating kelp: a tangled mat of blades just under the surface over cool
// rocky coasts. The surface bake holds its rest pose; the scene sways it with
// the waves, sees it through the water and lets it shade the bed.

const KELP_NOISE_FIELD: u32 = 72u;
// Macrocystis grows from the low intertidal to about 25 m (Graham et al.
// 2007, Oceanogr. Mar. Biol. 45:39). Surface canopies thin above 5 m, a
// placeholder for the waves tearing them out of the shallowest metres.
const KELP_SHALLOWEST_M: vec2<f32> = vec2<f32>(2.5, 5.0);
const KELP_DEEPEST_M: vec2<f32> = vec2<f32>(15.0, 24.0);
// Laminarian kelps' warm edges lie at 18-20 °C (Müller et al. 2009, as
// `SUBTIDAL_BIOTA_COLOR`'s sources cite them; unverified for Macrocystis);
// 22 °C, where none remains, is a placeholder.
const KELP_WARMEST_WATER_C: vec2<f32> = vec2<f32>(18.0, 22.0);
// The farthest a canopy's shadow falls from the point beneath it: the
// refracted beam slants at most at water's critical angle, 48°, so tan 48°
// times the kelp's deepest water.
const KELP_SHADOW_REACH_M: f32 = 27.0;

// The share of the bed that suits a canopy: rock, held there by the
// kelp's holdfasts (Graham et al. 2007), `depth_m` below mean sea level
// within the kelp's depths, under water whose warmest season reaches
// `warmest_water_c`; none where the coldest season `freezes` the water, as
// ice scour clears polar shallows (Steneck and Johnson, cited secondhand,
// unverified). Compromises: kelp never trails from rock over the sand
// downstream, as fronds tens of metres long do, since each texel is composed
// alone; and exposed and sheltered coasts grow alike.
fn kelp_suitability(depth_m: f32, rock: f32, warmest_water_c: f32, freezes: bool) -> f32 {
    let depth = smoothstep(KELP_SHALLOWEST_M.x, KELP_SHALLOWEST_M.y, depth_m)
        * (1.0 - smoothstep(KELP_DEEPEST_M.x, KELP_DEEPEST_M.y, depth_m));
    return depth * kelp_climate(warmest_water_c, freezes) * smoothstep(0.15, 0.6, rock);
}

// The share of the bed that the climate lets kelp grow on, as
// `kelp_suitability` takes it.
fn kelp_climate(warmest_water_c: f32, freezes: bool) -> f32 {
    let warmth = 1.0 - smoothstep(KELP_WARMEST_WATER_C.x, KELP_WARMEST_WATER_C.y, warmest_water_c);
    return select(warmth, 0.0, freezes);
}

// Anisotropic noise stretched `stretch` times along `along`, of wavelength
// `wavelength_m` across it.
fn kelp_anisotropic_noise(key: u32, position_m: vec2<f32>, along: vec2<f32>, wavelength_m: f32, stretch: f32) -> f32 {
    let across = vec2<f32>(-along.y, along.x);
    let scaled = vec2<f32>(dot(position_m, along) / stretch, dot(position_m, across));
    return terrain_simplex_noise_value(key, scaled, wavelength_m);
}

// Blades `width_m` wide and about `length_m` long lying along `along`:
// where the streak noise, ruffled by `crinkle`, passes `threshold`, so their
// edges are flat but crinkled; then how far into a blade's middle, where it
// bulges toward the light. Both fade to their mean share as `footprint_m`
// stops resolving the width.
fn kelp_blades(
    key: u32,
    position_m: vec2<f32>,
    along: vec2<f32>,
    length_m: f32,
    width_m: f32,
    threshold: f32,
    crinkle: f32,
    footprint_m: f32,
) -> vec2<f32> {
    let across = vec2<f32>(-along.y, along.x);
    let noise = terrain_simplex_noise_value(
        key,
        vec2<f32>(dot(position_m, along) / length_m, dot(position_m, across) / width_m),
        1.0,
    ) + crinkle;
    let edge = max(0.06, 0.5 * footprint_m / width_m);
    let seen = smoothstep(1.5 * footprint_m, 3.0 * footprint_m, width_m);
    let blade = smoothstep(threshold - edge, threshold + edge, noise);
    let middle = smoothstep(threshold, threshold + 0.35, noise);
    return vec2<f32>(mix(0.3, blade, seen), mix(0.5, middle, seen));
}

// The kelp's rest pose: the mat's density, its cover of the bed, the
// blades' brightness, and the share of what shows that is lower blades.
struct KelpPose {
    density: f32,
    cover: f32,
    brightness: f32,
    under: f32,
};

// The mat's fingers a few metres across, streaming along the fixed
// direction `drift`.
fn kelp_fingers(key: u32, position_m: vec2<f32>, drift: vec2<f32>) -> f32 {
    return kelp_anisotropic_noise(hash32(key ^ 2u), position_m, drift, 2.0, 3.0);
}

// The mat's field streaming along `drift`: patches tens of metres across and
// its fingers.
fn kelp_mat(key: u32, position_m: vec2<f32>, drift: vec2<f32>) -> f32 {
    return kelp_anisotropic_noise(key, position_m, drift, 30.0, 2.0)
        + 0.6 * kelp_anisotropic_noise(hash32(key ^ 1u), position_m, drift, 10.0, 2.6)
        + 0.3 * kelp_anisotropic_noise(hash32(key ^ 10u), position_m, drift, 4.5, 1.3)
        + 0.2 * kelp_fingers(key, position_m, drift);
}

// The direction of the 16 fixed ones at `step`.
fn kelp_drift(step: f32) -> vec2<f32> {
    let angle = TAU * step / 16.0;
    return vec2<f32>(cos(angle), sin(angle));
}

// The mat of density `field` streaming along the fixed direction `drift`,
// on a lattice of `footprint_m`. On top, fronds about 3 m long stream along
// the drift, curving gently along their length; below them blades 0.5-0.8 m
// long with crinkled edges cross it at about 30° and 60°, as Macrocystis
// blades of about 0.3-0.8 m hang off their fronds. Where the mat is dense the blades close
// into a canopy with small gaps; where it thins only blades and the dark
// stipe bundles along the finger ridges remain, so its edge frays into
// plumes. The pattern's coordinates project world positions on `drift`,
// which therefore must not vary between texels: a slight turn swings
// positions thousands of metres out across the pattern. Every size,
// threshold and weight is a placeholder judged by eye against photographs
// of kelp canopies.
fn kelp_streaming_pose(key: u32, position_m: vec2<f32>, drift: vec2<f32>, field: f32, footprint_m: f32) -> KelpPose {
    var pose = KelpPose(0.0, 0.0, 0.0, 0.0);
    if field <= 0.0 {
        return pose;
    }
    let fingers = kelp_fingers(key, position_m, drift);
    let across = vec2<f32>(-drift.y, drift.x);
    let dense = smoothstep(0.55, 0.9, field);
    let curve = 0.35 * kelp_anisotropic_noise(hash32(key ^ 4u), position_m, drift, 1.5, 4.0);
    let frond = position_m + curve * across;
    let crinkle_m = 0.08;
    let crinkle = 0.15 * smoothstep(footprint_m, 2.0 * footprint_m, crinkle_m)
        * terrain_simplex_noise_value(hash32(key ^ 15u), position_m, crinkle_m);
    let thickness = 0.12 + 0.2 * terrain_simplex_noise_value(hash32(key ^ 12u), position_m, 6.0);
    let pick = terrain_simplex_noise_value(hash32(key ^ 3u), position_m, 2.2);
    let near = 0.5;
    let steep = 1.0;
    let left = cos(near) * drift + sin(near) * across;
    let right = cos(near) * drift - sin(near) * across;
    let steep_left = cos(steep) * drift + sin(steep) * across;
    let top = kelp_blades(hash32(key ^ 5u), frond, drift, 3.0, 0.3, thickness, crinkle, footprint_m);
    let first = kelp_blades(hash32(key ^ 6u), frond, left, 0.8, 0.22, thickness + 0.05, crinkle, footprint_m);
    let second = kelp_blades(hash32(key ^ 7u), frond, right, 0.8, 0.22, thickness + 0.05, crinkle, footprint_m);
    let third = kelp_blades(hash32(key ^ 13u), frond, steep_left, 0.5, 0.18, thickness + 0.15, crinkle, footprint_m);
    // Lower layers show where the mat is dense, more one way or the other.
    let first_share = smoothstep(0.2, 0.7, field) * smoothstep(-0.3, 0.4, pick);
    let second_share = smoothstep(0.2, 0.7, field) * smoothstep(-0.3, 0.4, -pick);
    let third_share = smoothstep(0.4, 0.9, field);
    let any = 1.0 - (1.0 - top.x) * (1.0 - first_share * first.x) * (1.0 - second_share * second.x)
        * (1.0 - third_share * third.x);
    let edge = smoothstep(0.05, 0.45, field);
    var cover = mix(any * edge, 1.0, dense);
    let hole = kelp_anisotropic_noise(hash32(key ^ 8u), position_m, drift, 0.9, 3.0);
    let holes = mix(1.0, smoothstep(-0.7, -0.4, hole), smoothstep(2.0 * footprint_m, 4.0 * footprint_m, 0.4));
    let ridge = max(1.0 - abs(fingers), 0.0);
    let spine_width = max(0.06, footprint_m);
    let spine = smoothstep(0.86 - spine_width, 0.86 + 0.5 * spine_width, ridge) * edge * (1.0 - dense);
    cover = max(cover, spine);
    let axis = max(pow(ridge, 8.0) * (1.0 - dense), 0.5 * spine);
    // Unresolved blades would leave a soft blotch, so there the mat's edge
    // is drawn crisp at the field's own ragged threshold.
    let unresolved = 1.0 - smoothstep(1.5 * footprint_m, 3.0 * footprint_m, 0.3);
    let crisp_width = max(0.03, footprint_m / 3.0);
    let crisp = smoothstep(0.35 - crisp_width, 0.35 + crisp_width, field + 0.1 * fingers);
    cover = mix(cover, crisp, unresolved);
    // Top blades lit along their middles, lower layers darker, gaps and
    // stipes darkest, in patches.
    let lower = max(
        max(first_share * first.x * (0.3 + 0.5 * first.y), second_share * second.x * (0.3 + 0.5 * second.y)),
        third_share * third.x * 0.4,
    );
    let blade = -0.6 + top.x * (0.45 + 0.6 * top.y) + (1.0 - top.x) * 0.6 * lower - 0.4 * axis;
    let shade = terrain_simplex_noise_value(hash32(key ^ 9u), position_m, 5.0);
    let patches = mix(0.7, 1.3, clamp(0.5 + 0.35 * shade, 0.0, 1.0));
    pose.density = field;
    pose.cover = cover * holes;
    pose.brightness = patches * (1.0 + blade) - 1.0;
    pose.under = (1.0 - top.x) * smoothstep(0.0, 0.3, lower);
    return pose;
}

// The rest pose at a texel of a lattice of `spacing_m` over a bed that
// `suited` suits, streaming along `direction`, which may turn from texel to
// texel. The mat's field is the two nearest of 16 fixed directions' fields,
// mixed by nearness with the weights' squares summing to one, which keeps
// the spread of their independent noises, so it stays continuous as the
// direction turns. Its fronds and blades lie along whichever of the two a
// dither in patches several metres across picks in proportion to their
// nearness, so neighbouring patches of fronds lie a step apart, as a tangled
// mat's do. Across a narrow band at each patch's edge the two cross-fade.
fn kelp_rest_pose(position_m: vec2<f32>, direction: vec2<f32>, suited: f32, spacing_m: f32) -> KelpPose {
    let key = noise_key(KELP_NOISE_FIELD, 0u);
    let angle = atan2(direction.y, direction.x) / TAU * 16.0;
    let lower_step = floor(angle);
    let nearness = angle - lower_step;
    let mat = mix(
        kelp_mat(key, position_m, kelp_drift(lower_step)),
        kelp_mat(key, position_m, kelp_drift(lower_step + 1.0)),
        nearness,
    ) / length(vec2<f32>(1.0 - nearness, nearness));
    let field = suited * smoothstep(-0.2, 0.45, mat + 0.35 * suited - 0.25);
    let dither = 0.5 + 0.5 * terrain_simplex_noise_value(hash32(key ^ 17u), position_m, 8.0);
    let upper_weight = smoothstep(-0.08, 0.08, nearness - dither);
    let upper_main = upper_weight >= 0.5;
    let main_step = lower_step + select(0.0, 1.0, upper_main);
    var pose = kelp_streaming_pose(key, position_m, kelp_drift(main_step), field, spacing_m);
    let seam = upper_weight > 0.0 && upper_weight < 1.0;
    if seam || EVALUATE_ALL_BRANCHES {
        let other = kelp_streaming_pose(key, position_m, kelp_drift(2.0 * lower_step + 1.0 - main_step), field, spacing_m);
        // The blades' brightness and layering follow the cover each
        // direction brings.
        let other_share = select(upper_weight, 1.0 - upper_weight, upper_main);
        let main_weight = pose.cover * (1.0 - other_share);
        let other_weight = other.cover * other_share;
        let weight = max(main_weight + other_weight, 1e-4);
        pose = KelpPose(
            field,
            select(pose.cover, mix(pose.cover, other.cover, other_share), seam),
            select(pose.brightness, (main_weight * pose.brightness + other_weight * other.brightness) / weight, seam),
            select(pose.under, (main_weight * pose.under + other_weight * other.under) / weight, seam),
        );
    }
    return pose;
}

// The bake's height layer holds one plus a texel's kelp density where the
// climate lets kelp grow within shadow reach, and zero elsewhere, so the
// scene, which reads that layer anyway, skips kelp work where none can be.
fn kelp_zone_density(zone: bool, density: f32) -> f32 {
    return select(0.0, 1.0 + density, zone);
}

// The mat floats just under the surface, dense mat at the surface on its
// gas bladders, thin fringes hanging to about 1.2 m (placeholder depths).
fn kelp_depth_m(density: f32) -> f32 {
    return mix(1.2, 0.02, smoothstep(0.45, 0.95, density));
}

// The share of the water's excursion the mat follows: thin fringes swing
// fully, dense mat, held by its stipes, about half as far (placeholder).
fn kelp_hold(density: f32) -> f32 {
    return mix(1.0, 0.55, smoothstep(0.55, 0.9, density));
}

// Where the Sun's `beam` in the water, pointing toward it, crosses a canopy
// `drop_m` above the bed, from the bed's point.
fn kelp_shadow_offset_m(beam: vec3<f32>, drop_m: f32) -> vec2<f32> {
    return drop_m * beam.xy / beam.z;
}

// The body of seawater over a canopy of linear `albedo` `depth_m` down, as
// `water_body_response` returns it over a bed of that albedo lit by
// `canopy_light`, with the same arguments otherwise. Over the metre or so
// above a canopy the bands of each sRGB channel attenuate alike, so the
// channels stand in for them: each attenuates at its bands' mean weighted by
// their share of the brown cover's colour, whose shade the blades vary only
// in brightness, and deep water's r∞ and the canopy's A/π mix per channel
// as they leave the water. Compromises: averaging the attenuation before
// the exponential darkens a deeper canopy slightly, by about the variance
// of its channel's band attenuations times half the path squared; the mix
// outside the water lightens it by the second order of Lee et al.'s 1.7 r;
// clear water's clipping at zero falls on the channels rather than the
// bands; and the water above the canopy holds none of the sediment the waves
// stir, which rises from the sand around the rock the kelp holds to.
fn kelp_body_response(
    albedo: vec3<f32>,
    depth_m: f32,
    view_transmittance: f32,
    view_z: f32,
    light_z: vec2<f32>,
    visibility: vec2<f32>,
    canopy_light: vec3<f32>,
    sun_column_light: f32,
) -> WaterBodyResponse {
    let attenuation = water_optics(SEAWATER_OPTICS).attenuation;
    let brown = immersed_bed_bands(linear_material_color(SUBTIDAL_BIOTA_COLOR));
    let brown_returned = WaterBands(brown.low / (1.0 - 1.7 * brown.low), brown.high / (1.0 - 1.7 * brown.high));
    let channel_attenuation = (
        WATER_BANDS_TO_RGB_LOW * (brown_returned.low * attenuation.low)
            + WATER_BANDS_TO_RGB_HIGH * (brown_returned.high * attenuation.high)
    ) / (WATER_BANDS_TO_RGB_LOW * brown_returned.low + WATER_BANDS_TO_RGB_HIGH * brown_returned.high);
    let canopy_rgb = visibility.y * water_body_rgb(immersed_bed_bands(albedo));
    let deep = visibility.x * seawater_deep_rgb();
    let upward_m = depth_m / water_refracted_cosine(view_z);
    return WaterBodyResponse(
        kelp_light_response(
            deep,
            canopy_light.x * canopy_rgb,
            channel_attenuation * (depth_m / WATER_DIFFUSE_COSINE + upward_m),
            WATER_DIFFUSE_TRANSMITTANCE * view_transmittance,
        ),
        kelp_light_response(
            sun_column_light * deep,
            canopy_light.y * canopy_rgb,
            channel_attenuation * (depth_m / water_refracted_cosine(light_z.x) + upward_m),
            (1.0 - water_fresnel_reflectance(light_z.x)) * view_transmittance,
        ),
        kelp_light_response(
            deep,
            canopy_light.z * canopy_rgb,
            channel_attenuation * (depth_m / water_refracted_cosine(light_z.y) + upward_m),
            (1.0 - water_fresnel_reflectance(light_z.y)) * view_transmittance,
        ),
    );
}

// What `kelp_body_response` returns per unit of one light that enters
// through `transmittance`: the column's `deep` and the canopy's `canopy`
// mixed by the canopy's share left after the `optical_depth` of its path.
fn kelp_light_response(deep: vec3<f32>, canopy: vec3<f32>, optical_depth: vec3<f32>, transmittance: f32) -> vec3<f32> {
    return max(transmittance * mix(deep, canopy, exp(-optical_depth)), vec3<f32>(0.0));
}
