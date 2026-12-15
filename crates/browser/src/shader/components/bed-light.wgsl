// The Sun's light on the bed per unit of the light level water passes, which
// the bed-light pass (bed-light-map-entry.wgsl) gathers each frame over the
// view and a margin about it, with tent mips.
@group(0) @binding(21) var bed_light_map: texture_2d<f32>;
@group(0) @binding(22) var bed_light_sampler: sampler;
// The pass's indirect draw arguments (`BedLightDraws` in
// bed-light-map-entry.wgsl), whose strips are drawn once any band holds
// caustics.
@group(0) @binding(30) var<storage, read> bed_light_draw_arguments: array<vec4<u32>, 3>;

// The map spans the view times this, so beams entering beside the view land
// in it. Keep synchronized with `MARGIN` in bed_light.rs.
const BED_LIGHT_MAP_MARGIN: f32 = 1.25;

fn bed_light_map_extent_m() -> vec2<f32> {
    return BED_LIGHT_MAP_MARGIN * scene.camera_and_view_m.zw;
}

// Whether any band of the map holds caustics this frame; while none does,
// the pass leaves the map as it was.
fn bed_light_shows_caustics() -> bool {
    return bed_light_draw_arguments[1].y != 0u;
}

// The Sun's light on the bed at camera-relative `relative_m` per unit of
// level water's, averaged over a normal spread of `sigma_m`. The map's mips
// are the boats' coverage map's tent, so `boat_sun_coverage_level` picks
// the level.
fn bed_sunlight(relative_m: vec2<f32>, sigma_m: f32) -> f32 {
    let extent = bed_light_map_extent_m();
    let uv = vec2<f32>(0.5 + relative_m.x / extent.x, 0.5 - relative_m.y / extent.y);
    let texels_per_m = f32(textureDimensions(bed_light_map).y) / extent.y;
    return textureSampleLevel(
        bed_light_map,
        bed_light_sampler,
        uv,
        boat_sun_coverage_level(sigma_m * texels_per_m),
    ).r;
}
