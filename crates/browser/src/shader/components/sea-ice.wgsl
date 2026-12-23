// The sea ice's floes, which crates/game/src/floes.rs explains and decides,
// and their look. Keep the floes synchronized with it.

const FLOE_BRICK_SIZE_M: f32 = 1024.0;
const SMALLEST_FLOE_M: f32 = 2.5;
const WHOLE_FLOE_SHARE: f32 = 0.13;
const LARGEST_FLOE_M: f32 = 240.0;
const FLOE_CRACK_WIDENING: f32 = 0.22;
const FLOE_MOST_CORNERS: u32 = 9u;
const FLOE_OPEN_WATER: f32 = 2.0;
// By `SEA_ICE_HEIGHT_M` in crates/game/src/lib.rs.
const SEA_ICE_HEIGHT_M: f32 = 1.5;

// The water temperature from which no floe is left, at `FLOE_OPEN_WATER`.
const FLOE_OPEN_WATER_C: f32 = -1.8 + 0.9 * FLOE_OPEN_WATER;

// The cluster noise over which islands come to hold the ice between them.
const ICE_HOLDING_ISLANDS_CLUSTER: vec2<f32> = vec2<f32>(0.31, 0.37);

// How far the sea ice over `bed_elevation_m` has opened, by `sea_ice_openness`
// and `water_temperature_anomaly_c` in crates/game/src/lib.rs, where the
// cluster noise is `cluster`.
fn sea_ice_openness(climate: SurfaceClimateSample, cluster: f32, bed_elevation_m: f32) -> f32 {
    let shore = max(
        smoothstep(-30.0, -10.0, bed_elevation_m),
        smoothstep(ICE_HOLDING_ISLANDS_CLUSTER.x, ICE_HOLDING_ISLANDS_CLUSTER.y, cluster),
    );
    let water_temperature_c = water_temperature_c_from_climate(climate)
        + maritime_temperature_scale_c(climate) * cluster * (1.0 - shore);
    return (water_temperature_c + 1.8) / 0.9;
}

// A piece of ice around the point asked about, its origin.
struct FloePiece {
    corners: array<vec2<f32>, FLOE_MOST_CORNERS>,
    // Of the crack from each corner to the next: the openness at which it
    // opens and how far it then widens per unit.
    cracks: array<vec2<f32>, FLOE_MOST_CORNERS>,
    count: u32,
};

struct Floe {
    // The openness up to which ice covers the point, and its slope.
    openness: f32,
    openness_gradient: vec2<f32>,
    // What fragments broken off or frozen on add to the drawn rim's openness.
    // Compromise: the drawn rim strays by up to 0.25 m from the smooth one
    // that boats meet.
    chip: f32,
    // The openness from which none of the floe is left.
    peak: f32,
    size_m: f32,
    // The distance inside the floe's rounded rim.
    inside_m: f32,
    // How far the point lies inside a lead that has frozen over with young
    // ice.
    lead_m: f32,
    // From 0 beside a pressure ridge to 1 on its crest.
    ridge: f32,
    // The openness up to which broken ice floats here once the floe is gone.
    brash: f32,
    hash: u32,
};

fn floe_crack(hash: u32, size_m: f32, widens_m: f32) -> vec2<f32> {
    let first = 0.37 - 0.25 * sqrt(min(size_m / FLOE_BRICK_SIZE_M, 1.0));
    return vec2<f32>(first + 0.8 * (1.0 - first) * visual_hash_unit(hash), widens_m);
}

fn floe_row_hash(key: u32, row: i32) -> u32 {
    return hash32(key ^ (bitcast<u32>(row) * LATTICE_KEY_MULTIPLIERS[1]));
}

fn floe_column_hash(row_hash: u32, column: i32, columns: i32) -> u32 {
    return hash32(row_hash ^ (u32(positive_mod(column, columns)) * LATTICE_KEY_MULTIPLIERS[0]));
}

struct FloeBrick {
    piece: FloePiece,
    hash: u32,
};

// The uncut brick around `position_m`, `size_m` high and `least_width_m` wide.
// Its sides must differ, or its longer axis is left to rounding.
fn floe_brick(position_m: vec2<f32>, key: u32, least_width_m: f32, size_m: f32) -> FloeBrick {
    let columns = max(1, i32(floor(scene.world_size_m.x / least_width_m)));
    let width_m = scene.world_size_m.x / f32(columns);
    let row = i32(floor(position_m.y / size_m));
    let row_hash = floe_row_hash(key, row);
    let wrapped_x_m = position_m.x - scene.world_size_m.x * floor(position_m.x / scene.world_size_m.x);
    let across = wrapped_x_m / width_m - visual_hash_unit(hash32(row_hash));
    let column = i32(floor(across));
    let column_hash = floe_column_hash(row_hash, column, columns);
    let point = vec2<f32>(
        (across - f32(column)) * width_m,
        position_m.y - f32(row) * size_m,
    );
    var piece: FloePiece;
    piece.count = 4u;
    piece.corners[0] = -point;
    piece.corners[1] = vec2<f32>(width_m, 0.0) - point;
    piece.corners[2] = vec2<f32>(width_m, size_m) - point;
    piece.corners[3] = vec2<f32>(0.0, size_m) - point;
    let widens_m = 0.3 * FLOE_CRACK_WIDENING * size_m;
    piece.cracks[0] = floe_crack(row_hash, size_m, widens_m);
    piece.cracks[1] = floe_crack(floe_column_hash(row_hash, column + 1, columns), size_m, widens_m);
    piece.cracks[2] = floe_crack(floe_row_hash(key, row + 1), size_m, widens_m);
    piece.cracks[3] = floe_crack(column_hash, size_m, widens_m);
    return FloeBrick(piece, hash32(column_hash ^ 1u));
}

struct FloeShape {
    center: vec2<f32>,
    size_m: f32,
    // Along the longer axis.
    long: vec2<f32>,
};

// `lean` turns the longer axis of a piece nearly as wide as long, which
// rounding would otherwise set.
fn floe_shape(piece: FloePiece, lean: vec2<f32>) -> FloeShape {
    var center = vec2<f32>(0.0);
    var twice_area = 0.0;
    var corner_sum = vec2<f32>(0.0);
    var axis = vec2<f32>(0.0);
    for (var index = 0u; index < piece.count; index++) {
        let start = piece.corners[index];
        let end = piece.corners[(index + 1u) % piece.count];
        let cross = start.x * end.y - start.y * end.x;
        twice_area += cross;
        center += cross * (start + end);
        corner_sum += start;
        axis += doubled_angle(start);
    }
    center /= 3.0 * twice_area;
    // The corners' spread about the centre from their sums.
    axis += f32(piece.count) * doubled_angle(center)
        - 2.0 * vec2<f32>(
            corner_sum.x * center.x - corner_sum.y * center.y,
            corner_sum.x * center.y + corner_sum.y * center.x,
        );
    axis += twice_area * lean;
    let cosine = axis.x / max(length(axis), 1e-6);
    return FloeShape(
        center,
        sqrt(max(0.5 * twice_area, 1e-6)),
        vec2<f32>(
            sqrt(max(0.5 + 0.5 * cosine, 0.0)),
            sqrt(max(0.5 - 0.5 * cosine, 0.0)) * select(1.0, -1.0, axis.y < 0.0),
        ),
    );
}

// The next crack across a piece: the direction to the origin's side of it, its
// distance that way, and which of its sides that is, 1 or -1.
fn floe_next_crack(shape: FloeShape, hash: u32) -> vec4<f32> {
    let turn = 0.9 * (visual_hash_unit(hash32(hash ^ 3u)) - 0.5);
    let normal = normalize(shape.long + turn * vec2<f32>(-shape.long.y, shape.long.x));
    let offset_m = dot(normal, shape.center)
        + 0.45 * (visual_hash_unit(hash32(hash ^ 4u)) - 0.5) * shape.size_m;
    return vec4<f32>(normal, offset_m, 1.0) * select(-1.0, 1.0, offset_m <= 0.0);
}

fn floe_part_hash(hash: u32, cut: vec4<f32>) -> u32 {
    return hash32(hash ^ select(7u, 6u, cut.w > 0.0));
}

// The part of `piece` on the origin's side of `cut`, a `floe_next_crack`.
fn floe_part(piece: FloePiece, cut: vec4<f32>, crack: vec2<f32>) -> FloePiece {
    var part: FloePiece;
    part.count = 0u;
    for (var index = 0u; index < piece.count; index++) {
        let start = piece.corners[index];
        let end = piece.corners[(index + 1u) % piece.count];
        let start_side = dot(cut.xy, start) - cut.z;
        let end_side = dot(cut.xy, end) - cut.z;
        let crossing = start + (end - start) * (start_side / (start_side - end_side));
        if start_side >= 0.0 {
            part.corners[part.count] = start;
            part.cracks[part.count] = piece.cracks[index];
            part.count += 1u;
            if end_side < 0.0 {
                part.corners[part.count] = crossing;
                part.cracks[part.count] = crack;
                part.count += 1u;
            }
        } else if end_side >= 0.0 {
            part.corners[part.count] = crossing;
            part.cracks[part.count] = piece.cracks[index];
            part.count += 1u;
        }
    }
    return part;
}

// Ice broken finer than the floes, by the same cutting in bricks of its own.
// Compromise: it is only drawn, so boats pass through pieces up to 3 m wide
// that would knock and slow a real one.
struct IceFragment {
    size_m: f32,
    // The distance inside its rounded rim, as a share of its size.
    inside: f32,
    hash: u32,
};

const FRAGMENT_BRICK_SIZE_M: vec2<f32> = vec2<f32>(40.0, 28.0);
const SMALLEST_FRAGMENT_M: f32 = 0.35;

fn ice_fragment_at(position_m: vec2<f32>, spacing_m: f32) -> IceFragment {
    // Fragments are worn, not cut clean.
    let warped = position_m + 0.12 * vec2<f32>(
        terrain_simplex_noise_value(noise_key(FLOE_WARP_NOISE_FIELD, 16u), position_m, 1.3),
        terrain_simplex_noise_value(noise_key(FLOE_WARP_NOISE_FIELD, 17u), position_m, 1.3),
    );
    let brick = floe_brick(
        warped,
        noise_key(FLOE_CRACK_NOISE_FIELD, 1u),
        FRAGMENT_BRICK_SIZE_M.x,
        FRAGMENT_BRICK_SIZE_M.y,
    );
    var piece = brick.piece;
    var hash = brick.hash;
    var shape: FloeShape;
    let smallest_m = max(SMALLEST_FRAGMENT_M, 3.0 * spacing_m);
    for (var cuts = 0u; cuts < 24u; cuts++) {
        let lean = TAU * visual_hash_unit(hash32(hash ^ 12u));
        shape = floe_shape(piece, 0.15 * vec2<f32>(cos(lean), sin(lean)));
        if piece.count == FLOE_MOST_CORNERS
            || shape.size_m < smallest_m * (1.0 + visual_hash_unit(hash32(hash ^ 1u)))
            || (shape.size_m < 1.8 && visual_hash_unit(hash32(hash ^ 2u)) < 0.25)
        {
            break;
        }
        let cut = floe_next_crack(shape, hash);
        piece = floe_part(piece, cut, vec2<f32>(0.0));
        hash = floe_part_hash(hash, cut);
    }
    var near = 0.0;
    for (var index = 0u; index < piece.count; index++) {
        let edge = floe_edge(piece.corners[index], piece.corners[(index + 1u) % piece.count]);
        let distance_m = max(-dot(edge.xy, piece.corners[index]), 0.0);
        near += edge.z * exp(-distance_m / (0.08 * shape.size_m));
    }
    return IceFragment(shape.size_m, -0.08 * log(near), hash);
}

// The openness from which a crack `distance_m` away leaves no broken ice of
// `rank`. Cracks between small floes stay full.
fn brash_drained(crack: vec2<f32>, distance_m: f32, rank: f32) -> f32 {
    return crack.x + distance_m / (crack.y * max(1.0 - rank, 0.04))
        + 4.0 * (1.0 - smoothstep(3.0, 10.0, crack.y));
}

// The floe at `position_m`, for samples `spacing_m` apart.
fn floe_at(position_m: vec2<f32>, spacing_m: f32) -> Floe {
    let smallest_m = max(SMALLEST_FLOE_M, 4.0 * spacing_m);
    var warped = position_m;
    var wavelength_m = 700.0;
    var amplitude_m = 35.0;
    for (var octave = 0u; octave < 6u; octave++) {
        if wavelength_m > smallest_m {
            warped += amplitude_m * vec2<f32>(
                terrain_simplex_noise_value(
                    noise_key(FLOE_WARP_NOISE_FIELD, octave), position_m, wavelength_m),
                terrain_simplex_noise_value(
                    noise_key(FLOE_WARP_NOISE_FIELD, octave + 8u), position_m, wavelength_m),
            );
        }
        wavelength_m *= 0.5;
        amplitude_m *= select(0.52, 0.45, octave == 0u);
    }
    let brick = floe_brick(
        warped,
        noise_key(FLOE_CRACK_NOISE_FIELD, 0u),
        FLOE_BRICK_SIZE_M,
        FLOE_BRICK_SIZE_M,
    );
    var piece = brick.piece;
    var hash = brick.hash;

    var floe: Floe;
    floe.lead_m = -1e3;
    floe.ridge = -1e3;
    // Broken ice crowds the water among small floes and thins out across the
    // leads around them. A fragment floats where that ice covers more than one
    // less the fragment's rank; the slush between ranks below most fragments.
    let fragment = ice_fragment_at(position_m, spacing_m);
    let slush = 0.42 + 0.5 * material_fractal_value(SEA_ICE_BRASH_NOISE_FIELD, position_m, 3.0, 4u);
    let rank = mix(
        slush,
        0.35 + 0.65 * visual_hash_unit(hash32(fragment.hash ^ 8u)),
        smoothstep(0.0, 0.07, fragment.inside),
    );
    var brash = 0.6 + 0.9 * rank;
    for (var index = 0u; index < piece.count; index++) {
        let edge = floe_edge(piece.corners[index], piece.corners[(index + 1u) % piece.count]);
        brash = min(brash, brash_drained(piece.cracks[index], -dot(edge.xy, piece.corners[index]), rank));
    }

    var size_m = 0.0;
    var center = vec2<f32>(0.0);
    // A brick halves to the smallest floe in about eighteen cuts.
    for (var cuts = 0u; cuts < 40u; cuts++) {
        let shape = floe_shape(piece, vec2<f32>(0.0));
        center = shape.center;
        size_m = shape.size_m;
        if piece.count == FLOE_MOST_CORNERS
            || size_m < smallest_m * (1.0 + 1.2 * visual_hash_unit(hash32(hash ^ 1u)))
            || (size_m < LARGEST_FLOE_M && visual_hash_unit(hash32(hash ^ 2u)) < WHOLE_FLOE_SHARE)
        {
            break;
        }
        let cut = floe_next_crack(shape, hash);
        // Some cracks have closed under pressure and piled up rubble, and
        // others opened in winter and froze over again.
        if size_m > 12.0 {
            let kind = visual_hash_unit(hash32(hash ^ 9u));
            let width = visual_hash_unit(hash32(hash ^ 10u));
            let crack_m = -cut.z;
            if kind < 0.35 {
                floe.lead_m = max(floe.lead_m, min(0.06 * size_m, 8.0) * width * width - crack_m);
            } else if kind > 0.6 {
                floe.ridge = max(
                    floe.ridge,
                    1.0 - crack_m / (min(0.03 * size_m, 2.0) * (0.4 + width)),
                );
            }
        }
        let crack = floe_crack(hash32(hash ^ 5u), size_m, FLOE_CRACK_WIDENING * size_m);
        // Every crack counts, not only those the floe borders: a wide lead
        // drains past the nearest floes.
        brash = min(brash, brash_drained(crack, -cut.z, rank));
        piece = floe_part(piece, cut, crack);
        hash = floe_part_hash(hash, cut);
    }

    floe.size_m = size_m;
    floe.hash = hash;

    // x is of the point itself and y of the floe's centre, the last of it to
    // go.
    let rounding_m = 0.10 * size_m;
    var near = vec2<f32>(0.0);
    var near_slope = vec2<f32>(0.0);
    for (var index = 0u; index < piece.count; index++) {
        let edge = floe_edge(piece.corners[index], piece.corners[(index + 1u) % piece.count]);
        let distance_m = max(floe_edge_distances_m(edge.xy, piece.corners[index], center), vec2<f32>(0.0));
        let weight = edge.z * exp(-distance_m / rounding_m);
        near += weight;
        near_slope += weight.x * edge.xy;
    }
    let inside = -rounding_m * log(near) / size_m;
    let inside_slope = near_slope / (near.x * size_m);

    let crack_blend = 0.06;
    let wears = 0.15 + 0.35 * visual_hash_unit(hash32(hash ^ 11u)) + inside / 0.12;
    let melts = 0.35 + 0.65 * visual_hash_unit(hash32(hash ^ 8u)) + inside / 0.37;
    let strays = 0.5 * pow(visual_hash_unit(hash32(hash ^ 12u)), 3.0);
    let wear_weight = exp(-wears / crack_blend);
    let melt_weight = exp(-melts / crack_blend);
    var sum = wear_weight + melt_weight;
    var slope = (wear_weight.x / 0.12 + melt_weight.x / 0.37) * inside_slope;
    for (var index = 0u; index < piece.count; index++) {
        let edge = floe_edge(piece.corners[index], piece.corners[(index + 1u) % piece.count]);
        let distance_m = max(floe_edge_distances_m(edge.xy, piece.corners[index], center), vec2<f32>(0.0));
        let crack = piece.cracks[index];
        let relative_size = min(FLOE_CRACK_WIDENING * size_m / crack.y, 1.0);
        let sliced = relative_size * relative_size;
        let opens = crack.x + mix(vec2<f32>(distance_m.y), distance_m, sliced) / crack.y
            + (1.0 - sliced) * (inside / 1.2 + strays);
        let weight = edge.z * exp(-opens / crack_blend);
        sum += weight;
        slope += weight.x * (sliced / crack.y * edge.xy + (1.0 - sliced) / 1.2 * inside_slope);
    }
    let openness = -crack_blend * log(sum);
    floe.openness_gradient = slope / sum.x;
    let chip_m = min(0.25, 0.04 * size_m) * smoothstep(0.0, 0.2, fragment.inside)
        * min(fragment.size_m, 1.0) * (1.0 - smoothstep(0.15, 0.5, spacing_m));
    floe.openness = openness.x;
    floe.chip = length(floe.openness_gradient) * chip_m
        * (2.0 * visual_hash_unit(hash32(fragment.hash ^ 9u)) - 1.0);
    // The water a large floe leaves behind stays open, more so in its middle.
    floe.brash = brash - 5.0 * smoothstep(45.0, 90.0, size_m) * inside.x;
    floe.peak = openness.y;
    floe.inside_m = inside.x * size_m;
    return floe;
}

// The square of `offset` as a complex number, which points at twice its angle.
fn doubled_angle(offset: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(offset.x * offset.x - offset.y * offset.y, 2.0 * offset.x * offset.y);
}

// How far the origin and `center` lie inside the edge through `start`.
fn floe_edge_distances_m(inward: vec2<f32>, start: vec2<f32>, center: vec2<f32>) -> vec2<f32> {
    let origin_m = -dot(inward, start);
    return vec2<f32>(origin_m, origin_m + dot(inward, center));
}

// The inward direction of the edge from `start` to `end`, and 1, or 0 when it
// is too short to have one.
fn floe_edge(start: vec2<f32>, end: vec2<f32>) -> vec3<f32> {
    let edge = end - start;
    let length_m = length(edge);
    if length_m < 1e-3 {
        return vec3<f32>(0.0);
    }
    return vec3<f32>(-edge.y / length_m, edge.x / length_m, 1.0);
}

// The sea ice's static look at one position.
struct SeaIceDetail {
    openness: f32,
    // The relief's gradient.
    gradient: vec2<f32>,
    // How much snow the ice carries, from bare young ice to deep drifts.
    snow: f32,
    // The share of melt from which a pond stands here.
    pond: f32,
    // The openness from which none of the floe is left.
    peak: f32,
    // The openness up to which broken ice floats where the floe is gone.
    brash: f32,
};

fn sea_ice_detail(floe: Floe, position_m: vec2<f32>, micro: TerrainNoiseSample) -> SeaIceDetail {
    // Snow drifts drawn out along the zonal polar winds.
    var drifts = material_fractal_sample(
        SEA_ICE_FINE_NOISE_FIELD, position_m * vec2<f32>(1.0, 3.0), 24.0, 4u);
    drifts.gradient.y *= 3.0;
    let shade = visual_hash_unit(hash32(floe.hash ^ 9u));
    let ridge = smoothstep(0.0, 0.7, floe.ridge + 0.5 * drifts.value);
    let young = smoothstep(0.0, 0.3, floe.lead_m + 0.8 * drifts.value);
    // The rubble of ridges shows blue faces among its snow.
    let snow = clamp(
        0.72 + 0.25 * (shade - 0.5) + 0.22 * drifts.value - 0.25 * ridge, 0.0, 1.0);
    // Meltwater gathers in hollows away from the rim and drains from small
    // floes.
    let hollows = material_fractal_sample(SEA_ICE_POND_NOISE_FIELD, position_m, 16.0, 3u).value
        + 0.4 * terrain_simplex_noise_value(
            noise_key(SEA_ICE_POND_NOISE_FIELD, 8u), position_m, 120.0);
    let pond = clamp(0.5 + 0.5 * hollows + 0.35 * ridge
        + 0.5 * (1.0 - smoothstep(0.0, 1.5, floe.inside_m))
        + 0.5 * (1.0 - smoothstep(8.0, 30.0, floe.size_m)), 0.0, 1.0);
    return SeaIceDetail(
        floe.openness + floe.chip,
        0.35 * drifts.gradient + (SEA_ICE_MICRO_RELIEF + 0.5 * ridge) * micro.gradient,
        mix(snow, 0.15 + 0.25 * shade, young),
        pond,
        floe.peak,
        floe.brash,
    );
}

fn sea_ice_detail_at(position_m: vec2<f32>, spacing_m: f32, micro: TerrainNoiseSample) -> SeaIceDetail {
    return sea_ice_detail(floe_at(position_m, spacing_m), position_m, micro);
}

// Sea ice's relief per unit of the micro-relief field's.
const SEA_ICE_MICRO_RELIEF: f32 = 0.10;

// The share of the ice's melt season gone by: none while the climate's air
// stays below -2 °C, all of it at 3 °C.
fn sea_ice_melt(climate: SurfaceClimateSample) -> f32 {
    return smoothstep(
        -2.0,
        3.0,
        climate.annual_mean_air_temperature_c
            + 0.5 * climate.seasonal_temperature_range_c * climate.seasonal_latitude_factor
                * scene.seasonal_phase_factors.x,
    );
}

fn sea_ice_surface(
    detail: SeaIceDetail,
    openness: f32,
    openness_gradient: vec2<f32>,
    melt: f32,
) -> TerrainSurface {
    let color_visibility = solid_material_color_visibility().w;
    if landscape_visibility.z <= 0.0 {
        return TerrainSurface(
            color_visibility * vec3<f32>(0.78, 0.86, 0.88),
            vec2<f32>(0.0),
            0.0,
            vec2<f32>(0.0),
        );
    }
    let slope = max(length(openness_gradient), 1e-5);
    let rim_m = (detail.openness - openness) / slope;
    // Bare ice is grey to blue, and snow whitens it. Melting takes the snow.
    // Once leads open for boats, the thin ice of frozen ones is gone, so that
    // what stops a boat is white and only broken ice is grey.
    let snow = max(detail.snow, 0.6 * smoothstep(0.0, 0.3, openness));
    let bare = mix(vec3<f32>(0.42, 0.53, 0.60), vec3<f32>(0.70, 0.82, 0.87), 2.5 * snow);
    var color = mix(
        bare,
        vec3<f32>(0.93, 0.96, 0.98),
        smoothstep(0.15, 0.75, snow - 0.12 * melt),
    );
    let pond_edge = 0.44 * melt;
    let pond = smoothstep(-0.012, 0.012, pond_edge - detail.pond) * step(0.001, melt);
    let pond_depth = smoothstep(0.0, 0.15, pond_edge - detail.pond);
    color = mix(color, mix(vec3<f32>(0.50, 0.74, 0.81), vec3<f32>(0.26, 0.53, 0.63), pond_depth), pond);
    // The rim is worn round, and its wet ice is darker.
    let rim = 1.0 - smoothstep(0.0, 0.25, rim_m);
    color = mix(color, vec3<f32>(0.74, 0.86, 0.91), 0.5 * rim);
    return TerrainSurface(
        color_visibility * color,
        (1.0 - pond) * detail.gradient + 0.8 * rim * openness_gradient / slope,
        SEA_ICE_MICRO_RELIEF * material_micro_relief_unresolved_slope(4.0) * (1.0 - pond),
        vec2<f32>(0.0),
    );
}

// The ice beneath the water beside a floe whose rim lies `outside_m` away: the
// ledge that waves cutting into the floe leave jutting out, wide on some sides
// and broken off on others. It goes with the floe, once `openness` passes the
// floe's peak. x is its share, y its depth.
fn sea_ice_ledge(outside_m: f32, detail: SeaIceDetail, openness: f32) -> vec2<f32> {
    // The snow drifts' pattern serves for the ledge's own.
    let width_m = 0.6 * smoothstep(0.5, 1.0, detail.snow);
    let share = (1.0 - smoothstep(0.2 * width_m, width_m + 1e-3, outside_m))
        * smoothstep(0.0, 0.2, width_m)
        * smoothstep(-0.05, 0.02, detail.peak - openness);
    // The fading ledge sinks out of sight: near the surface its dark last
    // share would show against the deeper water's own light.
    return vec2<f32>(share, (0.3 + 1.6 * outside_m) / max(share, 1e-3));
}

// The broken ice on the water: its colour, then its share.
fn sea_ice_brash(detail: SeaIceDetail, openness: f32) -> vec4<f32> {
    let above = detail.brash - openness;
    let color = mix(
        vec3<f32>(0.42, 0.51, 0.57),
        vec3<f32>(0.66, 0.75, 0.80),
        smoothstep(0.0, 0.35, above),
    ) * (0.6 + 0.5 * detail.snow);
    return vec4<f32>(color, smoothstep(0.0, 0.05, above));
}
