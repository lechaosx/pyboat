// How the shares of ground a spot's causes give fall into whole covers:
// ragged patches, stones, tussocks and crowns. Each step keeps the mean share,
// and what the footprint cannot resolve stays a share, so the ground keeps its
// colour at every zoom.

const ROCK_COVER_NOISE_FIELD: u32 = 73u;
const SEDIMENT_COVER_NOISE_FIELD: u32 = 74u;
const TIDAL_COVER_NOISE_FIELD: u32 = 75u;
const BARE_COVER_NOISE_FIELD: u32 = 76u;
const CURED_COVER_NOISE_FIELD: u32 = 77u;
const SNOW_COVER_NOISE_FIELD: u32 = 78u;
const WRACK_NOISE_FIELD: u32 = 79u;
const STONE_NOISE_FIELD: u32 = 80u;
const CROWN_NOISE_FIELD: u32 = 81u;
const LEAF_NOISE_FIELD: u32 = 82u;
const STONE_OUTLINE_NOISE_FIELD: u32 = 83u;
const CROWN_OUTLINE_NOISE_FIELD: u32 = 84u;
const SCRUB_COVER_NOISE_FIELD: u32 = 85u;
const LICHEN_COVER_NOISE_FIELD: u32 = 86u;
const WEED_COVER_NOISE_FIELD: u32 = 87u;
const ROCK_TONE_NOISE_FIELD: u32 = 88u;
const ROCK_LICHEN_NOISE_FIELD: u32 = 89u;
const ROCK_JOINT_NOISE_FIELD: u32 = 90u;
const COUNTRY_ROCK_NOISE_FIELD: u32 = 91u;
const ROCK_CONTACT_NOISE_FIELD: u32 = 92u;
const WEED_TUFT_NOISE_FIELD: u32 = 93u;

// Root-mean-square value of `terrain_simplex_noise`, a Monte Carlo average.
const SIMPLEX_RMS: f32 = 0.38;

// Noise of unit variance: the part the footprint resolves, and its variance.
struct CoverNoise {
    value: f32,
    variance: f32,
};

fn cover_noise(
    field: u32,
    position_m: vec2<f32>,
    longest_m: f32,
    octave_count: u32,
    persistence: f32,
) -> CoverNoise {
    var value = 0.0;
    var resolved = 0.0;
    var total = 0.0;
    var amplitude = 1.0;
    var wavelength_m = longest_m;
    for (var octave = 0u; octave < octave_count; octave++) {
        let seen = smoothstep(visual_pixel_footprint_m, 2.0 * visual_pixel_footprint_m, wavelength_m);
        if seen > 0.0 || EVALUATE_ALL_BRANCHES {
            value += amplitude * seen
                * terrain_simplex_noise_value(noise_key(field, octave), position_m, wavelength_m);
            resolved += amplitude * amplitude * seen * seen;
        }
        total += amplitude * amplitude;
        amplitude *= persistence;
        wavelength_m *= 0.47;
    }
    return CoverNoise(value / (SIMPLEX_RMS * sqrt(total)), resolved / total);
}

// The same octaves folded, which leaves rounded lumps between sharp dark
// creases, as leaves and broken rock show; of about unit variance. They fold
// off zero, which the noise takes at every point of its lattice, so the
// creases don't draw the lattice.
fn creases(field: u32, position_m: vec2<f32>, longest_m: f32, octave_count: u32, persistence: f32) -> f32 {
    var value = 0.0;
    var total = 0.0;
    var amplitude = 1.0;
    var wavelength_m = longest_m;
    for (var octave = 0u; octave < octave_count; octave++) {
        let seen = smoothstep(visual_pixel_footprint_m, 2.0 * visual_pixel_footprint_m, wavelength_m);
        if seen > 0.0 || EVALUATE_ALL_BRANCHES {
            value += amplitude * seen
                * (abs(terrain_simplex_noise_value(noise_key(field, octave), position_m, wavelength_m) - 0.2) - 0.36);
        }
        total += amplitude * amplitude;
        amplitude *= persistence;
        wavelength_m *= 0.47;
    }
    return value / (0.23 * sqrt(total));
}

// The share left at a point of a cover that takes the lowest `share` of a
// `cover_noise`, its edges blurred by `softness` standard deviations. The
// normal distribution is taken as a logistic one of scale 1.702, which stays
// within 0.01 of it.
fn broken_share(
    share: f32,
    field: u32,
    position_m: vec2<f32>,
    longest_m: f32,
    octave_count: u32,
    persistence: f32,
    softness: f32,
) -> f32 {
    let whole = share <= 0.001 || share >= 0.999;
    if whole && !EVALUATE_ALL_BRANCHES {
        return clamp(share, 0.0, 1.0);
    }
    let noise = cover_noise(field, position_m, longest_m, octave_count, persistence);
    let split = clamp(share, 0.001, 0.999);
    let threshold = log(split / (1.0 - split)) * sqrt(1.0 + softness * softness);
    let unresolved = sqrt(max(1.0 - noise.variance, 0.0) + softness * softness);
    let broken = 1.0 / (1.0 + exp((1.702 * noise.value - threshold) / unresolved));
    return select(broken, clamp(share, 0.0, 1.0), whole);
}

// The ground's rank in holding snow, from 0 for the hollows that hold it first
// to 1, spread evenly over open ground; the share `standing` of stones and
// crowns stands out of it longest.
fn snow_rank(position_m: vec2<f32>, standing: f32) -> f32 {
    let hollow = cover_noise(SNOW_COVER_NOISE_FIELD, position_m, 60.0, 8u, 0.66);
    let rank = 1.0 / (1.0 + exp(-1.702 * hollow.value));
    return mix(rank, 1.0, 0.25 * standing);
}

// The snow on ground of `rank` where snow covers `share` of the open ground:
// `broken_share` with the noise already taken as a rank.
fn ranked_snow(share: f32, rank: f32) -> f32 {
    let softness = 0.2;
    let split = clamp(vec2<f32>(share, rank), vec2<f32>(0.001), vec2<f32>(0.999));
    let odds = log(split / (1.0 - split));
    let snow = 1.0 / (1.0 + exp((odds.y - odds.x * sqrt(1.0 + softness * softness)) / softness));
    return select(snow, clamp(share, 0.0, 1.0), share <= 0.001 || share >= 0.999);
}

// `position_m` moved by noise of up to `reach_m`, which roughens the outlines
// of what is drawn there.
fn roughened(field: u32, position_m: vec2<f32>, longest_m: f32, reach_m: f32) -> vec2<f32> {
    var moved_m = position_m;
    var wavelength_m = longest_m;
    var amplitude_m = reach_m;
    for (var octave = 0u; octave < 3u; octave++) {
        let seen = smoothstep(visual_pixel_footprint_m, 2.0 * visual_pixel_footprint_m, wavelength_m);
        if seen > 0.0 || EVALUATE_ALL_BRANCHES {
            moved_m += amplitude_m * seen * vec2<f32>(
                terrain_simplex_noise_value(noise_key(field, octave), position_m, wavelength_m),
                terrain_simplex_noise_value(noise_key(field, octave + 8u), position_m, wavelength_m),
            );
        }
        wavelength_m *= 0.45;
        amplitude_m *= 0.5;
    }
    return moved_m;
}

// Rounded bodies strewn over the ground, as stones and crowns are: the share
// they cover, the height of the highest one here as a share of its own, that
// height's slope for bodies as high as they are wide, and its hash.
struct Strewn {
    cover: f32,
    dome: f32,
    slope: vec2<f32>,
    radius_m: f32,
    // How close the nearest body's edge is, from 0 half a radius off to 1
    // beneath it.
    foot: f32,
    // How far the footprint resolves the bodies.
    seen: f32,
    hash: u32,
};

// Three directions a third of a half-turn apart: a stone has a face either way
// along each.
const STONE_AXES_X = vec3<f32>(1.0, 0.5, -0.5);
const STONE_AXES_Y = vec3<f32>(0.0, 0.866, 0.866);

// One body per jittered cell of `cell_m`, all grown until they cover `share`
// of the ground. Their radius of R cells for that share, R² = 1.2 ln(1 -
// 0.488 ln(1 - share)), fits a Monte Carlo average of these sizes and shapes
// within 0.03 below a share of 0.95. Few stones' corners reach beyond 1.1
// cells, so the 3 × 3 cells around a point hold all but a sliver of them.
fn strewn(field: u32, layer: u32, position_m: vec2<f32>, cell_m: f32, share: f32) -> Strewn {
    let angular = field == STONE_NOISE_FIELD;
    let unseen = Strewn(clamp(share, 0.0, 1.0), 0.5, vec2<f32>(0.0), 0.0, 0.0, 0.0, 0u);
    var radius_cells = min(sqrt(1.2 * log(1.0 - 0.488 * log(max(1.0 - share, 1e-3)))), 1.1);
    // Where they lie sparse, stones thin out rather than all shrink to dots:
    // each grows to its size within a fifth of this range of shares, soon
    // enough to leave few dots and slowly enough that no edge of the share
    // cuts through it. The part of them that grows is fitted to `share`.
    var kept = 1.25;
    if angular && share < 0.314 {
        radius_cells = 0.45;
        kept = max(share / 0.2512, sqrt(share / 0.7));
    }
    let radius_m = 0.7 * radius_cells * cell_m;
    let seen = smoothstep(0.7 * visual_pixel_footprint_m, 2.0 * visual_pixel_footprint_m, radius_m);
    let shows = share > 0.0 && seen > 0.0;
    if !shows && !EVALUATE_ALL_BRANCHES {
        return unseen;
    }
    var result = unseen;
    let lap_cells = max(1, i32(floor(scene.world_size_m.x / cell_m)));
    let cell = vec2<f32>(scene.world_size_m.x / f32(lap_cells), cell_m);
    let base = vec2<i32>(floor(position_m / cell));
    let key = noise_key(field, layer);
    // The largest body with its foot and its blurred edge.
    let reach_m = 1.5 * radius_cells * cell_m + 0.5 * visual_pixel_footprint_m;
    var cover = 0.0;
    var highest = 0.0;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let at = base + vec2<i32>(dx, dy);
            let hash = hash32(
                key
                    ^ (u32(positive_mod(at.x, lap_cells)) * LATTICE_KEY_MULTIPLIERS[0])
                    ^ (u32(at.y) * LATTICE_KEY_MULTIPLIERS[1]),
            );
            let offset_m = position_m - (vec2<f32>(at) + visual_hash_unit_pair(hash)) * cell;
            if dot(offset_m, offset_m) > reach_m * reach_m && !EVALUATE_ALL_BRANCHES {
                continue;
            }
            let grown = 4.0 * (kept - visual_hash_unit(hash32(hash ^ 0x9e3779b9u)));
            if grown <= 0.0 && !EVALUATE_ALL_BRANCHES {
                continue;
            }
            let shape = visual_hash_unit_pair(hash32(hash));
            let turn = visual_hash_unit_pair(hash32(hash ^ 0x5bd1e995u));
            let size_m = (0.6 + 0.4 * turn.y) * radius_cells * cell_m * sqrt(clamp(grown, 1e-6, 1.0));
            let along = vec2<f32>(cos(TAU * turn.x), sin(TAU * turn.x));
            let local = vec2<f32>(dot(offset_m, along), dot(offset_m, vec2<f32>(-along.y, along.x)))
                / (size_m * vec2<f32>(1.0, 0.65 + 0.35 * shape.x));
            var from_middle = length(local);
            var outward = offset_m / size_m;
            var drop = from_middle * from_middle;
            if angular {
                // Six faces at their own distances from the middle, which meet
                // in worn corners.
                let along_axes = local.x * STONE_AXES_X + local.y * STONE_AXES_Y;
                let faces = vec3<u32>(hash) >> select(
                    vec3<u32>(15u, 20u, 25u),
                    vec3<u32>(0u, 5u, 10u),
                    along_axes > vec3<f32>(0.0),
                );
                let near = along_axes / (0.64 + 0.72 * vec3<f32>(faces & vec3<u32>(31u)) / 31.0);
                let squared = near * near;
                let fourth = squared * squared;
                from_middle = select(1e6, sqrt(sqrt(sqrt(dot(fourth, fourth)))), grown > 0.0);
                let weight = fourth * squared * near;
                let facing = vec2<f32>(dot(weight, STONE_AXES_X), dot(weight, STONE_AXES_Y));
                // Worn flat on top and steep at the edges.
                drop = from_middle * from_middle * from_middle * from_middle;
                outward = 1.6 * drop / max(length(facing), 1e-6)
                    * (facing.x * along + facing.y * vec2<f32>(-along.y, along.x));
            }
            cover = max(cover, clamp(0.5 + (1.0 - from_middle) * size_m / visual_pixel_footprint_m, 0.0, 1.0));
            result.foot = max(result.foot, seen * clamp(3.0 - 2.0 * from_middle, 0.0, 1.0));
            let height = size_m * (1.0 - drop);
            if height > highest {
                highest = height;
                result.dome = 1.0 - drop;
                result.slope = -outward;
                result.radius_m = seen * size_m;
                result.hash = hash32(hash ^ 0x2545f491u);
            }
        }
    }
    result.cover = mix(result.cover, cover, seen);
    result.dome = mix(0.5, result.dome, seen);
    result.slope *= seen * step(1e-6, highest);
    result.seen = seen;
    if !shows {
        return unseen;
    }
    return result;
}

// What a rock gives the ground: its darkest and palest faces and its sand as
// sRGB palette colours, and its joints: the slabs' least and extra width in
// metres and their length per width.
struct CountryRock {
    dark: vec3<f32>,
    pale: vec3<f32>,
    sand: vec3<f32>,
    joints: vec3<f32>,
};

// Compromise: the colours are matched by eye to orthophotos of coasts of each
// rock, and the joints are guesses.
const COUNTRY_ROCKS = array<CountryRock, 5>(
    // Basalt.
    CountryRock(vec3<f32>(0.13, 0.13, 0.135), vec3<f32>(0.27, 0.26, 0.255), vec3<f32>(0.35, 0.335, 0.32), vec3<f32>(1.2, 1.6, 1.3)),
    // Slate.
    CountryRock(vec3<f32>(0.33, 0.345, 0.35), vec3<f32>(0.55, 0.56, 0.55), vec3<f32>(0.56, 0.54, 0.49), vec3<f32>(0.45, 0.9, 40.0)),
    // Red sandstone.
    CountryRock(vec3<f32>(0.40, 0.35, 0.32), vec3<f32>(0.64, 0.555, 0.505), vec3<f32>(0.70, 0.61, 0.545), vec3<f32>(0.9, 2.2, 30.0)),
    // Granite.
    CountryRock(vec3<f32>(0.49, 0.45, 0.415), vec3<f32>(0.74, 0.69, 0.64), vec3<f32>(0.76, 0.70, 0.60), vec3<f32>(3.0, 4.0, 1.5)),
    // Limestone.
    CountryRock(vec3<f32>(0.62, 0.59, 0.52), vec3<f32>(0.88, 0.85, 0.78), vec3<f32>(0.82, 0.78, 0.69), vec3<f32>(1.4, 1.6, 2.4)),
);

// The rock of the country around a place. Two regional noises place it on a
// ring of the rocks, so each meets the same two, and all five mix only in the
// rare places where both noises are near zero. Rock gives way to
// rock across a contact some tens of metres wide, ragged by `contact_reach`,
// while waves carry the sand of both for a kilometre.
fn country_rock(position_m: vec2<f32>, contact_reach: f32) -> CountryRock {
    let place = vec2<f32>(
        terrain_simplex_noise_value(noise_key(COUNTRY_ROCK_NOISE_FIELD, 0u), position_m, 6000.0),
        terrain_simplex_noise_value(noise_key(COUNTRY_ROCK_NOISE_FIELD, 1u), position_m, 6000.0),
    );
    var nearness: array<f32, 5>;
    var nearest = -1e6;
    var second = -1e6;
    for (var kind = 0u; kind < 5u; kind++) {
        let angle = TAU / 5.0 * f32(kind);
        nearness[kind] = 100.0 * dot(place, vec2<f32>(cos(angle), sin(angle)));
        second = max(second, min(nearest, nearness[kind]));
        nearest = max(nearest, nearness[kind]);
    }
    var ragged = 0.0;
    if (contact_reach > 0.0 && nearest - second < 6.0) || EVALUATE_ALL_BRANCHES {
        ragged = contact_reach * cover_noise(ROCK_CONTACT_NOISE_FIELD, position_m, 50.0, 5u, 0.7).value;
    }
    // Neighbours on the ring move apart.
    var pushes = array<f32, 5>(-1.0, 1.0, -1.0, 1.0, 0.0);
    var rock = CountryRock(vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0));
    var rocks = 0.0;
    var sands = 0.0;
    for (var kind = 0u; kind < 5u; kind++) {
        let share = exp(nearness[kind] - nearest + pushes[kind] * ragged);
        let sand_share = exp(0.08 * (nearness[kind] - nearest));
        rock.dark += share * COUNTRY_ROCKS[kind].dark;
        rock.pale += share * COUNTRY_ROCKS[kind].pale;
        rock.joints += share * COUNTRY_ROCKS[kind].joints;
        rock.sand += sand_share * COUNTRY_ROCKS[kind].sand;
        rocks += share;
        sands += sand_share;
    }
    return CountryRock(rock.dark / rocks, rock.pale / rocks, rock.sand / sands, rock.joints / rocks);
}

// Solid rock split by its joints into long slabs: how light and which way
// tilted the slab here is, the bedding's coordinates, stretched along the
// strike, the share of the pixel its cracks take, and how far the slabs show.
struct RockSlab {
    kind: vec3<f32>,
    bedding_m: vec2<f32>,
    crack: f32,
    shown: f32,
};

// Slabs lie along a strike that turns slowly over the land, straight within
// blocks some 40 m wide that meet at faults, as joints in bedrock do.
// Compromise: the joints ignore the landform, whose cliffs follow them in
// nature.
fn rock_slab(position_m: vec2<f32>) -> RockSlab {
    let cell_m = 40.0;
    let lap_cells = max(1, i32(floor(scene.world_size_m.x / cell_m)));
    let cell = vec2<f32>(scene.world_size_m.x / f32(lap_cells), cell_m);
    let base = vec2<i32>(floor(position_m / cell));
    var nearest_m = 1e6;
    var second_m = 1e6;
    var middle_m = vec2<f32>(0.0);
    var block = 0u;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let at = base + vec2<i32>(dx, dy);
            let hash = hash32(
                noise_key(ROCK_JOINT_NOISE_FIELD, 0u)
                    ^ (u32(positive_mod(at.x, lap_cells)) * LATTICE_KEY_MULTIPLIERS[0])
                    ^ (u32(at.y) * LATTICE_KEY_MULTIPLIERS[1]),
            );
            let point_m = (vec2<f32>(at) + visual_hash_unit_pair(hash)) * cell;
            let distance_m = distance(position_m, point_m);
            if distance_m < nearest_m {
                second_m = nearest_m;
                nearest_m = distance_m;
                middle_m = point_m;
                block = hash32(hash);
            } else {
                second_m = min(second_m, distance_m);
            }
        }
    }
    let shape = visual_hash_unit_pair(hash32(block ^ 0x5bd1e995u));
    let strike = 1.3 * PI * terrain_simplex_noise_value(noise_key(ROCK_JOINT_NOISE_FIELD, 16u), middle_m, 5000.0)
        + 0.15 * (shape.x - 0.5);
    let along = vec2<f32>(cos(strike), sin(strike));
    let local_m = position_m - middle_m;
    let joints = country_rock(middle_m, 0.0).joints;
    let width_m = joints.x + joints.y * shape.y;
    let length_m = joints.z * width_m;
    let across = dot(local_m, vec2<f32>(-along.y, along.x)) / width_m + 64.0;
    let lane = hash32(block ^ (u32(across) * LATTICE_KEY_MULTIPLIERS[0]));
    let run = dot(local_m, along) / length_m + 64.0 + visual_hash_unit(lane);
    let slab = hash32(lane ^ (u32(run) * LATTICE_KEY_MULTIPLIERS[1]));
    // Half the ends stay whole, and cracks open and close along their length.
    let from_joint_m = (0.5 - abs(fract(across) - 0.5)) * width_m;
    let from_end_m = (0.5 - abs(fract(run) - 0.5)) * length_m
        + step(0.5, visual_hash_unit(hash32(slab ^ 0x2545f491u))) * length_m;
    let edge_m = min(min(from_joint_m, from_end_m), 0.5 * (second_m - nearest_m));
    let half_crack_m = 0.05
        + 0.1 * terrain_simplex_noise_value(noise_key(ROCK_JOINT_NOISE_FIELD, 18u), position_m, 4.0);
    let crack = clamp(0.5 + (half_crack_m - edge_m) / max(visual_pixel_footprint_m, 0.05), 0.0, 1.0);
    let shown = smoothstep(5.0 * visual_pixel_footprint_m, 14.0 * visual_pixel_footprint_m, width_m)
        * smoothstep(-0.8, 0.2, terrain_simplex_noise_value(noise_key(ROCK_JOINT_NOISE_FIELD, 17u), position_m, 60.0));
    return RockSlab(
        vec3<f32>(visual_hash_unit_pair(slab), visual_hash_unit(hash32(slab))),
        vec2<f32>(0.2 * dot(local_m, along), dot(local_m, vec2<f32>(-along.y, along.x)))
            + 500.0 * visual_hash_unit_pair(block),
        crack,
        shown,
    );
}

// Two sizes of bodies that together cover `share`, each half of it by the
// ground they would cover without overlap.
fn split_share(share: f32) -> f32 {
    return 1.0 - sqrt(max(1.0 - share, 0.0));
}

// Rain of an average year by latitude, in mm: `rain_rate_mm_h` of
// `procedural_weather` in crates/game/src/lib.rs, averaged over 800 000 random
// places, times and worlds at each latitude, both hemispheres together, which
// leaves the means good to a few percent.
const ANNUAL_RAIN_MM: array<f32, 10> = array<f32, 10>(
    1120.0, 780.0, 450.0, 520.0, 1050.0, 1560.0, 2540.0, 1500.0, 1430.0, 360.0,
);

// How dry the ground's plants stand, from 0 for lush to 1 for semi-arid,
// where `lushness` is the regional vegetation noise. Plants could evaporate
// 58.93 mm a year for each degree of the mean temperature, and the ratio of
// that to the rain runs from 1, where humid climates end, to 4, where arid ones
// begin (Holdridge 1967, Life Zone Ecology). Compromise: regions of
// one latitude differ by the vegetation noise, not by their own weather, whose
// yearly mean has no closed form.
fn ground_dryness(climate: SurfaceClimateSample, lushness: f32) -> f32 {
    let evaporation_mm = 58.93 * max(climate.annual_mean_air_temperature_c, 0.0);
    return smoothstep(
        1.0,
        4.0,
        evaporation_mm / latitude_curve_value(ANNUAL_RAIN_MM, climate.latitude_degrees) * exp(-0.9 * lushness),
    );
}
