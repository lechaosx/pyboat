// The Sun's light on the bed per unit of the light level water passes, then
// that light as the boats and the kelp leave it, which the bed-light pass
// (bed-light-map-entry.wgsl) gathers each frame over the view and a margin
// about it, with tent mips. Compromise: the Moon lights the bed evenly, as its
// caustics would stay below what the night eye sees.
@group(0) @binding(21) var bed_light_map: texture_2d<f32>;
@group(0) @binding(22) var bed_light_sampler: sampler;
// The pass's draws (`BedLightDraws` in bed-light-map-entry.wgsl): its
// indirect draw arguments, then a count, then whether the map gathers
// caustics.
@group(0) @binding(30) var<storage, read> bed_light_draw_arguments: array<u32, 14>;

// The map spans the view times this, so beams entering beside the view land
// in it. Keep synchronized with `MARGIN` in bed_light.rs.
const BED_LIGHT_MAP_MARGIN: f32 = 1.25;

fn bed_light_map_extent_m() -> vec2<f32> {
    return BED_LIGHT_MAP_MARGIN * scene.camera_and_view_m.zw;
}

// Whether the pass drew any band this frame, of caustics or a shadow; while
// it drew none, it leaves the map as it was.
fn bed_light_drawn() -> bool {
    return bed_light_draw_arguments[5] != 0u;
}

// Whether the map holds caustics this frame.
fn bed_light_shows_caustics() -> bool {
    return bed_light_drawn() && bed_light_draw_arguments[13] != 0u;
}

// Whether the pass gathers caustics this frame, and so whether kelp is drawn
// (`BakedSurface::bake_kelp`).
fn kelp_drawn() -> bool {
    return bed_light_draw_arguments[13] != 0u;
}

// Whether the pass gathers caustics this frame, and so whether the view
// refracts through the drawn waves to the bed's ripples and light.
fn bed_view_refracts() -> bool {
    return bed_light_draw_arguments[13] != 0u;
}

// The Sun's light on the bed at camera-relative `relative_m` per unit of
// level water's, then that light as the boats and the kelp leave it,
// averaged over a normal spread of `sigma_m`. The map's mips
// are the boats' coverage map's tent, so `boat_sun_coverage_level` picks
// the level.
fn bed_sunlight(relative_m: vec2<f32>, sigma_m: f32) -> vec2<f32> {
    let extent = bed_light_map_extent_m();
    let uv = vec2<f32>(0.5 + relative_m.x / extent.x, 0.5 - relative_m.y / extent.y);
    let texels_per_m = f32(textureDimensions(bed_light_map).y) / extent.y;
    return textureSampleLevel(
        bed_light_map,
        bed_light_sampler,
        uv,
        boat_sun_coverage_level(sigma_m * texels_per_m),
    ).rg;
}
