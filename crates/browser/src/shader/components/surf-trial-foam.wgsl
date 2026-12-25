// How the foam of the `surf` trial of web/src/trials.ts lies on the water, for
// surf-trial-waves.wgsl and the scene alike: the field that the first draws
// holds how high foam stands in clumps, and the scene adds flecks too fine for
// the field.
//
// Surf has its own noise rather than the world's seeded family: nothing but the
// picture reads it, so two values from one hash of each corner do, at a fraction
// of simplex noise's cost. Compromise: every match has the same flecks, and
// waves whose crests, tongues and patches vary alike at the same places.

// How strongly each of the flecks' three sizes stands out.
const FOAM_FLECKS: f32 = 0.8;
const FOAM_FLECK_M: vec3<f32> = vec3<f32>(0.133, 0.067, 0.038);
// The variance a logistic step gains from normal noise of unit variance.
const FOAM_NOISE_SPREAD: f32 = 0.304;
// How high solid foam stands above the flecks' mean: they show in it too, as
// its pores and its light and dark relief.
const FOAM_SOLID: f32 = 2.0;
// The field holds 1 / (1 + e^(-height / FOAM_CODE)).
const FOAM_CODE: f32 = 4.0;
// Every lattice of the noise repeats after this many cells.
const FOAM_LATTICE_CELLS: u32 = 1024u;

// Two values in [0, 1) at each corner of a cell.
fn foam_hash(cell: vec2<i32>, octave: u32) -> array<vec4<f32>, 2> {
    let wrap = vec4<u32>(FOAM_LATTICE_CELLS - 1u);
    let x = ((vec4<u32>(bitcast<u32>(cell.x)) + vec4<u32>(0u, 1u, 0u, 1u)) & wrap) * 0x8da6b343u;
    let y = ((vec4<u32>(bitcast<u32>(cell.y)) + vec4<u32>(0u, 0u, 1u, 1u)) & wrap) * 0xd8163841u;
    var h = x ^ y ^ vec4<u32>(octave * 0xcb1ab31fu);
    h = (h ^ (h >> vec4<u32>(15u))) * 0x7feb352du;
    h ^= h >> vec4<u32>(16u);
    return array<vec4<f32>, 2>(
        vec4<f32>(h & vec4<u32>(0xffffu)) / 65536.0,
        vec4<f32>(h >> vec4<u32>(16u)) / 65536.0,
    );
}

// Two smooth noises of zero mean and about unit variance.
fn foam_noise(p: vec2<f32>, octave: u32) -> vec2<f32> {
    let cell = floor(p);
    let f = p - cell;
    let w = f * f * (3.0 - 2.0 * f);
    let weights = vec4<f32>((1.0 - w.x) * (1.0 - w.y), w.x * (1.0 - w.y), (1.0 - w.x) * w.y, w.x * w.y);
    let corners = foam_hash(vec2<i32>(cell), octave);
    return 4.4 * (vec2<f32>(dot(weights, corners[0]), dot(weights, corners[1])) - 0.5);
}

// The broad noise at a place on the water: of the foam's clumps, and of its
// large cells.
fn foam_broad(place_m: vec2<f32>) -> vec2<f32> {
    return foam_noise(0.5 * vec2<f32>(place_m.x - 3.0 * place_m.y, 3.0 * place_m.x + place_m.y), 0u);
}

// What the foam field holds where dense foam, and foam in all, cover the
// shares `cover` of the water, the second above zero and both below one, at
// `place_m` on the water, in the frame surf_trial.rs gives it. The foam is drawn out
// along the unit vector `along`; neither may change while the foam lasts, or
// its clumps slide or reshape.
fn foam_stored(place_m: vec2<f32>, cover: vec2<f32>, along: vec2<f32>) -> vec2<f32> {
    // Young foam is nearly even; as it ages it gathers into strings around
    // cells of clearer water, small ones giving way to large. Both lie fixed
    // on the water, and their variances always add up to the same. Foam
    // covering less than a few hundredths of the water gathers less, down to
    // 0.6 as much: any less and thin foam on a rough sea reads as even grain,
    // any more and a slow boat's wake breaks into lone clumps. Compromise:
    // the cells' sizes and strength are matched by eye to photographs, in
    // place of the eddies that gather foam.
    let old = 1.0 - cover.x / cover.y;
    let aged = smoothstep(0.0, 0.3, old);
    let gather = (0.5 + 0.9 * aged) * (cover.y + 0.018) / (cover.y + 0.03);
    // The mean of two places along the way draws the broad clumps out; it is
    // scaled back to unit variance. The lattices are turned by whole numbers
    // of cells, as the flecks' are.
    let broad = (foam_broad(place_m + 0.3 * along) + foam_broad(place_m - 0.3 * along)) / 1.47;
    let small = foam_noise(0.5 * vec2<f32>(5.0 * place_m.x - 3.0 * place_m.y, 3.0 * place_m.x + 5.0 * place_m.y), 1u);
    let clumps = gather * (broad.x + 0.7 * small.x + dot(3.4 * sqrt(vec2<f32>(1.0 - aged, aged)), 0.8 - abs(vec2<f32>(small.y, broad.y))));
    // Clumps and flecks spread foam's height, so the level that leaves
    // `cover` of the water above it rises with their variance. The clumps'
    // counts for a little less than it is, as their tails are short.
    let spread = sqrt(1.0
        + FOAM_NOISE_SPREAD * (4.3 * gather * gather + 3.0 * FOAM_FLECKS * FOAM_FLECKS));
    // The noise's tails are shorter than normal ones, which would lose the
    // thinnest foam.
    let raised = max(cover, vec2<f32>(1.0e-6)) * (1.0 + 0.006 / (cover + 0.003));
    let level = spread * log((1.0 - cover) / raised);
    let solid = FOAM_SOLID + 0.3 * clumps;
    let height = solid - log(1.0 + exp(solid + level - clumps));
    return 1.0 / (1.0 + exp(-height / FOAM_CODE));
}

// The shares of a pixel `footprint_m` wide that foam `held` in the field
// covers at `place_m` on the water, in the frame surf_trial.rs gives it. All foam
// takes its flecks from there, so patches that meet are one sheet.
fn foam_flecked(held: vec2<f32>, place_m: vec2<f32>, footprint_m: f32) -> vec2<f32> {
    let shown = FOAM_FLECKS * smoothstep(vec3<f32>(1.0), vec3<f32>(2.4), FOAM_FLECK_M / footprint_m);
    var relief = vec3<f32>(0.0);
    // The strands are the largest size, so without them no fleck shows.
    if shown.x > 0.0 || EVALUATE_ALL_BRANCHES {
        relief = foam_relief(place_m);
    }
    let code = clamp(held, vec2<f32>(0.001), vec2<f32>(0.999));
    let height = FOAM_CODE * log(code / (1.0 - code)) + dot(shown, relief);
    // What the pixel cannot resolve softens the foam, so its mean light stays.
    let hidden = 3.0 * FOAM_FLECKS * FOAM_FLECKS - dot(shown, shown);
    return 1.0 / (1.0 + exp(-height / sqrt(1.0 + FOAM_NOISE_SPREAD * hidden)));
}

// How far strands, flecks and bubbles raise the foam at `place_m`.
fn foam_relief(place_m: vec2<f32>) -> vec3<f32> {
    // Each size is turned so that no two line up, by whole numbers of cells,
    // so each lattice repeats exactly over FOAM_PATTERN_M in surf_trial.rs.
    let strands = foam_noise(1.5 * vec2<f32>(4.0 * place_m.x - 3.0 * place_m.y, 3.0 * place_m.x + 4.0 * place_m.y), 2u);
    let flecks = foam_noise(3.0 * vec2<f32>(3.0 * place_m.x - 4.0 * place_m.y, 4.0 * place_m.x + 3.0 * place_m.y) + 0.2 * strands, 3u);
    let bubbles = foam_noise(2.0 * vec2<f32>(5.0 * place_m.x + 12.0 * place_m.y, 5.0 * place_m.y - 12.0 * place_m.x) + 0.18 * flecks, 4u);
    return vec3<f32>(1.625 * (0.8 - abs(strands.x)), flecks.x, bubbles.x);
}
