// The simple picture's two draws: the sea and ground on a coarse mesh, and flat
// shapes over it. simple_trial.rs says what they show; `Uniforms` there lays out
// the state.
const GRID_STEP_M = 2.0;
// How many pixels apart grid lines may come before the grid gets coarser.
const GRID_PIXELS = 24.0;
// Where the water changes color. A boat grounds in less water than the last
// step's, so none of them tells where.
const DEPTH_STEPS_M = vec3<f32>(5.0, 2.0, 1.0);
// How much more the drawn grid is squeezed than the water.
// Compromise: a gale's long waves would hardly show otherwise. Measured from the
// view's centre, so the water beside the boat still passes at its true speed.
const EXAGGERATION = 2.8;
// Waves much shorter than this barely lift a hull and make no crest here.
const HULL_M = 1.5;

struct Wave {
    wave_number_per_m: vec2<f32>,
    phase_rad: f32,
    amplitude_m: f32,
}
struct Simple {
    view_m: vec2<f32>,
    // The south-west corner of the vertices from the view's centre.
    first_vertex_m: vec2<f32>,
    // The view centre's place on the grid that drifts with the water.
    drifting_m: vec2<f32>,
    // How far the waves have moved the water at the view's centre.
    center_displacement_m: vec2<f32>,
    cell_m: f32,
    pixel_m: f32,
    line_m: f32,
    water_height_m: f32,
    sea_height_m: f32,
    // The share of the light from below that rain lets through.
    rain_transmittance: f32,
    // Where most of the sea runs to, anticlockwise from east.
    travel_rad: f32,
    wave_count: u32,
    // Water from the deepest step to the shallowest.
    water: array<vec4<f32>, 4>,
    stop: vec4<f32>,
    stop_edge: vec4<f32>,
    pale: vec4<f32>,
    waves: array<Wave, 63>,
}
@group(0) @binding(0) var<uniform> simple: Simple;
@group(0) @binding(1) var ground: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
// How well the eye makes out something unlit at each vertex, from `Sight::of` in
// simple_trial.rs.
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
    return mix(simple.water[0].rgb, color, simple.rain_transmittance * fog_visibility);
}

fn clip(position_m: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(2.0 * position_m / simple.view_m, 0.0, 1.0);
}

struct Surface {
    @builtin(position) position: vec4<f32>,
    @location(0) position_m: vec2<f32>,
    // Where the vertex lies on the grid the waves carry.
    @location(1) carried_m: vec2<f32>,
    @location(2) texel: vec2<f32>,
    // The waves' height, its slope the way they travel, and how that slope
    // changes along and across that way.
    @location(3) wave: vec4<f32>,
    @location(4) seen: f32,
}

@vertex
fn vertex_surface(@builtin(vertex_index) vertex: u32, @builtin(instance_index) row: u32) -> Surface {
    let cell = vec2<u32>(vertex >> 1u, row + (vertex & 1u));
    let position_m = simple.first_vertex_m + simple.cell_m * vec2<f32>(cell);
    let depth_m = simple.water_height_m - textureLoad(ground, cell, 0).r;
    var displacement_m = vec2<f32>(0.0);
    let travel = vec2<f32>(cos(simple.travel_rad), sin(simple.travel_rad));
    var wave_shape = vec4<f32>(0.0);
    for (var index = 0u; index < simple.wave_count; index++) {
        let wave = simple.waves[index];
        let phase = dot(wave.wave_number_per_m, position_m) + wave.phase_rad;
        let sine = wave.amplitude_m * sin(phase);
        displacement_m -= sine * normalize(wave.wave_number_per_m);
        let across = wave.wave_number_per_m * HULL_M;
        let lift = exp(-dot(across, across));
        let along = dot(wave.wave_number_per_m, travel);
        let sideways = dot(wave.wave_number_per_m, vec2<f32>(-travel.y, travel.x));
        let height_m = wave.amplitude_m * cos(phase);
        wave_shape += lift
            * vec4<f32>(height_m, -along * sine, -along * vec2<f32>(along, sideways) * height_m);
    }
    // `depth_scale` in ocean.rs.
    let limit_m = 0.78 * max(depth_m, 0.0);
    var share = 0.0;
    if limit_m > 0.0 && simple.sea_height_m > 0.0 {
        share = limit_m * tanh(min(simple.sea_height_m / limit_m, 20.0)) / simple.sea_height_m;
    }
    let visible = textureLoad(sight, cell, 0).r;
    // Calm water would give away a shoal in the dark.
    share = mix(1.0, share, visible);
    let bent_m = share * displacement_m;
    return Surface(
        clip(position_m),
        position_m,
        simple.drifting_m + position_m
            - simple.center_displacement_m - EXAGGERATION * (bent_m - simple.center_displacement_m),
        vec2<f32>(cell),
        share * wave_shape,
        visible,
    );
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

// The pixel's share of a square grid's lines.
fn grid(at_m: vec2<f32>, step_m: f32) -> f32 {
    let slope = max(sqrt(dpdx(at_m) * dpdx(at_m) + dpdy(at_m) * dpdy(at_m)), vec2<f32>(1.0e-6));
    let pixels = abs(fract(at_m / step_m + 0.5) - 0.5) * step_m / slope;
    return line(min(pixels.x, pixels.y), simple.line_m);
}

// How strongly a wave's crest shows: a band with a crisp edge the way the wave
// runs, which fades out behind, wider and stronger the higher the crest is.
fn crest(wave: vec4<f32>) -> f32 {
    let height_m = max(wave.x, 0.0);
    if wave.z >= 0.0 {
        return 0.0;
    }
    // The slope falls to nothing at the top.
    let change = length(wave.zw);
    let ahead_m = -wave.y / change;
    // A top that runs along the way of the sea belongs to no wave of it.
    let square = wave.z * wave.z / (change * change);
    let front = 1.0 - smoothstep(0.0, 0.15, ahead_m);
    let behind = exp(min(ahead_m, 0.0) / (0.3 + 0.5 * height_m));
    return 0.5 * height_m / (height_m + 0.4) * square * front * behind;
}

@fragment
fn fragment_surface(surface: Surface) -> @location(0) vec4<f32> {
    let depth_m = simple.water_height_m - smooth_elevation_m(surface.texel);
    let slope = max(length(vec2<f32>(dpdx(depth_m), dpdy(depth_m))), 1.0e-6);
    let visible = surface.seen;

    // Little light comes back up through water, so darkness hides the bed first.
    let steps = visible * visible * clamp(0.5 - (depth_m - DEPTH_STEPS_M) / slope, vec3<f32>(0.0), vec3<f32>(1.0));
    var water = simple.water[0].rgb;
    water = mix(water, simple.water[1].rgb, steps.x);
    water = mix(water, simple.water[2].rgb, steps.y);
    water = mix(water, simple.water[3].rgb, steps.z);
    let level = max(ceil(0.5 * log2(GRID_PIXELS * simple.pixel_m / GRID_STEP_M)), 0.0);
    let lines = grid(surface.carried_m, GRID_STEP_M * exp2(2.0 * level));
    let height_m = surface.wave.x;
    let lit = 0.34 + 0.26 * height_m / (abs(height_m) + 0.8);
    water = mix(water, simple.pale.rgb, (0.5 + 0.5 * visible) * max(lit * lines, crest(surface.wave)));

    let color = mix(water, simple.stop.rgb, visible * clamp(0.5 - depth_m / slope, 0.0, 1.0));
    let edge = line(abs(depth_m) / slope, 2.4 * simple.line_m);
    return vec4<f32>(
        through_air(mix(color, simple.stop_edge.rgb, visible * edge), surface.position.xy),
        1.0,
    );
}

struct Shape {
    @builtin(position) position: vec4<f32>,
    @location(0) from_start_m: vec2<f32>,
    @location(1) @interpolate(flat) length_and_radius_m: vec2<f32>,
    @location(2) color: vec4<f32>,
}

@vertex
fn vertex_shape(
    @location(0) position_m: vec2<f32>,
    @location(1) from_start_m: vec2<f32>,
    @location(2) length_and_radius_m: vec2<f32>,
    @location(3) color: vec4<f32>,
) -> Shape {
    return Shape(clip(position_m), from_start_m, length_and_radius_m, color);
}

// A line with round ends, which starts at the origin and runs along x.
@fragment
fn fragment_shape(shape: Shape) -> @location(0) vec4<f32> {
    let nearest_m = vec2<f32>(clamp(shape.from_start_m.x, 0.0, shape.length_and_radius_m.x), 0.0);
    let outside_m = distance(shape.from_start_m, nearest_m) - shape.length_and_radius_m.y;
    let share = clamp(0.5 - outside_m / simple.pixel_m, 0.0, 1.0);
    return vec4<f32>(through_air(shape.color.rgb, shape.position.xy), 1.0) * shape.color.a * share;
}
