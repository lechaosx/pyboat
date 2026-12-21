// Draws the boats' wake ribbons into the wake field: the share of the
// water's surface their white water covers, overlapping ribbons covering the
// union of their shares.

// Keep synchronized with `EDGE_M` in wake.rs.
const WAKE_EDGE_M: f32 = 0.05;
// Aging foam opens into a net of holes streaked along the track, from noise
// cells this long along it and across it. A named trick for its look.
const WAKE_HOLE_CELL_M: vec2<f32> = vec2<f32>(0.6, 0.2);

struct WakeVertex {
    @location(0) clip: vec2<f32>,
    @location(1) lateral_m: f32,
    @location(2) along_m: f32,
    @location(3) band: vec3<f32>,
    @location(4) strip: vec2<f32>,
    @location(5) texel_m: f32,
};

struct WakeVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) lateral_m: f32,
    @location(1) along_m: f32,
    @location(2) band: vec3<f32>,
    @location(3) strip: vec2<f32>,
    @location(4) texel_m: f32,
};

@vertex
fn vertex_wake(input: WakeVertex) -> WakeVarying {
    return WakeVarying(
        vec4<f32>(input.clip, 0.0, 1.0),
        input.lateral_m,
        input.along_m,
        input.band,
        input.strip,
        input.texel_m,
    );
}

// The share of a band from `inner` to `outer` that covers `x`. Its edges fade
// linearly over twice `WAKE_EDGE_M`, or its whole width if narrower, about
// the band's edges, which keeps its area.
fn wake_band(x: f32, inner: f32, outer: f32) -> f32 {
    let edge = max(min(WAKE_EDGE_M, 0.5 * (outer - inner)), 1.0e-4);
    return clamp((x - inner) / (2.0 * edge) + 0.5, 0.0, 1.0)
        * clamp((outer - x) / (2.0 * edge) + 0.5, 0.0, 1.0);
}

fn wake_hash(cell: vec2<i32>, octave: u32) -> f32 {
    var h = (bitcast<u32>(cell.x) * 0x8da6b343u) ^ (bitcast<u32>(cell.y) * 0xd8163841u)
        ^ (octave * 0xcb1ab31fu);
    h ^= h >> 16u;
    h *= 0x7feb352du;
    h ^= h >> 15u;
    h *= 0x846ca68bu;
    h ^= h >> 16u;
    return f32(h >> 8u) / 16777216.0;
}

// Value noise over cells of uniform values, scaled to zero mean and unit
// variance at every point by the variance its interpolation weights leave.
fn wake_unit_noise(p: vec2<f32>, octave: u32) -> f32 {
    let cell = floor(p);
    let f = p - cell;
    let w = f * f * (3.0 - 2.0 * f);
    let c = vec2<i32>(cell);
    let weights = vec4<f32>((1.0 - w.x) * (1.0 - w.y), w.x * (1.0 - w.y), (1.0 - w.x) * w.y, w.x * w.y);
    let values = vec4<f32>(
        wake_hash(c, octave),
        wake_hash(c + vec2<i32>(1, 0), octave),
        wake_hash(c + vec2<i32>(0, 1), octave),
        wake_hash(c + vec2<i32>(1, 1), octave),
    ) - 0.5;
    return dot(weights, values) * inverseSqrt(dot(weights, weights) / 12.0);
}

// erf⁻¹(x) for 0 ≤ x < 1 by Giles's (2010) single-precision approximation.
fn wake_erfinv(x: f32) -> f32 {
    var w = -log((1.0 - x) * (1.0 + x));
    var p: f32;
    if w < 5.0 {
        w -= 2.5;
        p = 2.81022636e-08;
        p = 3.43273939e-07 + p * w;
        p = -3.5233877e-06 + p * w;
        p = -4.39150654e-06 + p * w;
        p = 0.00021858087 + p * w;
        p = -0.00125372503 + p * w;
        p = -0.00417768164 + p * w;
        p = 0.246640727 + p * w;
        p = 1.50140941 + p * w;
    } else {
        w = sqrt(w) - 3.0;
        p = -0.000200214257;
        p = 0.000100950558 + p * w;
        p = 0.00134934322 + p * w;
        p = -0.00367342844 + p * w;
        p = 0.00573950773 + p * w;
        p = -0.0076224613 + p * w;
        p = 0.00943887047 + p * w;
        p = 1.00167406 + p * w;
        p = 2.83297682 + p * w;
    }
    return p * x;
}

@fragment
fn fragment_wake(input: WakeVarying) -> @location(0) vec4<f32> {
    let band = input.band.z * wake_band(abs(input.lateral_m), input.band.x, input.band.x + input.band.y);
    let strip = input.strip.y * wake_band(input.lateral_m, -input.strip.x, input.strip.x);
    let expected = 1.0 - (1.0 - band) * (1.0 - strip);
    // Foam covers the water where two octaves of near-normal noise z lie
    // within ±q of zero, q = √2 erf⁻¹(share) holding the expected share:
    // fresh foam is a solid sheet, and as it ages it narrows to a net along
    // the noise's zero lines. Each texel takes the share of it within ±q,
    // with z linear across it, so strands thinner than a texel thin out
    // rather than break into dots. Compromise: the interpolated noise is
    // only near normal, so a half-aged net covers a few percent less than
    // its share.
    let p = vec2<f32>(input.along_m, input.lateral_m) / WAKE_HOLE_CELL_M;
    let z = 0.70710678 * (wake_unit_noise(p, 0u) + wake_unit_noise(2.3 * p + vec2<f32>(17.1, 5.3), 1u));
    let q = 1.41421356 * wake_erfinv(min(expected, 0.999999));
    let spread = max(fwidth(z), 1.0e-4);
    let net = clamp((q - z) / spread + 0.5, 0.0, 1.0) - clamp((-q - z) / spread + 0.5, 0.0, 1.0);
    // Holes smaller than a texel average to the expected share.
    let fade = smoothstep(0.25, 1.0, input.texel_m / WAKE_HOLE_CELL_M.y);
    return vec4<f32>(mix(net, expected, fade), 0.0, 0.0, 0.0);
}
