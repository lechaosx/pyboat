// Draws the fish near the view, seen from straight above, into the fish layer
// that components/fish.wgsl reads: their brightness times the share of the
// texel they cover, then that share.

struct FishInstance {
    @location(0) clip: vec2<f32>,
    @location(1) clip_per_m: vec2<f32>,
    @location(2) forward: vec2<f32>,
    // The length, the spine's curvature per metre, the tail beat's phase and
    // its strength.
    @location(3) body: vec4<f32>,
    // The back's brightness, how far the fish has rolled onto its side, from 0
    // to 1, and the layer's texel in metres.
    @location(4) look: vec3<f32>,
};

struct FishVarying {
    @builtin(position) position: vec4<f32>,
    // Metres from the middle of the body, forward and to the left.
    @location(0) from_middle_m: vec2<f32>,
    @location(1) @interpolate(flat) body: vec4<f32>,
    @location(2) @interpolate(flat) look: vec3<f32>,
};

@vertex
fn vertex_fish(fish: FishInstance, @builtin(vertex_index) index: u32) -> FishVarying {
    let corner = vec2<f32>(f32(index & 1u), f32(index >> 1u)) * 2.0 - 1.0;
    let from_middle_m = corner * (vec2<f32>(0.5, 0.28) * fish.body.x + fish.look.z);
    let offset_m = from_middle_m.x * fish.forward
        + from_middle_m.y * vec2<f32>(-fish.forward.y, fish.forward.x);
    return FishVarying(
        vec4<f32>(fish.clip + offset_m * fish.clip_per_m, 0.0, 1.0),
        from_middle_m,
        fish.body,
        fish.look,
    );
}

@fragment
fn fragment_fish(input: FishVarying) -> @location(0) vec4<f32> {
    let length_m = input.body.x;
    let roll = input.look.y;
    let texel_m = input.look.z;
    // Down the body from the snout, 0, to the tip of the tail, 1.
    let down = clamp(0.5 - input.from_middle_m.x / length_m, 0.0, 1.0);
    // The wave a swimming body sends backwards, about one body long, with its
    // amplitude along the body (Videler and Hess 1984, J. Exp. Biol. 109).
    let wave = (0.02 - 0.0825 * down + 0.1625 * down * down)
        * sin(6.2831853 * down - input.body.z) * input.body.w;
    let spine_m = length_m * wave
        + 0.5 * input.body.y * input.from_middle_m.x * input.from_middle_m.x;
    // A mullet's outline from above: a blunt head, widest a third down, then a
    // taper to a thin upright tail, whose fork shows as the fish rolls.
    let head = sqrt(1.0 - pow(1.0 - min(down / 0.3, 1.0), 2.0));
    let taper = max(1.0 - pow(max(down - 0.3, 0.0) / 0.58, 1.5), 0.0);
    let tail = smoothstep(0.86, 1.0, down) * (0.02 + 0.07 * roll);
    let half_m = length_m * max(0.088 * head * taper, 0.012 * step(0.05, down) + tail);
    let off_m = abs(input.from_middle_m.y - spine_m);
    let past_m = max(abs(input.from_middle_m.x) - 0.5 * length_m, 0.0);
    let cover = clamp((half_m - off_m) / texel_m + 0.5, 0.0, 1.0)
        * min(2.0 * half_m / texel_m, 1.0)
        * clamp(1.0 - past_m / texel_m, 0.0, 1.0);
    // The dark back gives way to the silver flanks.
    let side = min(off_m / max(half_m, 1e-4), 1.0);
    let brightness = min(input.look.x * (0.75 + 0.6 * side * side), 1.0);
    return vec4<f32>(brightness * cover, cover, 0.0, cover);
}
