// The simple picture's three draws: the ground on a coarse mesh, dots that float on
// the sea, and flat shapes over both. simple_trial.rs says what they show;
// `Uniforms` there lays out the state. All of it keeps to the rules of
// WebGPU's compatibility mode, the only one that many older phones offer.

struct Wave {
    wave_number_per_m: vec2<f32>,
    phase_rad: f32,
    amplitude_m: f32,
}
struct Simple {
    view_m: vec2<f32>,
    // The south-west corner of the ground's vertices from the view's centre.
    first_vertex_m: vec2<f32>,
    // Where the south-west dot would float on a calm sea. It and every second one
    // from it stay when the step doubles.
    first_dot_m: vec2<f32>,
    // The view centre's place on the grid that the hatching follows.
    center_m: vec2<f32>,
    cell_m: f32,
    pixel_m: f32,
    line_m: f32,
    step_m: f32,
    dots_across: u32,
    wave_count: u32,
    water_height_m: f32,
    sea_height_m: f32,
    // How much water the own boat needs.
    draft_m: f32,
    // The share of the light from below that rain lets through.
    rain_transmittance: f32,
    // How well the eye makes out something unlit away from the lanterns.
    seen_by_sky: f32,
    // How much shows of the dots and lines that go when the step doubles.
    finer: f32,
    water: vec4<f32>,
    stop: vec4<f32>,
    ice: vec4<f32>,
    pale: vec4<f32>,
    waves: array<Wave, 63>,
}
@group(0) @binding(0) var<uniform> simple: Simple;
@group(0) @binding(1) var ground: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
// At each vertex how well the eye makes out something unlit, from `Sight::of` in
// simple_trial.rs, and whether sea ice covers it.
@group(0) @binding(3) var sight: texture_2d<f32>;

// The share of contrast that fog leaves at 9 by 9 nodes from the view's top left
// to its bottom right.
@group(0) @binding(4) var fog: texture_2d<f32>;

// Rain hides everything below it alike, and fog where it lies. Compromise: they
// leave the color of deep water, where the light they send back would be grey
// or white.
fn through_air(color: vec3<f32>, pixel: vec2<f32>) -> vec3<f32> {
    let node = 8.0 * pixel * simple.pixel_m / simple.view_m;
    let fog_visibility = textureSampleLevel(
        fog,
        linear_sampler,
        (node + 0.5) / vec2<f32>(textureDimensions(fog)),
        0.0,
    ).r;
    return mix(simple.water.rgb, color, simple.rain_transmittance * fog_visibility);
}

fn clip(position_m: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(2.0 * position_m / simple.view_m, 0.0, 1.0);
}

struct Surface {
    @builtin(position) position: vec4<f32>,
    @location(0) position_m: vec2<f32>,
    @location(1) texel: vec2<f32>,
    @location(2) seen_and_ice: vec2<f32>,
}

@vertex
fn vertex_surface(@builtin(vertex_index) vertex: u32, @builtin(instance_index) row: u32) -> Surface {
    let cell = vec2<u32>(vertex >> 1u, row + (vertex & 1u));
    let position_m = simple.first_vertex_m + simple.cell_m * vec2<f32>(cell);
    return Surface(
        clip(position_m),
        position_m,
        vec2<f32>(cell),
        textureLoad(sight, cell, 0).rg,
    );
}

// The ground's texel at a place, or at the nearest that has one.
fn texel_at(position_m: vec2<f32>) -> vec2<f32> {
    let edge_m = 0.5 * simple.view_m;
    return (clamp(position_m, -edge_m, edge_m) - simple.first_vertex_m) / simple.cell_m;
}

// The elevation through a cubic B-spline, whose shores are round where
// linear steps between the texels would show corners. Compromise: it lowers a rock
// about as narrow as a cell and rounds a floe's edge.
fn smooth_elevation_m(texel: vec2<f32>) -> f32 {
    let first = floor(texel);
    let f = texel - first;
    let w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
    let w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
    let w3 = f * f * f / 6.0;
    let share = w0 + w1;
    // Four bilinear samples weigh the sixteen texels.
    let size = vec2<f32>(textureDimensions(ground));
    let low = (first - 0.5 + w1 / share) / size;
    let high = (first + 1.5 + w3 / (1.0 - share)) / size;
    return mix(
        mix(
            textureSampleLevel(ground, linear_sampler, high, 0.0).r,
            textureSampleLevel(ground, linear_sampler, vec2<f32>(low.x, high.y), 0.0).r,
            share.x,
        ),
        mix(
            textureSampleLevel(ground, linear_sampler, vec2<f32>(high.x, low.y), 0.0).r,
            textureSampleLevel(ground, linear_sampler, low, 0.0).r,
            share.x,
        ),
        share.y,
    );
}

// The pixel's share of a line `width_m` wide that lies `pixels` away.
fn line(pixels: f32, width_m: f32) -> f32 {
    return clamp(0.5 * width_m / simple.pixel_m + 0.5 - pixels, 0.0, 1.0);
}

// How far lanterns bring out the marks on the water where the eye makes out `seen`.
// Compromise: more than they bring out solid things close by, for dots and lines
// cover too little to look lit otherwise.
fn lantern_glow(seen: f32) -> f32 {
    let lantern = max(seen - simple.seen_by_sky, 0.0);
    return min(lantern * (1.0 + 3.0 * lantern), 1.0);
}

// The pixel's share of diagonal lines, one step apart along either axis, where
// `along_m` grows by as much from one to the next.
fn hatch(along_m: f32) -> f32 {
    let steps = along_m / simple.step_m;
    let away_m = abs(fract(steps + 0.5) - 0.5) * simple.step_m / sqrt(2.0);
    let stays = abs(fract(0.5 * steps + 0.25) - 0.25) < 0.25;
    return select(simple.finer, 1.0, stays) * line(away_m / simple.pixel_m, 1.6 * simple.line_m);
}

fn seen_at(position_m: vec2<f32>) -> f32 {
    let texels = vec2<f32>(textureDimensions(sight));
    return textureSampleLevel(sight, linear_sampler, (texel_at(position_m) + 0.5) / texels, 0.0).r;
}

// Where a piece of the water's surface is that would lie at `calm_m` on a calm sea.
// The waves carry it around as `sea_orbital_displacement_m` in ocean.rs does, and
// `Waves::displacement_m` in simple_trial.rs repeats this.
fn carried_m(calm_m: vec2<f32>) -> vec2<f32> {
    var displacement_m = vec2<f32>(0.0);
    for (var index = 0u; index < simple.wave_count; index++) {
        let wave = simple.waves[index];
        let phase = dot(wave.wave_number_per_m, calm_m) + wave.phase_rad;
        displacement_m -= wave.amplitude_m * sin(phase) * normalize(wave.wave_number_per_m);
    }
    // `depth_scale` in ocean.rs.
    let limit_m = 0.78 * max(simple.water_height_m - smooth_elevation_m(texel_at(calm_m)), 0.0);
    var share = 0.0;
    if limit_m > 0.0 && simple.sea_height_m > 0.0 {
        share = limit_m * tanh(min(simple.sea_height_m / limit_m, 20.0)) / simple.sea_height_m;
    }
    // Calm water would give away a shoal in the dark.
    return calm_m + mix(1.0, share, seen_at(calm_m)) * displacement_m;
}

@fragment
fn fragment_surface(surface: Surface) -> @location(0) vec4<f32> {
    let depth_m = simple.water_height_m - smooth_elevation_m(surface.texel);
    let slope = max(length(vec2<f32>(dpdx(depth_m), dpdy(depth_m))), 1.0e-6);
    let seen = surface.seen_and_ice.x;
    let ice = step(0.5, surface.seen_and_ice.y);
    let solid = mix(simple.stop.rgb, simple.ice.rgb, ice);
    let world_m = simple.center_m + surface.position_m;
    let lines = max(hatch(world_m.x + world_m.y), ice * hatch(world_m.x - world_m.y));

    let ashore = clamp(0.5 - depth_m / slope, 0.0, 1.0);
    let shoal = max(seen, lantern_glow(seen)) * clamp(1.0 - depth_m / simple.draft_m, 0.0, 1.0);
    let grounds = mix(shoal, seen, ashore);
    let lit_water = mix(simple.water.rgb, simple.pale.rgb, 0.2 * lantern_glow(seen));
    var color = mix(lit_water, solid, 0.2 * seen * ashore);
    color = mix(color, solid, grounds * lines);
    color = mix(color, solid, seen * line(abs(depth_m) / slope, 5.0 * simple.line_m));
    return vec4<f32>(through_air(color, surface.position.xy), 1.0);
}

struct Dot {
    @builtin(position) position: vec4<f32>,
    @location(0) from_center_m: vec2<f32>,
    @location(1) @interpolate(flat, either) radius_m: f32,
    @location(2) @interpolate(flat, either) alpha: f32,
}

@vertex
fn vertex_dot(@builtin(vertex_index) vertex: u32, @builtin(instance_index) dot_index: u32) -> Dot {
    let place = vec2<u32>(dot_index % simple.dots_across, dot_index / simple.dots_across);
    let calm_m = simple.first_dot_m + simple.step_m * vec2<f32>(place);
    let seen = seen_at(calm_m);
    let at_m = carried_m(calm_m);
    let depth_m = simple.water_height_m - smooth_elevation_m(texel_at(at_m));
    // A gap would give away an island too dark to make out.
    let hides = smoothstep(0.0, 0.02, seen);
    let afloat = mix(1.0, clamp(depth_m / 0.05, 0.0, 1.0), hides);

    let radius_m = 2.7 * simple.line_m;
    let corner = vec2<f32>(vec2<u32>(vertex & 1u, vertex >> 1u)) * 2.0 - 1.0;
    let from_center_m = corner * (radius_m + simple.pixel_m);
    return Dot(
        clip(at_m + from_center_m),
        from_center_m,
        radius_m,
        select(1.0, simple.finer, any(place % 2u == vec2<u32>(1u)))
            * afloat * mix(0.3 + 0.45 * seen, 1.0, lantern_glow(seen)),
    );
}

@fragment
fn fragment_dot(point: Dot) -> @location(0) vec4<f32> {
    let share = clamp(0.5 - (length(point.from_center_m) - point.radius_m) / simple.pixel_m, 0.0, 1.0);
    return vec4<f32>(through_air(simple.pale.rgb, point.position.xy), 1.0) * point.alpha * share;
}

struct Shape {
    @builtin(position) position: vec4<f32>,
    @location(0) from_start_m: vec2<f32>,
    @location(1) @interpolate(flat, either) length_and_radius_m: vec2<f32>,
    @location(2) color: vec4<f32>,
}

@vertex
fn vertex_shape(
    @location(0) position_m: vec2<f32>,
    @location(1) from_start_m: vec2<f32>,
    @location(2) length_and_radius_m: vec2<f32>,
    @location(3) color: vec4<f32>,
    // 1 for a mark on the water, whose places are those on a calm sea.
    @location(4) floats: f32,
) -> Shape {
    var at_m = position_m;
    if floats > 0.0 {
        at_m = carried_m(position_m);
    }
    return Shape(clip(at_m), from_start_m, length_and_radius_m, color);
}

// A line with round ends, which starts at the origin and runs along x.
@fragment
fn fragment_shape(shape: Shape) -> @location(0) vec4<f32> {
    let nearest_m = vec2<f32>(clamp(shape.from_start_m.x, 0.0, shape.length_and_radius_m.x), 0.0);
    let outside_m = distance(shape.from_start_m, nearest_m) - shape.length_and_radius_m.y;
    let share = clamp(0.5 - outside_m / simple.pixel_m, 0.0, 1.0);
    return vec4<f32>(through_air(shape.color.rgb, shape.position.xy), 1.0) * shape.color.a * share;
}
