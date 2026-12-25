// Waves at a shore, for the `surf` trial of web/src/trials.ts: their surface,
// their foam and the sand they wet, drawn once a frame for `surf-trial.wgsl` in
// the scene to read.
//
// Each wave carries every bit of water some way toward the shore and lets it
// slip back. That one displacement, `surf_carried_m`, gives the rest: foam lies
// on the water, the sheet that runs up the sand is the water that was carried
// there, thinned as it is stretched, and its edge is the water that rested at
// the waterline.

// Keep synchronized with `Frame` in surf_trial.rs.
struct SurfFrame {
    cells: vec4<f32>,
    field: vec4<f32>,
    clock: vec4<f32>,
    number: vec4<i32>,
    water: vec4<f32>,
    broad: vec4<f32>,
    lobes: vec4<f32>,
    patches: vec4<f32>,
    tongues: vec4<f32>,
};
@group(0) @binding(0) var<uniform> surf: SurfFrame;
@group(0) @binding(1) var surf_cells: texture_2d_array<f32>;
@group(0) @binding(2) var surf_sampler: sampler;
@group(0) @binding(3) var surf_coarse: texture_2d<f32>;
@group(0) @binding(4) var surf_out: texture_storage_2d<rgba16float, write>;

// The waves that still show at a place: the one about to come and those before.
const SURF_WAVES: i32 = 5;
// Those of them that still carry water.
const SURF_CARRYING: i32 = 4;
// The waves whose wet sand is told apart.
const SURF_WETTING: i32 = 7;
// Deeper water has no surf.
const SURF_DEPTH_M: f32 = 7.5;
// Texels between two places where the first pass looks for the resting water.
const SURF_COARSE: u32 = 4u;

// Where resting water lies: when the waves reach it, how much later they reach
// the waterline nearest to it, its still depth, its distance from that
// waterline, the shore's slope there and the way to it, and the sea's
// significant height and deep-water wavelength there.
struct SurfPlace {
    offset_m: vec2<f32>,
    arrival_s: f32,
    shore_lag_s: f32,
    depth_m: f32,
    shore_m: f32,
    slope: f32,
    toward: vec2<f32>,
    sea_height_m: f32,
    sea_length_m: f32,
};

fn surf_speed_m_s(depth_m: f32) -> f32 {
    return sqrt(9.81 * (max(depth_m, 0.0) + 0.35));
}

// A cubic B-spline through the cells in four reads, so that fronts have no
// corners at them.
fn surf_place(offset_m: vec2<f32>) -> SurfPlace {
    let p = (offset_m - surf.cells.xy) * surf.cells.z;
    let i = floor(p);
    let f = p - i;
    let w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
    let w1 = 2.0 / 3.0 - 0.5 * f * f * (2.0 - f);
    let w3 = f * f * f / 6.0;
    let g1 = 1.0 - w0 - w1;
    let g0 = w0 + w1;
    let size = vec2<f32>(textureDimensions(surf_cells));
    let low = (i - 0.5 + w1 / g0) / size;
    let high = (i + 1.5 + w3 / g1) / size;
    var layers: array<vec4<f32>, 2>;
    for (var layer = 0; layer < 2; layer++) {
        layers[layer] = g0.y * (g0.x * textureSampleLevel(surf_cells, surf_sampler, vec2<f32>(low.x, low.y), layer, 0.0)
            + g1.x * textureSampleLevel(surf_cells, surf_sampler, vec2<f32>(high.x, low.y), layer, 0.0))
            + g1.y * (g0.x * textureSampleLevel(surf_cells, surf_sampler, vec2<f32>(low.x, high.y), layer, 0.0)
            + g1.x * textureSampleLevel(surf_cells, surf_sampler, vec2<f32>(high.x, high.y), layer, 0.0));
    }
    let depth_m = surf.clock.w - layers[0].z;
    let rise = layers[1].xy;
    let slope = max(length(rise), 0.01);
    // As if the shore ran on at this slope, over which `surf_speed_m_s`
    // integrates to this.
    let shore_m = depth_m / slope;
    let lag_s = select(
        shore_m / surf_speed_m_s(0.0),
        2.0 / (9.81 * slope) * (surf_speed_m_s(depth_m) - surf_speed_m_s(0.0)),
        depth_m > 0.0,
    );
    return SurfPlace(offset_m, layers[0].x + layers[0].y, lag_s, depth_m, shore_m, slope,
        rise / max(length(rise), 1.0e-4), surf.cells.w * layers[0].w, layers[1].z);
}

// What one numbered wave keeps about a place, in short crests: its height
// before it feels the bottom, and as evened out for the sand, how late it
// comes, its foam's own shift, and how far its tongues run.
struct SurfCrest {
    before: i32,
    set_out: f32,
    at_shore: f32,
    late_s: f32,
    tongue: f32,
    seed: vec2<f32>,
};

fn surf_first(place: SurfPlace) -> i32 {
    return i32(floor((place.arrival_s - surf.clock.x) / surf.clock.y)) + 1;
}

// The wave that set out `before` waves before the latest, about `place`.
fn surf_crest(place: SurfPlace, before: i32) -> SurfCrest {
    let hashed = foam_hash(vec2<i32>(surf.number.x - before, 7), 40u);
    let seed = 400.0 * vec2<f32>(hashed[0].x, hashed[1].x);
    // Crests are short: a wave's height and course vary along it, so it breaks
    // in places and its front runs aslant.
    let broad = foam_noise(surf.broad.xy + surf.broad.z * place.offset_m + seed, 41u);
    let lobes = foam_noise(surf.lobes.xy + surf.lobes.z * place.offset_m + seed.yx, 42u);
    // Rayleigh-distributed heights, as random waves have (Longuet-Higgins 1952),
    // about a root mean square of the significant height over the root of two.
    let rank = 0.02 + 0.96 * hashed[0].y;
    let set_out = 0.7071 * sqrt(-log(1.0 - rank));
    let along = clamp(1.0 + 0.5 * broad.x + 0.2 * lobes.x, 0.15, 1.9);
    // Shallow water turns a crest toward the shore and, by breaking what stands
    // too high, evens out its height. Without either the edge on the sand runs
    // in straight slants that meet in corners.
    // Compromise: how much is chosen by eye.
    let at_shore = set_out * mix(1.0, along, 0.35);
    let skew = mix(0.3, 1.0, smoothstep(0.0, 2.5, place.depth_m));
    let late_s = surf.clock.y * (0.5 * (hashed[1].y - 0.5) + 0.3 * skew * broad.y) + 0.3 * skew * lobes.y;
    // Its edge on the sand runs in lobes besides, alike all the way up: of two
    // sheets that overlap, the one that reaches farther shows. Their sizes are
    // chosen by eye.
    var tongue = 1.0;
    if abs(place.shore_m) < 8.0 {
        let foot_m = place.offset_m + place.shore_m * place.toward;
        let coarse = foam_noise(surf.tongues.xy + surf.tongues.z * foot_m + seed, 43u);
        let fine = foam_noise(4.0 * (surf.tongues.xy + surf.tongues.z * foot_m) + seed.yx, 50u);
        let farther = 0.14 * max(coarse.x, coarse.y) + 0.03 * max(fine.x, fine.y) - 0.08;
        tongue = clamp(1.0 + (1.0 - smoothstep(4.0, 8.0, abs(place.shore_m))) * farther, 0.6, 1.4);
    }
    return SurfCrest(before, set_out * along, at_shore, late_s, tongue, seed);
}

// One wave at a place.
struct SurfWave {
    // Since its crest reached the place, and the waterline nearest to it.
    since_s: f32,
    shore_since_s: f32,
    // Its height before the shallows limit it, and once they do.
    height_m: f32,
    limited_m: f32,
    // The height that throws it up the sand.
    thrown_m: f32,
    // How far it breaks, from 0 to 1.
    breaking: f32,
    // How long half its crest takes to pass.
    half_s: f32,
    tongue: f32,
};

fn surf_wave(place: SurfPlace, crest: SurfCrest) -> SurfWave {
    let depth_m = max(place.depth_m, 0.05);
    // Green's law from where the wave feels the bottom.
    let grown_m = place.sea_height_m * clamp(sqrt(sqrt(place.sea_length_m * 0.05 / max(depth_m, 0.3))), 0.9, 1.8);
    let height_m = crest.set_out * grown_m;
    let limit_m = 0.78 * depth_m;
    let limited_m = limit_m * tanh(height_m / limit_m);
    let breaking = smoothstep(0.8, 1.15, height_m / limit_m);
    let since_s = surf.clock.x + f32(crest.before) * surf.clock.y - place.arrival_s - crest.late_s;
    // A solitary wave's crest, which narrows as the wave feels the bottom, so
    // swell shows only where it shoals.
    let half_m = sqrt(4.0 * depth_m * depth_m * depth_m / (3.0 * max(limited_m, 0.02)));
    let half_s = clamp(half_m / surf_speed_m_s(depth_m), 0.2, 0.16 * surf.clock.y);
    return SurfWave(since_s, since_s - place.shore_lag_s, height_m, limited_m, crest.at_shore * grown_m, breaking, half_s, crest.tongue);
}

// How far up the shore the last of the wave climbs, and how long that takes:
// thrown up the slope and pulled back by its weight (Shen and Meyer 1963, J.
// Fluid Mech. 16) to Stockdon et al.'s (2006, Coastal Eng. 53) run-up, which
// `wave_run_up_m` in ocean-waves.wgsl takes for wet ground, for the height of
// this wave.
// Compromise: on a gentle shore it turns back within about a period, standing
// in for friction.
fn surf_climb(wave: SurfWave, place: SurfPlace) -> vec2<f32> {
    let slope = min(place.slope, 0.16);
    let scale_m = sqrt(place.sea_height_m * place.sea_length_m);
    let run_up_m = 1.1 * (0.35 * slope * scale_m + 0.5 * scale_m * sqrt(0.563 * slope * slope + 0.004))
        * clamp(wave.thrown_m / max(1.82 * place.sea_height_m, 0.01), 0.12, 1.3);
    let speed_m_s = sqrt(2.0 * 9.81 * run_up_m);
    let up_s = max(min(speed_m_s / (9.81 * slope), 0.5 * surf.clock.y), 0.05);
    return vec2<f32>(0.5 * speed_m_s * up_s * wave.tongue, up_s);
}

// It runs down 1.35 times as long as up (Conley and Griffin 2004, J.
// Geophys. Res. 109).
const SURF_DOWN: f32 = 1.35;

// How long the roller on a breaking front takes to pass. It is 2.9 times as
// long as the wave is high (Duncan 1981, which Martins et al. 2018, J.
// Geophys. Res. 123, find in the surf zone too).
fn surf_roller_s(wave: SurfWave, place: SurfPlace) -> f32 {
    return 0.05 + 2.9 * wave.limited_m / surf_speed_m_s(place.depth_m);
}

// How far this wave has carried the water that rests at `place` toward the
// shore.
fn surf_carried_m(wave: SurfWave, place: SurfPlace) -> f32 {
    let depth_m = max(place.depth_m, 0.05);
    // The water under a crest moves at its speed times height over depth.
    let whole_m = 2.0 * wave.half_s * surf_speed_m_s(depth_m) * min(wave.limited_m / (depth_m + wave.limited_m), 0.45);
    let rise = 0.5 + 0.5 * tanh((wave.since_s - 0.3 * wave.half_s) / (wave.half_s * mix(1.0, 0.7, wave.breaking)));
    let back = 1.0 - smoothstep(0.12, 0.95, wave.since_s / surf.clock.y);
    let climb = surf_climb(wave, place);
    let from_top = (wave.shore_since_s / climb.y - 1.0) / select(SURF_DOWN, 1.0, wave.shore_since_s < climb.y);
    let thrown = max(1.0 - from_top * from_top, 0.0);
    // The water behind the edge follows it, the less the farther off it rests.
    let follows = exp(-max(place.shore_m, 0.0) / max(0.8 * climb.x, 1.5));
    // Compromise: squared, which `surf_wets` undoes, so that the edge leaves the
    // waterline and settles there gently. A thrown body would do both at full
    // speed, and where a wave comes later along the shore that shows as a corner.
    return max(whole_m * rise * back * smoothstep(0.0, 0.3, place.depth_m), climb.x * thrown * thrown * follows);
}

var<private> surf_crests: array<SurfCrest, SURF_WAVES>;

fn surf_take_crests(place: SurfPlace, count: i32) {
    let first = surf_first(place);
    for (var k = 0; k < count; k++) {
        surf_crests[k] = surf_crest(place, first + k - 1);
    }
}

// How much farther than `back_m` waves carry the water that rests that far
// from `offset_m` against the way `toward` the shore.
fn surf_excess_m(offset_m: vec2<f32>, toward: vec2<f32>, back_m: f32) -> f32 {
    let place = surf_place(offset_m - back_m * toward);
    var carried = 0.0;
    for (var k = 0; k < SURF_CARRYING; k++) {
        let carried_m = surf_carried_m(surf_wave(place, surf_crests[k]), place);
        // The wave that carries water farthest wins, but for a rounding where
        // two meet, which would otherwise leave sharp corners in the run-up's
        // edge.
        let round_m = max(min(3.0, 0.7 * (carried + carried_m)), 1.0e-3);
        let near = max(1.0 - abs(carried - carried_m) / round_m, 0.0);
        carried = max(carried, carried_m) + 0.25 * round_m * near * near;
    }
    return carried - back_m;
}

// Whether waves can show or have wetted the sand at a place.
fn surf_shows(place: SurfPlace) -> bool {
    return place.sea_height_m > 0.01 && place.depth_m < SURF_DEPTH_M && place.shore_m > -surf.field.w - 2.0;
}

// The farthest that water seen at `seen` can have been carried.
fn surf_farthest_m(seen: SurfPlace) -> f32 {
    return surf.field.w * exp(-max(seen.shore_m, 0.0) / max(0.8 * surf.field.w, 1.5)) + 3.0;
}

// Finds how far the water seen on a coarse grid was carried. Water farther from
// the shore is carried less, so one place of rest fits each place seen.
@compute @workgroup_size(8, 8)
fn surf_find(@builtin(global_invocation_id) id: vec3<u32>) {
    let offset_m = surf.field.xy + f32(SURF_COARSE) * surf.field.z * vec2<f32>(id.xy);
    let seen = surf_place(offset_m);
    var near_m = 0.0;
    if surf_shows(seen) {
        surf_take_crests(seen, SURF_CARRYING);
        if surf_excess_m(offset_m, seen.toward, 0.0) > 0.0 {
            var far_m = surf_farthest_m(seen);
            for (var step = 0; step < 7; step++) {
                let back_m = 0.5 * (near_m + far_m);
                let farther = surf_excess_m(offset_m, seen.toward, back_m) > 0.0;
                near_m = select(near_m, back_m, farther);
                far_m = select(back_m, far_m, farther);
            }
            near_m = 0.5 * (near_m + far_m);
        }
    }
    textureStore(surf_out, id.xy, vec4<f32>(near_m, 0.0, 0.0, 0.0));
}

// The share of the sea's own waves that surf has taken over: where the waves
// are high for the depth, they are the ones the map brings in.
fn surf_takes(place: SurfPlace) -> f32 {
    return smoothstep(0.2, 0.6, place.sea_height_m / max(place.depth_m, 0.01));
}

// How damp the sand is that the latest waves reached, 1 while it is, with up
// to 1 more for the film of water that a wave leaves on it.
fn surf_wets(seen: SurfPlace) -> f32 {
    let up_m = max(-seen.shore_m, 0.0);
    let waterline = surf_place(seen.offset_m - up_m * seen.toward);
    let first = surf_first(waterline);
    // Compromise: sand drains within seconds high on the beach, and near the
    // water, where the ground is full, in about 10 s; the film's life stands in
    // for that, chosen from two drone videos.
    let film_s = mix(9.0, 5.0, smoothstep(0.0, 0.3, -seen.depth_m));
    let soft_m = max(1.5 * surf.field.z, 0.06);
    var damp = 0.0;
    var film = 0.0;
    for (var k = 1; k < SURF_WETTING; k++) {
        let wave = surf_wave(waterline, surf_crest(waterline, first + k - 1));
        let climb = surf_climb(wave, waterline);
        let reaches = saturate((climb.x - up_m) / soft_m + 0.5);
        let turn = sqrt(max(1.0 - sqrt(up_m / climb.x), 0.0));
        let since_s = wave.shore_since_s;
        if reaches > 0.0 && since_s > climb.y * (1.0 - turn) {
            let left_s = max(since_s - climb.y * (1.0 + SURF_DOWN * turn), 0.0);
            film = max(film, reaches * exp(-left_s / film_s));
            damp = max(damp, reaches * (1.0 - smoothstep(3.6, 5.0, since_s / surf.clock.y)));
        }
    }
    return damp + min(film, damp);
}

// The three regions of the field beside the wake's, in quarters of the texture.
// Keep synchronized with `sample_surf_trial` in surf-trial.wgsl.
fn surf_write(texel: vec2<u32>, state: vec4<f32>, slope: vec4<f32>, foam: vec4<f32>) {
    let quarter = textureDimensions(surf_out) / 2u;
    textureStore(surf_out, texel + vec2<u32>(quarter.x, 0u), state);
    textureStore(surf_out, texel + vec2<u32>(0u, quarter.y), slope);
    textureStore(surf_out, texel + quarter, foam);
}

@compute @workgroup_size(8, 8)
fn surf_draw(@builtin(global_invocation_id) id: vec3<u32>) {
    // The last groups reach beyond the region, into the next.
    if any(id.xy >= textureDimensions(surf_out) / 2u) {
        return;
    }
    let texel = vec2<f32>(id.xy) + 0.5;
    let offset_m = surf.field.xy + surf.field.z * texel;
    let seen = surf_place(offset_m);
    if !surf_shows(seen) {
        surf_write(id.xy, vec4<f32>(0.0, 0.0, 0.0, seen.depth_m), vec4<f32>(0.0), vec4<f32>(0.0));
        return;
    }
    // The search ends with two tries from the coarse grid's place, and the
    // waves' crests are taken from there, which is close to where they rest.
    let coarse_uv = (texel / f32(SURF_COARSE) + 0.5) / vec2<f32>(textureDimensions(surf_coarse));
    var back_m = textureSampleLevel(surf_coarse, surf_sampler, coarse_uv, 0.0).x;
    surf_take_crests(surf_place(offset_m - back_m * seen.toward), SURF_WAVES);
    let excess_m = surf_excess_m(offset_m, seen.toward, back_m);
    // Stretched water thins.
    var stretch = 1.0;
    if back_m > 0.0 || excess_m > 0.0 {
        let step_m = select(-1.0, 1.0, excess_m > 0.0) * max(0.5 * abs(excess_m), 0.15);
        let next_m = surf_excess_m(offset_m, seen.toward, back_m + step_m);
        stretch = clamp((excess_m - next_m) / step_m, 0.5, 20.0);
        back_m = clamp(back_m + excess_m / stretch, 0.0, surf_farthest_m(seen));
    }
    let rest = surf_place(offset_m - back_m * seen.toward);
    let sheet_m = rest.depth_m / stretch;
    var wet = 0.0;
    if seen.depth_m < 0.05 {
        wet = surf_wets(seen);
    }
    if rest.shore_m < -1.0 {
        surf_write(id.xy, vec4<f32>(0.0, back_m * seen.toward, sheet_m), vec4<f32>(0.0, 0.0, wet, 0.0), vec4<f32>(0.0));
        return;
    }

    let place_m = surf.water.xy + surf.water.z * rest.offset_m;
    let speed_m_s = surf_speed_m_s(rest.depth_m);
    // Compromise: the first water up the sand carries what the wave gathered.
    let edge = exp(-max(rest.shore_m, 0.0) / 0.6);
    var height_m = 0.0;
    var fall_per_s = 0.0;
    var churn = vec2<f32>(0.0);
    var rough = 0.0;
    var foam = vec3<f32>(0.0);
    for (var k = 0; k < SURF_WAVES; k++) {
        let crest = surf_crests[k];
        let wave = surf_wave(rest, crest);
        let front_s = wave.half_s * mix(1.0, 0.35, wave.breaking);
        let x = clamp(wave.since_s / select(wave.half_s, front_s, wave.since_s < 0.0), -9.0, 9.0);
        let solitary = 1.0 / (cosh(x) * cosh(x));
        let falls_s = 0.2 * surf.clock.y;
        let bore = exp(-max(wave.since_s, 0.0) / falls_s);
        let behind = wave.since_s >= 0.0;
        let shape = select(solitary, mix(solitary, bore, wave.breaking), behind);
        let solitary_rate = -2.0 * solitary * tanh(x) / select(wave.half_s, front_s, !behind);
        let rate = select(solitary_rate, mix(solitary_rate, -bore / falls_s, wave.breaking), behind);
        height_m += wave.limited_m * shape;
        fall_per_s += wave.limited_m * rate;
        // The roller tumbles in lumps that lag behind the front, and it and
        // the wave's steep face are rough.
        // Compromise: noise in place of eddies, its size and slope chosen by eye.
        let roller_s = surf_roller_s(wave, rest);
        let since_front = max(wave.since_s + 0.3 * wave.half_s, 0.0) / roller_s;
        let tumbles = wave.breaking * smoothstep(0.0, 0.15, since_front) * exp(-0.4 * since_front * since_front);
        if tumbles > 0.01 {
            let lumps_m = place_m - 0.8 * speed_m_s * wave.since_s * rest.toward;
            churn += tumbles * (foam_noise(1.5 * lumps_m + crest.seed, 47u) + 0.6 * foam_noise(4.0 * lumps_m, 48u));
        }
        rough += max(tumbles, solitary * smoothstep(0.1, 0.4, wave.limited_m * abs(rate) / speed_m_s));

        // A roller reaches down to the front's toe.
        let age_s = wave.since_s + 0.5 * wave.half_s;
        if wave.breaking <= 0.0 || age_s <= 0.0 {
            continue;
        }
        // Each wave tears its foam in a pattern of its own, on lattices that
        // repeat with FOAM_PATTERN_M in surf_trial.rs.
        let own_m = place_m + 0.31 * crest.seed;
        let rags = foam_noise(0.5 * vec2<f32>(2.0 * own_m.x - own_m.y, own_m.x + 2.0 * own_m.y), 44u);
        let patches = foam_noise(surf.patches.xy + surf.patches.z * rest.offset_m + crest.seed, 46u);
        // The roller on the front is nearly solid white. It leaves the more
        // foam the higher the wave stood.
        let full = smoothstep(0.03, 0.45, wave.limited_m + 0.4 * edge + 0.12 * exp(-max(rest.shore_m, 0.0) / 3.0));
        let white_s = wave.breaking * roller_s + 1.2 * edge;
        let tumbling = full * exp(-pow(age_s / white_s, 3.0)) * smoothstep(0.0, 0.05, age_s);
        let left = wave.breaking * full * clamp(0.66 + 0.24 * patches.x + 0.14 * rags.x, 0.0, 0.95);
        let decays = age_s / surf.clock.z;
        let dense = exp(-decays);
        // The last streaks go before their wave is forgotten.
        let film = 0.2222 * (exp(-0.1 * decays) - dense) * (1.0 - smoothstep(1.8, 3.1, age_s / surf.clock.y));
        // A wave starts to leave foam here and there, not along a line.
        let torn = smoothstep(0.8, 1.15, wave.height_m / (0.78 * max(rest.depth_m, 0.05)) + 0.22 * patches.y + 0.08 * rags.y);
        let cover = min(
            mix(left * torn * vec2<f32>(dense, dense + film), vec2<f32>(clamp(0.9 + 0.07 * rags.x, 0.0, 0.98)), tumbling * torn),
            vec2<f32>(0.98),
        );
        let aerated = wave.breaking * torn * full * exp(-1.6 * decays) * saturate(0.8 + 0.3 * rags.x);
        foam.z = max(foam.z, aerated);
        if cover.y >= 0.0008 {
            foam = max(foam, vec3<f32>(foam_stored(own_m, cover, rest.toward), 0.0));
        }
    }
    let shown = (1.0 - smoothstep(5.0, SURF_DEPTH_M, rest.depth_m)) * smoothstep(0.0, 0.25, rest.depth_m);
    // The wave runs on, so its slope is its rise in time over its speed.
    let gradient = -seen.toward * clamp(shown * fall_per_s / speed_m_s, -0.6, 0.6);
    surf_write(
        id.xy,
        vec4<f32>(shown * height_m, back_m * seen.toward, sheet_m),
        vec4<f32>(gradient + 0.12 * shown * churn, wet, shown * saturate(rough)),
        vec4<f32>(foam, surf_takes(rest)),
    );
}
