// The scud's optical depth along the Sun's and the Moon's light, on the lattice
// of the cloud shadow layers; a single empty texel when there is no scud.
@group(3) @binding(0)
var scud_depths: texture_2d_array<f32>;

fn scud_optical_depth(texel: vec2<u32>, source_index: u32) -> f32 {
    return textureLoad(scud_depths, texel, source_index, 0).r;
}

fn initialize_occluder_field_generation(position_m: vec2<f32>) {
    visual_pixel_footprint_m = scene.world_phases_and_pixel_footprint_m.w;
    tuning = production_tuning();
    landscape_visibility = vec4<f32>(1.0);
    surface_position_m = position_m;
}
