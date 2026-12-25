// A mullet at the fish layer's full brightness, its flank's. The silver mirrors
// the water around it, which has lost most of its red.
const FISH_ALBEDO: vec3<f32> = vec3<f32>(0.42, 0.74, 0.70);

// How deep the fish swim in water `depth_m` deep. Compromise: all of them at
// one place swim at one depth.
fn fish_depth_m(depth_m: f32) -> f32 {
    return min(0.45 * depth_m, 1.8);
}

// The brightness of the fish `offset_m` from the view centre and the share of
// the place they cover. They are in the second layer of the wake field.
fn fish_cover(offset_m: vec2<f32>, depth_m: f32) -> vec2<f32> {
    let field = boat_shadow_frame.fish;
    let drawn = field.z != 0.0;
    if !drawn && !EVALUATE_ALL_BRANCHES {
        return vec2<f32>(0.0);
    }
    let uv = (offset_m - field.xy) * field.zw;
    let inside = all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0));
    let fish = textureSampleLevel(wake_field, wake_field_sampler, uv, 1, 0.0).rg;
    // None shows where the water is too shallow to swim in.
    let cover = fish.y * smoothstep(0.25, 0.6, depth_m);
    return select(vec2<f32>(0.0), vec2<f32>(fish.x / max(fish.y, 1e-3), cover), drawn && inside);
}

// The share of the Sun's refracted `beam` that the fish leave to the bed
// `depth_m` down at `bed_offset_m` from the view centre. Compromise: the
// waves' slopes, which spread a shadow about 3.5 cm for each metre from fish to
// bed, make it fainter and leave its width.
fn fish_shadow_transmittance(bed_offset_m: vec2<f32>, depth_m: f32, beam: vec3<f32>) -> f32 {
    let drop_m = depth_m - fish_depth_m(depth_m);
    let cover = fish_cover(bed_offset_m + drop_m * beam.xy / beam.z, depth_m).y;
    return 1.0 - cover * 0.06 / (0.06 + 0.035 * drop_m);
}
