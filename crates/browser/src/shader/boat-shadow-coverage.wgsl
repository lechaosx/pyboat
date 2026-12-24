// The boats' cover of the Sun's beam on the coverage map's level plane, then
// the map's mip levels.

@group(0) @binding(0) var coverage_finer: texture_2d<f32>;
@group(0) @binding(1) var coverage_finer_sampler: sampler;

struct CoverageVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vertex_coverage(@builtin(vertex_index) index: u32) -> CoverageVertex {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return CoverageVertex(vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0), uv);
}

// The share of the texel's area whose beam passes the boats, at a 4 × 4 grid
// of points, and in the second channel all of it, before the birds take theirs.
// The plane lies beneath every caster, so any caster the Sun's depth map holds
// along a point's beam hides it.
@fragment
fn fragment_coverage(input: CoverageVertex) -> @location(0) vec4<f32> {
    let map = boat_shadow_frame.coverage;
    let texel = vec2<f32>(dpdx(input.uv.x), dpdy(input.uv.y));
    let size = vec2<i32>(textureDimensions(boat_shadow_maps));
    var open = 0.0;
    for (var sample = 0u; sample < 16u; sample++) {
        let offset = (vec2<f32>(f32(sample & 3u), f32(sample >> 2u)) - 1.5) / 4.0;
        let plane_m = map.xy + (input.uv + offset * texel) / map.z;
        let clip = (boat_shadow_frame.matrices[0] * vec4<f32>(plane_m, map.w, 1.0)).xy;
        let p = vec2<i32>(floor((vec2<f32>(0.5, -0.5) * clip + 0.5) * vec2<f32>(size)));
        let inside = all(p >= vec2<i32>(0)) && all(p < size);
        let depth = textureLoad(boat_shadow_maps, clamp(p, vec2<i32>(0), size - 1), 0, 0);
        open += select(1.0, select(0.0, 1.0, depth == 1.0), inside);
    }
    return vec4<f32>(open / 16.0, 1.0, 0.0, 1.0);
}

// Four bilinear taps three quarters of a finer texel off the centre weigh the
// finer texels 1 3 3 1 along each axis: a tent, whose coarse levels show none
// of a box filter's blocks.
@fragment
fn fragment_coverage_mip(input: CoverageVertex) -> @location(0) vec4<f32> {
    let step = 0.75 / vec2<f32>(textureDimensions(coverage_finer));
    return 0.25 * (textureSampleLevel(coverage_finer, coverage_finer_sampler, input.uv - step, 0.0)
        + textureSampleLevel(coverage_finer, coverage_finer_sampler, input.uv + step, 0.0)
        + textureSampleLevel(coverage_finer, coverage_finer_sampler, input.uv + vec2<f32>(step.x, -step.y), 0.0)
        + textureSampleLevel(coverage_finer, coverage_finer_sampler, input.uv + vec2<f32>(-step.x, step.y), 0.0));
}
