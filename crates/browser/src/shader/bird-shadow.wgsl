// Takes the birds' cover from the Sun's beam on the coverage map's level plane.

// Keep synchronized with `BIRD_SHADOW_SUNS` and `COVERAGE_TEXELS` in boat_shadows.rs.
const BIRD_SHADOW_SUNS: u32 = 17u;
const COVERAGE_TEXELS: f32 = 512.0;

// Each instance casts the bird from one point of the Sun's disc, 4.65 mrad in
// radius, and takes that point's share of the light, so the shadow softens
// with the bird's height as the disc blurs it.
@vertex
fn vertex_bird_shadow(
    @location(0) position_m: vec3<f32>,
    @builtin(instance_index) instance: u32,
) -> @builtin(position) vec4<f32> {
    let sun = boat_shadow_frame.bird_sun.xyz;
    let radius = 0.00465 * sqrt((f32(instance) + 0.5) / f32(BIRD_SHADOW_SUNS));
    let angle = 2.399963 * f32(instance);
    let right = normalize(vec3<f32>(-sun.y, sun.x + 1e-6, 0.0));
    let point = sun + radius * (cos(angle) * right + sin(angle) * cross(sun, right));
    // Each also lands elsewhere within a texel, which smooths the edges.
    let within = fract(f32(instance) * vec2<f32>(0.7548777, 0.5698403)) - 0.5;
    let uv = boat_sun_coverage_uv(position_m, point) + within / COVERAGE_TEXELS;
    return vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}

@fragment
fn fragment_bird_shadow() -> @location(0) vec4<f32> {
    return vec4<f32>(vec2<f32>(1.0 / f32(BIRD_SHADOW_SUNS)), 0.0, 0.0);
}
