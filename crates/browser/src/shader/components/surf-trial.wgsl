// The `surf` trial of web/src/trials.ts: waves that break on sandy beaches, run
// up the sand and leave it dark. surf_trial.rs switches it on for a whole page,
// and surf-trial-waves.wgsl draws what is read here.
// False folds away when pipelines are compiled.
override SURF_TRIAL: bool = false;

struct SurfTrial {
    // The water's height over the tide, how far it was carried, and the
    // thickness of its sheet, negative beyond its edge.
    height_m: f32,
    carried_m: vec2<f32>,
    sheet_m: f32,
    slope: vec2<f32>,
    // How damp the last waves left the sand, up to 1, then up to 1 more for the
    // film of water still on it.
    wet: f32,
    rough: f32,
    // The share of the sea's own waves that surf has taken over.
    taken: f32,
    // How bubbly the water is.
    aerated: f32,
    // The height of the sea's own waves before surf takes them over.
    sea_wave_height_m: f32,
};
var<private> surf_trial: SurfTrial = SurfTrial(0.0, vec2<f32>(0.0), 1.0, vec2<f32>(0.0), 0.0, 0.0, 0.0, 0.0, 0.0);

// Where `offset_m` from the view centre lies in a region of the field, which
// shares the wake field's first layer with the wake: each takes up to a quarter.
fn surf_trial_uv(offset_m: vec2<f32>, region: vec2<f32>) -> vec2<f32> {
    let field = boat_shadow_frame.surf_trial;
    let quarter = 0.5 * vec2<f32>(textureDimensions(wake_field));
    let texel = clamp((offset_m - field.xy) * field.z, vec2<f32>(0.5), quarter - 0.5);
    return (0.5 * region) + texel / (2.0 * quarter);
}

fn surf_trial_drawn() -> bool {
    return SURF_TRIAL && boat_shadow_frame.surf_trial.z > 0.0;
}

fn sample_surf_trial(offset_m: vec2<f32>) {
    let drawn = surf_trial_drawn();
    if SURF_TRIAL && (drawn || EVALUATE_ALL_BRANCHES) {
        let state = textureSampleLevel(wake_field, wake_field_sampler, surf_trial_uv(offset_m, vec2<f32>(1.0, 0.0)), 0, 0.0);
        let slope = textureSampleLevel(wake_field, wake_field_sampler, surf_trial_uv(offset_m, vec2<f32>(0.0, 1.0)), 0, 0.0);
        let foam = textureSampleLevel(wake_field, wake_field_sampler, surf_trial_uv(offset_m, vec2<f32>(1.0)), 0, 0.0);
        if drawn {
            surf_trial = SurfTrial(state.x, state.yz, state.w, slope.xy, slope.z, slope.w, foam.w, foam.z, 0.0);
        }
    }
}

// Where the water stands over ground at `elevation_m` when the tide alone would
// leave it at `tide_m`. The sheet that a wave carries up the beach follows the
// ground, while water at rest lies level.
fn surf_trial_water_height_m(tide_m: f32, elevation_m: f32) -> f32 {
    if !SURF_TRIAL {
        return tide_m;
    }
    let level_m = tide_m + surf_trial.height_m;
    let sheet = smoothstep(0.05, 0.6, length(surf_trial.carried_m));
    let over_m = mix(level_m, elevation_m + surf_trial.sheet_m, sheet);
    return select(tide_m, max(level_m, over_m), surf_trial.sheet_m > 0.0);
}

// The shares of the water that dense foam and film of the surf cover
// `offset_m` from the view centre.
fn surf_trial_foam_cover(offset_m: vec2<f32>) -> vec2<f32> {
    let drawn = surf_trial_drawn();
    if !drawn && !EVALUATE_ALL_BRANCHES {
        return vec2<f32>(0.0);
    }
    let held = textureSampleLevel(wake_field, wake_field_sampler, surf_trial_uv(offset_m, vec2<f32>(1.0)), 0, 0.0).xy;
    var cover = vec2<f32>(0.0);
    if held.y > 0.0 || EVALUATE_ALL_BRANCHES {
        let water = boat_shadow_frame.surf_trial_water;
        let place_m = water.xy + water.z * (offset_m - surf_trial.carried_m);
        let foam = foam_flecked(held, place_m, visual_pixel_footprint_m);
        // Fainter foam makes no visible difference, so its light is not worked out.
        if drawn && held.y > 0.0 && foam.y > 0.006 {
            cover = vec2<f32>(foam.x, max(foam.y - foam.x, 0.0));
        }
    }
    return cover;
}

// What fully bubbly water reflects. A breaker leaves about a hundredth of air in
// the top 0.3 m (Lamarre and Melville 1991, Nature 351) in bubbles about a
// millimetre wide, which scatter 15 to 30 times a metre, 0.15 of it backward;
// two-stream light and the surface's inner reflection leave about 0.15.
// Pure water's absorption (Pope and Fry 1997, Appl. Opt. 36) over the metre the
// light travels tints it. Compromise: one depth and bubble size, and brightness
// falls with the dense foam, which thins as its plume degasses, though the
// smallest bubbles stay for minutes.
const SURF_TRIAL_AERATED_ALBEDO = 0.15 * vec3<f32>(0.70, 0.94, 0.985);

// The share of sand that older waves left wet, `share` on average along the
// shore: each of them left tongues of its own.
fn surf_trial_tongues(position_m: vec2<f32>, share: f32, sediment_share: f32) -> f32 {
    if !SURF_TRIAL || share <= 0.0 || share >= 1.0 || !surf_trial_drawn() {
        return share;
    }
    let lobes = boat_shadow_frame.surf_trial_lobes;
    let noise = foam_noise(lobes.xy + lobes.z * camera_relative_position_m(position_m), 49u);
    // The logistic curve spreads the noise evenly from 0 to 1.
    let rank = 1.0 / (1.0 + exp(-1.7 * noise.x));
    return mix(share, smoothstep(rank - 0.12, rank + 0.12, share), sediment_share);
}

// The light that sand returns under a film of water a wave has just left,
// `film` of it: its pores are full, which darkens it more than damp sand, and
// its surface is a mirror.
// Compromise: the darkening, chosen from two drone videos, stands in for the
// light that full pores pass on into the sand.
const SURF_TRIAL_FILM_DARKENS: f32 = 0.42;

fn surf_trial_film_response(
    sand: SurfaceLightResponse,
    film: f32,
    slope: vec2<f32>,
    view: vec3<f32>,
    direct_light: CelestialReceiverLight,
    ambient_light: AtmosphericAmbientLight,
    boat_shadow: vec2<f32>,
) -> SurfaceLightResponse {
    // Ripples too small to see, their variance chosen: a thin film lies nearly
    // flat.
    const FLAT: f32 = 0.0008;
    sampled_water_slope_covariance = vec3<f32>(FLAT, FLAT, 0.0);
    // Nor does it carry the short waves that break the sea's glint into flecks.
    sampled_octave_slope_variance = 0.0;
    sampled_stand_in_gradient = vec2<f32>(0.0);
    let mirror = water_surface_response(
        WaterBodyResponse(vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0)),
        TerrainSurface(vec3<f32>(0.0), slope, sqrt(2.0 * FLAT), vec2<f32>(0.0)),
        view,
        direct_light,
        ambient_light,
        film,
        boat_shadow,
    );
    let kept = 1.0 - SURF_TRIAL_FILM_DARKENS * film;
    return SurfaceLightResponse(
        kept * sand.clear_sky + mirror.clear_sky,
        kept * sand.canopy + mirror.canopy,
        kept * sand.bounce + mirror.bounce,
        kept * sand.sun + mirror.sun,
        kept * sand.moon + mirror.moon,
    );
}
