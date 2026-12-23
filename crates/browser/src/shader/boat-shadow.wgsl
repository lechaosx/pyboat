@group(0) @binding(0) var<uniform> light_projection: mat4x4<f32>;
@group(1) @binding(0) var image: texture_2d<f32>;
@group(1) @binding(1) var image_sampler: sampler;

struct ShadowVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) coverage: f32,
    @location(2) opaque: f32,
    @location(3) foundering: vec2<f32>,
};

@vertex
fn vertex(@location(0) position: vec3<f32>, @location(1) color: vec3<f32>, @location(2) coverage_or_projected_sheer_m: f32, @location(3) foundering: vec2<f32>) -> ShadowVertex {
    let coverage = select(coverage_or_projected_sheer_m, 1.0, color.z >= 0.0);
    return ShadowVertex(light_projection * vec4<f32>(position, 1.0), color.xy, coverage, select(0.0, 1.0, color.z < -1.5), foundering);
}

@fragment
fn fragment(input: ShadowVertex) {
    let alpha = textureSample(image, image_sampler, input.uv).a;
    if max(input.opaque, alpha) * input.coverage < 0.5 || input.foundering.x < 0.0 {
        discard;
    }
}
