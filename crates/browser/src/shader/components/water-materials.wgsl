fn visual_hash_unit(value: u32) -> f32 {
    return f32(value >> 8u) / 16777216.0;
}

// Two independent units from the low and high halves of a hash.
fn visual_hash_unit_pair(value: u32) -> vec2<f32> {
    return vec2<f32>(vec2<u32>(value & 0xffffu, value >> 16u)) / 65536.0;
}

// The current, as `procedural_current_velocity_m_s` in crates/game/src/lib.rs
// gives it, which holds its reasons and constants.
fn ocean_current_m_s(
    position_m: vec2<f32>,
    water_depth_m: f32,
    atmosphere: SurfaceAtmosphereSample,
    surface_tide: SurfaceTideSample,
) -> vec2<f32> {
    if water_depth_m <= 0.0 {
        return vec2<f32>(0.0);
    }
    let latitude_rad = radians(surface_latitude_degrees_at(position_m));
    let sine = sin(latitude_rad);
    let cosine = cos(latitude_rad);
    let polar_capacity = cosine * cosine;
    let gyre_envelope = sine * polar_capacity * polar_capacity;
    let gyre_envelope_gradient_y_per_m = cosine * polar_capacity
        * (polar_capacity - 4.0 * sine * sine)
        * surface_latitude_gradient_rad_per_m_at(position_m);
    let gyre = spatiotemporal_fractal_sample(
        OCEAN_CURRENT_NOISE_FIELD,
        position_m,
        0.25 * scene.world_size_m.x,
        noise_time(scene.ocean_current_noise_time),
        3u,
        0.5,
    );
    let pressure = atmosphere.pressure;
    let gyre_gradient_m_s =
        gyre_envelope * (5500.0 * gyre.gradient + 0.006 * pressure.gradient_m_s)
        + vec2<f32>(
            0.0,
            (5500.0 * gyre.value + 0.006 * pressure.potential_m2_s)
                * gyre_envelope_gradient_y_per_m,
        );
    let tidal_stream_m_s = -2400.0 * polar_capacity
        * pow(1.0 + 400.0 / (water_depth_m + 15.0), 0.75)
        * ocean_tide_height_sample(atmosphere, surface_tide).gradient;
    let stream_m_s = stream_round_land_m_s(
        position_m,
        rotate_left(gyre_gradient_m_s) + tidal_stream_m_s,
    );
    let drag_speed_m_s = 1.4e-4 * water_depth_m / (2.0 * 0.0025);
    return stream_m_s * 2.0 / (1.0 + sqrt(1.0 + 2.0 * length(stream_m_s) / drag_speed_m_s));
}

fn stream_round_land_m_s(position_m: vec2<f32>, stream_m_s: vec2<f32>) -> vec2<f32> {
    let height = smooth_land_height_sample(position_m);
    let slope_per_m = max(length(height.gradient), 1.0e-9);
    let onshore = height.gradient / slope_per_m;
    let shore = 1.0 + max(-height.value, 0.0) / slope_per_m / 400.0;
    let bent_m_s = stream_m_s + reflect(stream_m_s, onshore) / (shore * shore);
    let step_m = 400.0 * bent_m_s / max(length(bent_m_s), 1.0e-9);
    return bent_m_s * stream_open_share(position_m, step_m)
        * stream_open_share(position_m, -step_m);
}

fn stream_open_share(position_m: vec2<f32>, step_m: vec2<f32>) -> f32 {
    let height = vec2<f32>(
        smooth_land_height(position_m + step_m),
        smooth_land_height(position_m + 2.0 * step_m),
    );
    return 1.0 - dot(vec2<f32>(0.5), smoothstep(vec2<f32>(-0.05), vec2<f32>(0.05), height));
}

fn smooth_land_height(position_m: vec2<f32>) -> f32 {
    let landform = broad_landform(position_m, true);
    return landform.x / (18.0 * landform.y);
}

// `smooth_land_height` with its slope.
fn smooth_land_height_sample(position_m: vec2<f32>) -> TerrainNoiseSample {
    let circle_position = periodic_noise_circle_position(position_m);
    let uncut = uncut_landform_sample(
        terrain_simplex_fractal_sample_from_circle(
            TERRAIN_CLUSTER_NOISE_FIELD,
            position_m,
            circle_position,
            8192.0,
            3u,
            0.5,
            TERRAIN_CLUSTER_CIRCLE_OCTAVE_COUNT,
        ),
        terrain_simplex_fractal_sample_from_circle(
            TERRAIN_ISLAND_NOISE_FIELD,
            position_m,
            circle_position,
            1536.0,
            3u,
            TERRAIN_BROAD_NOISE_PERSISTENCE[TERRAIN_ISLAND_NOISE],
            TERRAIN_ISLAND_CIRCLE_OCTAVE_COUNT,
        ),
    );
    let landform = drowned_valley_sample(
        position_m,
        uncut.unscaled,
        uncut.elevation_scale,
        terrain_simplex_fractal_sample_from_circle(
            TERRAIN_RUGGEDNESS_NOISE_FIELD,
            position_m,
            circle_position,
            2048.0,
            3u,
            0.5,
            TERRAIN_REGIONAL_CIRCLE_OCTAVE_COUNT,
        ),
        TerrainNoiseSample(0.0, vec2<f32>(0.0)),
    );
    let height = landform.value / (18.0 * uncut.elevation_scale.value);
    return TerrainNoiseSample(
        height,
        landform.gradient / (18.0 * uncut.elevation_scale.value)
            - height * uncut.elevation_scale.gradient / uncut.elevation_scale.value,
    );
}

fn ocean_forcing_at(position_m: vec2<f32>) -> vec3<f32> {
    let terrain = procedural_terrain_sample(position_m);
    let atmosphere = surface_atmosphere_sample_at(position_m);
    let tide = surface_tide_sample_at(position_m);
    let forcing = ocean_forcing_from_surface(position_m, terrain.elevation_m, atmosphere, tide);
    return vec3<f32>(
        ocean_current_m_s(
            position_m,
            forcing.water_depth_m,
            atmosphere,
            tide,
        ),
        combined_sea_height_m(forcing.sea, sheltered_swell(position_m, forcing.swell_share), forcing.water_depth_m),
    );
}

// The land composition records the share of its covers that wet: sand,
// intertidal ground and rock, where no snow covers them; the share of those
// that is sand or intertidal ground; and its unresolved slope, which the
// water above hides in its own. Compromises: vegetation, whose leaves wet
// too, never darkens; and snow, whose wetting a film over a diffuse surface
// does not describe, is left out. While `surface_baking` is set, it takes
// the dry, snowless, unseasoned state and also records how its colour
// responds to autumn and dormancy, so the scene applies their live amounts
// per pixel.
struct SurfaceBakeFactors {
    wettable_share: f32,
    sediment_share: f32,
    sand_cover: f32,
    // The bed's sand before its cover breaks up.
    sand_share: f32,
    unresolved_slope: f32,
    // Colour changes at full autumn and at full dormancy, each alone.
    autumn_color: vec3<f32>,
    dormancy_color: vec3<f32>,
    snow_rank: f32,
    // How high the stone, shrub or tree here stands above the ground.
    body_height_m: f32,
    snow_detail_gradient: vec2<f32>,
};

var<private> surface_baking: bool = false;
// Whether covers break into patches and bodies, as the bake and direct
// composition do. The lighting tests leave it unset and measure the smooth
// shares, whose means the patches keep.
var<private> covers_broken: bool = false;
var<private> surface_bake_factors: SurfaceBakeFactors;

// Snow's relief per unit of the micro-relief field's.
const SNOW_MICRO_RELIEF: f32 = 0.22;

// Tropical sand of shell and coral as an sRGB palette colour: it returns about
// 0.60, 0.53 and 0.42 of red, green and blue light (typical dry sand, rounded
// from memory, unverified).
const CARBONATE_SAND_COLOR = vec3<f32>(0.80, 0.76, 0.67);

const WRACK_COLOR = vec3<f32>(0.24, 0.19, 0.14);

fn snow_color(surface_grade: f32) -> vec3<f32> {
    return mix(
        vec3<f32>(0.72, 0.76, 0.77),
        vec3<f32>(0.96, 0.97, 0.96),
        0.55 + 0.20 * surface_grade,
    );
}

// Plant and litter colours as sRGB palette colours of canopy reflectances
// typical of published leaf and canopy spectra: chlorophyll wells near 450 and
// 675 nm around a peak at 550 nm, so green canopies return 0.6-0.8 parts of
// red per part of green in linear light, and cured ones more red than green.
// The curves behind them are rounded from memory, unverified.
const GREEN_GRASS_COLOR = vec3<f32>(0.28, 0.32, 0.19);
const CURED_GRASS_COLOR = vec3<f32>(0.54, 0.46, 0.31);
const CROWN_COLOR = vec3<f32>(0.23, 0.28, 0.16);
const DRY_CROWN_COLOR = vec3<f32>(0.32, 0.32, 0.21);
const BARE_TWIG_COLOR = vec3<f32>(0.36, 0.31, 0.25);
const BARE_SOIL_COLOR = vec3<f32>(0.47, 0.405, 0.31);
const AUTUMN_YELLOW_COLOR = vec3<f32>(0.52, 0.41, 0.17);
const AUTUMN_RUSSET_COLOR = vec3<f32>(0.44, 0.26, 0.16);

// Autumn cures part of the grass; frost cures most of it.
fn seasoned_grass_color(color: vec3<f32>, autumn: f32, dormancy: f32) -> vec3<f32> {
    return mix(mix(color, CURED_GRASS_COLOR, 0.35 * autumn), CURED_GRASS_COLOR * 0.85, 0.65 * dormancy);
}

// The `deciduous` share of the crowns turns, each to its own `hue` between
// yellow and russet, then stands bare.
fn seasoned_forest_color(
    color: vec3<f32>,
    autumn: f32,
    dormancy: f32,
    deciduous: f32,
    hue: f32,
) -> vec3<f32> {
    let turned = mix(AUTUMN_YELLOW_COLOR, AUTUMN_RUSSET_COLOR, hue);
    return mix(mix(color, turned, 0.75 * autumn * deciduous), BARE_TWIG_COLOR, 0.9 * dormancy * deciduous);
}

// The covers that grow on rock at the shore and beneath water, as sRGB
// palette colours, with figures read from secondary sources
// (unverified):
// - Kelp, turf algae, and coral, which look alike from above (Hochberg et
//   al. 2003, Remote Sens. Environ. 85, group coral and algae spectrally):
//   linear 0.09, 0.064 and 0.036 in red, green and blue, within the 0.05-0.20
//   at 550 nm Ma et al. (2021, Remote Sens. 13, 1169) retrieve for coral and
//   algae against sand's 0.35-0.50.
// - Fucoids and barnacles across the tides: olive-brown fucoids reflect
//   about 4-8%, and wave exposure trades them for barnacles and mussels
//   (Lewis 1964, The Ecology of Rocky Shores).
// - The littoral fringe's black lichen, Verrucaria (Hydropunctaria) maura,
//   with cyanobacteria: near black when wet, a dull dark brown when dry,
//   about 4-6%.
const SUBTIDAL_BIOTA_COLOR = vec3<f32>(0.33, 0.28, 0.21);
const INTERTIDAL_BIOTA_COLOR = vec3<f32>(0.29, 0.27, 0.19);
const SPLASH_LICHEN_COLOR = vec3<f32>(0.27, 0.255, 0.23);
// Crusts of pale map and crab's-eye lichens on dry rock (placeholder).
const ROCK_LICHEN_COLOR = vec3<f32>(0.58, 0.57, 0.47);

// How open a shore lies to the waves, from 0 for inner bays to 1: the wind
// sea's share averaged over every direction, between the shares that a tenth
// and two thirds of the shores of three worlds stay below. Compromise: the
// limits are chosen, as no measured exposure scale fits seas this small.
fn shore_exposure(position_m: vec2<f32>) -> f32 {
    let mean_layer = i32(textureNumLayers(open_water_map)) - 1;
    return smoothstep(0.03, 0.22, open_water_layer(position_m, mean_layer).x / 65535.0);
}

// A ground's colour under a `share` of wracks, which lie in tufts of dark olive
// and ochre fronds.
fn under_weed(color: vec3<f32>, share: f32, position_m: vec2<f32>) -> vec3<f32> {
    if share <= 0.0 && !EVALUATE_ALL_BRANCHES {
        return color;
    }
    let tufts = cover_noise(WEED_TUFT_NOISE_FIELD, position_m, 4.0, 2u, 0.8).value;
    let fronds = mix(INTERTIDAL_BIOTA_COLOR, vec3<f32>(0.37, 0.32, 0.20), smoothstep(-0.2, 2.4, tufts))
        * clamp(1.0 + 0.2 * creases(LEAF_NOISE_FIELD, position_m, 1.1, 5u, 0.85), 0.55, 1.4);
    return mix(color, fronds, share);
}

fn terrain_surface(
    position_m: vec2<f32>,
    elevation_m: f32,
    terrain_gradient: vec2<f32>,
    material_elevation_m: f32,
    material_gradient: vec2<f32>,
    coastal_rock_amount: f32,
    coastal_outcrop_amount: f32,
    coastal_sediment_amount: f32,
    water_height_m: f32,
    surface: f32,
    atmosphere: SurfaceAtmosphereSample,
) -> TerrainSurface {
    let land_color_gate = land_material_color_visibility();
    let solid_color_gate = solid_material_color_visibility();
    if material_feature_visibility().x <= 0.0 {
        return TerrainSurface(
            vec3<f32>(0.16, 0.24, 0.12),
            vec2<f32>(0.0),
            0.0,
            vec2<f32>(0.0),
        );
    }
    let slope = length(material_gradient);
    let is_water = elevation_m < water_height_m;
    let bed_unseen = is_water
        && !water_shows_bed(water_height_m - elevation_m, SEAWATER_OPTICS);
    if bed_unseen && !EVALUATE_ALL_BRANCHES {
        return visual_water_surface(position_m, vec3<f32>(0.0), elevation_m, atmosphere);
    }
    // Ground beneath water keeps the composition it has dry, as the bake
    // holds it, without snow or seasons.
    let dry = surface_baking || is_water;

    var micro_height = TerrainNoiseSample(0.0, vec2<f32>(0.0));
    var micro_unresolved = 0.0;
    if landscape_visibility.z > 0.0 {
        micro_height = material_micro_relief_sample(position_m, 2.5);
        micro_unresolved = material_micro_relief_unresolved_slope(2.5);
    }
    let surface_grade = clamp(
        0.5 + landscape_visibility.z
            * (0.40 * surface + 0.22 * micro_height.value),
        0.0,
        1.0,
    );
    var snow_amount = smoothstep(
        0.10,
        0.55,
        local_snow_cover_from_atmosphere(
            material_elevation_m,
            atmosphere,
        ),
    );
    if dry {
        snow_amount = 0.0;
    }
    var snow_surface = TerrainSurface(
        solid_color_gate.y * snow_color(surface_grade),
        SNOW_MICRO_RELIEF * micro_height.gradient,
        SNOW_MICRO_RELIEF * micro_unresolved,
        vec2<f32>(0.0),
    );
    if snow_amount >= 1.0 && !covers_broken && !EVALUATE_ALL_BRANCHES {
        return snow_surface;
    }
    var vegetation = 0.0;
    if landscape_visibility.y > 0.0 {
        vegetation = material_fractal_value(
            VEGETATION_NOISE_FIELD,
            position_m,
            1536.0,
            4u,
        );
    }
    // Exposure and alpine rock lines are compressed to the islands' low relief.
    let altitude_exposure = smoothstep(50.0, 200.0, material_elevation_m);
    let rock_slope_threshold = TERRAIN_CLIFF_SLOPE
        * mix(3.0, 0.8, altitude_exposure)
        * mix(0.72, 1.28, smoothstep(-0.45, 0.45, surface));
    let alpine_rock_line_m = 110.0 + 45.0 * vegetation;
    let slope_rock = smoothstep(
        0.65 * rock_slope_threshold,
        1.35 * rock_slope_threshold,
        slope,
    );
    let outcrop_rock = smoothstep(0.05, 0.65, coastal_outcrop_amount);
    let alpine_rock = smoothstep(
        alpine_rock_line_m - 35.0,
        alpine_rock_line_m + 55.0,
        material_elevation_m,
    );
    // Intertidal ground spans the astronomical tide's reach.
    let intertidal_ceiling_m = 0.5 * tide_reference_range_m();
    let above_intertidal_floor = smoothstep(
        -intertidal_ceiling_m - 0.8,
        -intertidal_ceiling_m + 0.3,
        material_elevation_m,
    );
    let above_tide_m = max(material_elevation_m - intertidal_ceiling_m, 0.0);
    // The climate's mean wind sea and swell run up a shore of its slope to the
    // height R that 2% of run-up maxima pass; the share that pass a height z
    // above high water is 0.02^((z/R)²). Compromises: inner bays keep an eighth
    // of the open shore's run-up, which is chosen; the maxima are taken as
    // Rayleigh-distributed, as wave heights are; splash, which reaches many
    // metres higher on exposed cliffs, even tens (Lewis 1964), runs up as on
    // the steepest shore Stockdon et al. fitted; and the swell enters at its
    // root-mean-square height, the wind sea at its mean.
    let exposure = shore_exposure(position_m);
    var sprayed = 1.0;
    if above_tide_m > 0.0 || EVALUATE_ALL_BRANCHES {
        let mean_sea = wave_climate_mean_sea();
        let swell = background_swell_climate(atmosphere.climate.latitude_degrees);
        let run_up_m = mix(0.125, 1.0, exposure) * wave_run_up_m(
            combined_sea_height_m(mean_sea, swell, OCEAN_FLOOR_DEPTH_M),
            combined_peak_wavelength_m(mean_sea, swell),
            min(slope, STEEPEST_FITTED_SHORE_SLOPE),
        );
        let run_ups = above_tide_m / run_up_m;
        sprayed = pow(0.02, run_ups * run_ups);
    }
    // Soil and plants come down to the tide on sheltered shores, and spray
    // strips them from open ones. Compromise: how far is chosen, also in
    // `spray_rock`.
    let coastal_rock = smoothstep(0.10, 0.82, coastal_rock_amount)
        * mix(1.0, mix(0.25, 1.0, smoothstep(0.0, 0.6, exposure)), smoothstep(0.0, 0.8, above_tide_m));
    let beach_sediment = smoothstep(0.08, 0.42, coastal_sediment_amount);
    let spray_rock = above_intertidal_floor * exposure * pow(sprayed, 0.4) * (1.0 - beach_sediment);

    let beach_bottom_m = mix(-0.15, -4.0, beach_sediment);
    let beach_top_m = mix(-0.15, 1.4, beach_sediment);
    let beach_micro_height_m = mix(
        0.22,
        0.06,
        smoothstep(0.25, 0.85, beach_sediment),
    );
    let country = country_rock(position_m, 0.6);
    // Corals and shells give about half of a warm beach's sand (a guess).
    let beach_sand = mix(country.sand, CARBONATE_SAND_COLOR, 0.45 * smoothstep(
        17.0,
        25.0,
        atmosphere.climate.annual_mean_air_temperature_c,
    ));
    let beach_color = mix(
        0.75 * beach_sand,
        beach_sand,
        clamp(0.18 + 0.62 * beach_sediment + 0.16 * surface_grade, 0.0, 1.0),
    );
    let above_beach_bottom = smoothstep(
        beach_bottom_m - 0.8,
        beach_bottom_m + 0.3,
        material_elevation_m,
    );
    // Swash carries sand off all but gentle slopes. Its hold fades from the
    // waterline to the beach's lower edge, below which slopes bare rock as the
    // bed's sand thins out on them, rather than by the land's cliff rule.
    let swash = smoothstep(beach_bottom_m, 0.0, material_elevation_m);
    var rock_cover = clamp(
        1.0
            - (1.0 - swash * slope_rock)
                * (1.0 - outcrop_rock)
                * (1.0 - alpine_rock)
                * (1.0 - spray_rock)
                * (1.0 - coastal_rock),
        0.0,
        1.0,
    );
    let beach_elevation = above_beach_bottom * (1.0 - smoothstep(
        beach_top_m - 0.2,
        beach_top_m + 1.5,
        material_elevation_m,
    ));
    // Below the beach, sand covers the bed in proportion to the beach's
    // sediment b against the share of time M the waves move it, b / (b + M
    // (1 - b)), where supply from the beach and export by the waves balance:
    // the beach's share where the waves always move it, filling quiet beds,
    // and none on bare rock. The bed takes it across the beach's lower edge.
    // Compromises: supply and export run at equal rates; and reefs and
    // headlands shelter no bed, as the mobility table takes the open sea's waves.
    let sand_mobility = seabed_mobility(-material_elevation_m).x;
    let bed_sand = beach_sediment
        / max(beach_sediment + sand_mobility * (1.0 - beach_sediment), 1e-6);
    // The bed's sand rests on slopes up to its angle of rest, which is the
    // same under water as in air (Carrigy 1970, Sedimentology 14): 30-35° for
    // natural sands, figures taken from the paper's body as others cite it
    // (unverified; Kleinhans et al. 2011 cite it for 25-45° by grain shape).
    // Compromise: sand thins out from a slope of 0.3, a guess, since waves and
    // rough rock shed it from gentler slopes too. A narrower range would end it
    // along the smooth line where a reef's wall meets the bed.
    var sediment_capacity = clamp(
        beach_sediment * beach_elevation * (1.0 - smoothstep(
            mix(0.3, 0.10, swash),
            mix(0.7, 0.30, swash),
            slope,
        ))
            + bed_sand * (1.0 - above_beach_bottom) * (1.0 - smoothstep(0.3, 0.7, slope)),
        0.0,
        1.0,
    );
    // Ground the tide never uncovers is bare rock where sand leaves it, taking
    // it across the same width as the beach's lower edge.
    var tidal_capacity = 1.0 - smoothstep(
        intertidal_ceiling_m - 0.2,
        intertidal_ceiling_m + 1.0,
        material_elevation_m,
    );
    // Wracks cover sheltered rock up to high water, and waves leave open shores
    // to barnacles above a low belt (Lewis 1964). Compromise: the levels and
    // shares are chosen.
    let weed_top_m = mix(0.8, -0.1, exposure) * intertidal_ceiling_m;
    let weed_share = 0.03 + mix(0.95, 0.6, exposure) * (1.0 - smoothstep(
        weed_top_m - 0.5 * intertidal_ceiling_m,
        weed_top_m + 0.4 * intertidal_ceiling_m,
        material_elevation_m,
    ));
    surface_bake_factors.sand_share = (1.0 - rock_cover) * sediment_capacity;
    // The covers fall apart into patches with ragged edges, rock at its edges
    // into boulders and cobbles.
    var boulders: Strewn;
    var cobbles: Strewn;
    var wrack = 0.0;
    var body_height_m = 0.0;
    var rock_share = rock_cover;
    // How far inside its plants' patch a spot lies, to 1.
    var patch_depth = 0.0;
    var foot = 0.0;
    var sunk = 0.0;
    // How far growth hides sunk rock's stones, its grain and most of its joints.
    // Under growth, stones would show mainly as outlines: smooth arcs and rows
    // of dots.
    let overgrown = smoothstep(-0.5, 1.5, -material_elevation_m);
    if covers_broken {
        // Water blurs the bed's edges with depth. Compromise: the bake blurs
        // them, whatever the tide and the water's clarity.
        sunk = smoothstep(-0.5, 5.0, -material_elevation_m);
        // The patches the longest octaves draw alone.
        let rock_patch = broken_share(min(rock_cover, 0.9), ROCK_COVER_NOISE_FIELD, position_m, 70.0, 4u, 0.68, 0.3);
        // No plants grow below high water.
        if tidal_capacity < 1.0 || EVALUATE_ALL_BRANCHES {
            patch_depth = smoothstep(
                0.5,
                0.95,
                (1.0 - rock_patch)
                    * (1.0 - broken_share(sediment_capacity, SEDIMENT_COVER_NOISE_FIELD, position_m, 60.0, 4u, 0.76, 0.3))
                    * (1.0 - broken_share(tidal_capacity, TIDAL_COVER_NOISE_FIELD, position_m, 40.0, 4u, 0.66, 0.3)),
            );
        }
        // Soil and sand gather in the hollows of the barest rock.
        rock_share = broken_share(
            min(rock_cover, 0.9),
            ROCK_COVER_NOISE_FIELD,
            position_m,
            70.0,
            // Tufts fray the edge of growth more finely than rock breaks.
            select(7u, 9u, overgrown > 0.0),
            0.68,
            mix(0.18, 0.8, sunk),
        );
        // Solid rock closes the gaps between its blocks, until none show.
        let ledge = smoothstep(0.75, 0.95, rock_share);
        // Loose stones gather about the rock they broke from. The coarse patch
        // changes little across a stone, so few are cut. Compromise: how close
        // they gather is chosen.
        let stony = rock_patch * smoothstep(0.03, 0.4, rock_patch);
        let stones_show = stony > 0.0 && ledge < 1.0 && overgrown < 1.0;
        if stones_show || EVALUATE_ALL_BRANCHES {
            // `strewn` keeps sparse stones by the square root of their share, so
            // the square thins them out evenly.
            let bare = 1.0 - overgrown;
            let stone_share = select(0.0, bare * bare * split_share(stony), stones_show);
            boulders = strewn(
                STONE_NOISE_FIELD,
                0u,
                roughened(STONE_OUTLINE_NOISE_FIELD, position_m, 2.2, 0.34),
                2.6,
                stone_share,
            );
            cobbles = strewn(STONE_NOISE_FIELD, 1u, position_m, 0.6, stone_share);
        }
        // Growth spreads from solid rock over all of the rock's share.
        rock_cover = max(
            1.0 - (1.0 - boulders.cover) * (1.0 - cobbles.cover),
            smoothstep(mix(0.75, 0.0, overgrown), mix(0.95, 1.0, overgrown), rock_share),
        );
        // Boulders lie sunk in the ground; solid rock stands out of it in low
        // ledges. Compromise: both are only drawn, so boats sail through them
        // and run aground on the terrain alone.
        body_height_m = max(
            (1.0 - ledge) * step(0.5, boulders.cover) * 0.6 * boulders.radius_m * sqrt(max(boulders.dome, 0.0)),
            0.75 * ledge,
        );
        // Ground at the foot of stones and ledges stays wet and shaded.
        foot = max(max(boulders.foot, 0.7 * cobbles.foot), smoothstep(0.6, 0.85, rock_share)) * (1.0 - overgrown);
        sediment_capacity = broken_share(
            sediment_capacity,
            SEDIMENT_COVER_NOISE_FIELD,
            position_m,
            60.0,
            7u,
            0.76,
            mix(0.12, 0.8, sunk),
        );
        tidal_capacity = broken_share(tidal_capacity, TIDAL_COVER_NOISE_FIELD, position_m, 40.0, 7u, 0.66, 0.12);
        // Scraps of weed the last tides left along their highest reach, in thin
        // lines that swell, thin out and stop with the supply. Compromise: every
        // beach has some, whatever grows offshore.
        for (var line = 0u; line < 2u; line++) {
            let line_m = intertidal_ceiling_m + 0.3 - 0.16 * f32(line);
            let near = abs(material_elevation_m - line_m) <= 0.13 + slope;
            if !near && !EVALUATE_ALL_BRANCHES {
                continue;
            }
            // Each line reads the noise at its own place.
            let place_m = position_m + vec2<f32>(0.0, 3000.0 * f32(line + 1u));
            let supply = exp(1.2 * cover_noise(WRACK_NOISE_FIELD, place_m, 61.0, 5u, 0.8).value - 0.7);
            let wandering_m = 0.07 * terrain_simplex_noise_value(noise_key(WRACK_NOISE_FIELD, 8u), place_m, 31.0)
                + 0.03 * terrain_simplex_noise_value(noise_key(WRACK_NOISE_FIELD, 9u), place_m, 7.0);
            let from_line = (material_elevation_m - line_m - wandering_m)
                / max((0.12 + 0.12 * min(supply, 3.0)) * slope, 0.003);
            wrack += select(0.0, 0.22 * min(supply, 2.5) * exp(-from_line * from_line), near);
        }
        if wrack > 0.001 || EVALUATE_ALL_BRANCHES {
            wrack = 0.7 * broken_share(min(wrack, 0.8), WRACK_NOISE_FIELD, position_m, 1.3, 5u, 0.85, 0.4);
        }
    }
    let non_rock_cover = 1.0 - rock_cover;
    let sediment_cover = non_rock_cover * sediment_capacity;
    let non_rock_sediment_cover = non_rock_cover - sediment_cover;
    let tidal_cover = non_rock_sediment_cover * tidal_capacity;
    let vegetation_cover = non_rock_sediment_cover - tidal_cover;
    let intertidal_cover = tidal_cover * above_intertidal_floor;
    let intertidal_grade = clamp(
        0.20 + 0.42 * surface_grade + 0.22 * coastal_rock_amount,
        0.0,
        1.0,
    );
    var intertidal_color = mix(
        vec3<f32>(0.20, 0.22, 0.18),
        vec3<f32>(0.43, 0.40, 0.31),
        intertidal_grade,
    );
    var intertidal_gradient = mix(0.12, 0.28, coastal_rock_amount) * micro_height.gradient;
    if covers_broken && (intertidal_cover > 0.002 || EVALUATE_ALL_BRANCHES) {
        let weed = broken_share(weed_share, WEED_COVER_NOISE_FIELD, position_m, 15.0, 7u, 0.75, 0.35);
        let shingle = strewn(STONE_NOISE_FIELD, 2u, position_m, 0.24, 0.9);
        intertidal_color = under_weed(
            mix(country.dark, country.pale, 0.5) * mix(
                1.0,
                (0.75 + 0.5 * visual_hash_unit(shingle.hash)) * (0.75 + 0.4 * shingle.dome),
                shingle.seen,
            ),
            weed,
            position_m,
        );
        intertidal_gradient += (0.5 - 0.35 * weed) * shingle.slope;
    }
    let intertidal_surface = TerrainSurface(
        land_color_gate.z * intertidal_color,
        intertidal_gradient,
        mix(0.12, 0.28, coastal_rock_amount) * micro_unresolved,
        vec2<f32>(0.0),
    );
    let beach_surface = TerrainSurface(
        land_color_gate.w * (1.0 - 0.25 * foot) * mix(beach_color, WRACK_COLOR, wrack),
        beach_micro_height_m * micro_height.gradient,
        beach_micro_height_m * micro_unresolved,
        vec2<f32>(0.0),
    );

    // A treeline compressed to the islands' low relief.
    let tree_line = 1.0 - smoothstep(150.0, 250.0, material_elevation_m);
    let forest_amount = smoothstep(-0.18, 0.35, vegetation)
        * tree_line
        * (1.0 - smoothstep(0.04, 0.08, slope));
    var canopy_detail = TerrainNoiseSample(0.0, vec2<f32>(0.0));
    var canopy_unresolved = 0.0;
    var canopy_cluster = 0.0;
    let canopy_visible = forest_amount > 0.0 && landscape_visibility.y > 0.0;
    if canopy_visible || EVALUATE_ALL_BRANCHES {
        canopy_detail = noise_sample_or_zero(material_fractal_sample(
            CANOPY_DETAIL_NOISE_FIELD,
            position_m,
            56.0,
            3u,
        ), canopy_visible);
        canopy_unresolved = select(
            0.0,
            sqrt(material_fractal_unresolved_slope_variance(56.0, 3u)),
            canopy_visible,
        );
        canopy_cluster = select(0.0, smoothstep(
            -0.22,
            0.38,
            canopy_detail.value + 0.32 * vegetation,
        ), canopy_visible);
    }
    let dryness = ground_dryness(atmosphere.climate, vegetation);
    var forest_visibility = clamp(
        forest_amount
            * canopy_cluster
            * landscape_visibility.y,
        0.0,
        1.0,
    );
    // Heights cure grass as drought does.
    var cured = clamp(0.08 + 0.75 * dryness + 0.25 * smoothstep(8.0, 150.0, material_elevation_m), 0.0, 1.0);
    var bare = 0.03 + 0.35 * dryness;
    var forest_color = mix(CROWN_COLOR, DRY_CROWN_COLOR, dryness);
    var grass_tone = 0.9 + 0.2 * surface_grade;
    var crown_slope = 3.5 * canopy_detail.gradient;
    // Conifers and the evergreens of warm climates keep their leaves.
    let annual_temperature_c = atmosphere.climate.annual_mean_air_temperature_c
        - 0.0065 * max(material_elevation_m, 0.0);
    var deciduous = 0.75 * smoothstep(0.0, 8.0, annual_temperature_c)
        * (1.0 - smoothstep(14.0, 20.0, annual_temperature_c));
    var autumn_hue = 0.5;
    if covers_broken && (vegetation_cover > 0.002 || EVALUATE_ALL_BRANCHES) {
        bare = broken_share(bare, BARE_COVER_NOISE_FIELD, position_m, 17.0, 6u, 0.7, 0.25);
        cured = broken_share(cured, CURED_COVER_NOISE_FIELD, position_m, 40.0, 7u, 0.75, 0.6);
        // Trees stand where the wood is, with scrub around it, thinner where
        // the ground is dry or cold, all in thickets and clearings.
        // Compromise: the scrub's shares are guesses.
        let scrub_share = mix(0.6, 0.15, dryness) * smoothstep(-5.0, 5.0, annual_temperature_c);
        let crown_share = split_share(broken_share(
            max(forest_visibility, scrub_share),
            SCRUB_COVER_NOISE_FIELD,
            position_m,
            45.0,
            6u,
            0.72,
            0.6,
        ));
        let outline_m = roughened(CROWN_OUTLINE_NOISE_FIELD, position_m, 1.6, 0.42);
        let trees = strewn(CROWN_NOISE_FIELD, 0u, outline_m, 5.5, crown_share * smoothstep(0.0, 0.3, forest_visibility));
        let shrubs = strewn(CROWN_NOISE_FIELD, 1u, mix(position_m, outline_m, 0.5), 1.9, crown_share);
        let under_tree = trees.cover >= 0.5;
        var crown = shrubs;
        if under_tree {
            crown = trees;
        }
        let shade = 1.0 - forest_visibility;
        forest_visibility = 1.0 - (1.0 - trees.cover) * (1.0 - shrubs.cover);
        // Trees carry their round crowns on low trunks.
        let crown_height_m = step(0.5, crown.cover) * step(1e-3, crown.radius_m)
            * (select(0.1, 0.8, under_tree) + crown.radius_m * sqrt(max(crown.dome, 0.0)));
        if rock_cover < 0.5 && sediment_capacity < 0.5 && tidal_capacity < 0.5 {
            // Scraps of a patch hold no whole tree, and bodies narrower than
            // the steps of `ground_body_light` would cast a row of shadows.
            body_height_m = patch_depth * crown_height_m;
        }
        let kind = visual_hash_unit_pair(crown.hash);
        let foliage = creases(LEAF_NOISE_FIELD, position_m, 0.7, 5u, 0.8);
        // A crown's rim holds lower, shaded leaves and its top young ones.
        forest_color *= mix(
            1.0,
            (0.76 + 0.42 * crown.dome) * (0.85 + 0.3 * kind.x),
            crown.seen,
        ) * max(1.0 + 0.24 * foliage, 0.35);
        deciduous = mix(deciduous, step(kind.y, deciduous), crown.seen);
        autumn_hue = mix(0.5, kind.x, crown.seen);
        crown_slope = 0.7 * crown.slope;
        // Grass under a closing wood stands in litter and shade.
        grass_tone = (1.0 + 0.11 * foliage) * (0.65 + 0.35 * shade);
    }
    var grass_color = grass_tone * mix(mix(GREEN_GRASS_COLOR, CURED_GRASS_COLOR, cured), BARE_SOIL_COLOR, bare);
    var autumn = autumn_vegetation_amount_from_anomaly(
        material_elevation_m,
        atmosphere.temperature_anomaly.value,
        atmosphere.climate,
    );
    var dormancy = vegetation_dormancy_from_anomaly(
        material_elevation_m,
        atmosphere.temperature_anomaly.value,
        atmosphere.climate,
    );
    if dry {
        autumn = 0.0;
        dormancy = 0.0;
    }
    let unseasoned_grass_color = grass_color;
    let unseasoned_forest_color = forest_color;
    grass_color = seasoned_grass_color(grass_color, autumn, dormancy);
    forest_color = seasoned_forest_color(forest_color, autumn, dormancy, deciduous, autumn_hue);
    let vegetation_surface = TerrainSurface(
        land_color_gate.x * (1.0 - forest_visibility) * grass_color
            + land_color_gate.y * forest_visibility * forest_color,
        mix(
            0.14 * micro_height.gradient,
            crown_slope + 0.24 * micro_height.gradient,
            forest_visibility,
        ),
        mix(
            0.14 * micro_unresolved,
            length(vec2<f32>(3.5 * canopy_unresolved, 0.24 * micro_unresolved)),
            forest_visibility,
        ),
        vec2<f32>(0.0),
    );
    let bare_rock_cover = rock_cover + tidal_cover - intertidal_cover;
    var rock_surface = vegetation_surface;
    if bare_rock_cover > 0.0 || EVALUATE_ALL_BRANCHES {
        rock_surface = select_terrain_surface(rock_surface, terrain_rock_surface(
            position_m,
            terrain_gradient,
            material_gradient,
            elevation_m,
            country,
        ), bare_rock_cover > 0.0);
        // Rock beneath low water takes the brown cover, at every depth the
        // view shows, since water clear enough to show it lights it above what
        // the cover needs; rock across the tide's band takes seaweed and
        // barnacles, and rock above it black lichen as far as waves run up.
        var lichen = sprayed;
        let above_tides = above_intertidal_floor * (1.0 - tidal_capacity);
        let rock_broken = covers_broken && (bare_rock_cover > 0.002 || EVALUATE_ALL_BRANCHES);
        if rock_broken {
            // Grazers and loose blocks keep a third of the band bare
            // (placeholder).
            if above_tides > 0.0 || EVALUATE_ALL_BRANCHES {
                lichen = broken_share(0.65 * lichen, LICHEN_COVER_NOISE_FIELD, position_m, 14.0, 7u, 0.75, 0.4);
            }
            // Pale crusts take the rock that waves no longer wash. From afar
            // they only grey it, as on orthophotos of lava coasts, so their
            // patches stay small. Compromise: their cover is chosen.
            rock_surface.color = mix(
                rock_surface.color,
                solid_color_gate.x * ROCK_LICHEN_COLOR,
                0.3 * broken_share(
                    (0.1 + 0.6 * surface_grade) * above_tides * (1.0 - sprayed),
                    ROCK_LICHEN_NOISE_FIELD,
                    position_m,
                    1.6,
                    5u,
                    0.8,
                    0.6,
                ),
            );
        }
        var tidal_color = INTERTIDAL_BIOTA_COLOR;
        if rock_broken && (above_intertidal_floor * tidal_capacity > 0.002 || EVALUATE_ALL_BRANCHES) {
            // Barnacles and grazed rock, about as pale as the dry rock above,
            // show between the weed.
            let weed = broken_share(
                weed_share,
                WEED_COVER_NOISE_FIELD,
                position_m,
                9.0,
                6u,
                0.8,
                0.3,
            );
            tidal_color = under_weed(0.92 * rock_surface.color, weed, position_m);
        }
        rock_surface.color = solid_color_gate.x * (
            (1.0 - above_intertidal_floor) * SUBTIDAL_BIOTA_COLOR
                + above_intertidal_floor * tidal_capacity * tidal_color
                + above_tides * lichen * SPLASH_LICHEN_COLOR
        ) + above_tides * (1.0 - lichen) * rock_surface.color;
        if rock_broken {
            // Stones stand out by their own shade and rounded relief.
            var stone = cobbles;
            if boulders.cover >= 0.5 {
                stone = boulders;
            }
            // Each lies tilted its own way, with a worn flat top and a rim
            // that falls away, until they close into solid rock.
            let kind = visual_hash_unit_pair(stone.hash);
            let rim = smoothstep(0.45, 1.0, sqrt(max(1.0 - stone.dome, 0.0)));
            let solid = smoothstep(0.45, 0.9, rock_share);
            let loose = stone.seen * (1.0 - solid) * (1.0 - overgrown);
            let slab = rock_slab(roughened(ROCK_JOINT_NOISE_FIELD, position_m, 3.0, 0.2));
            let split = slab.shown * solid * (1.0 - 0.7 * overgrown);
            var grain = 0.0;
            if overgrown < 1.0 || EVALUATE_ALL_BRANCHES {
                // Grain finer than the eye follows from afar blurs.
                grain = mix(0.15, 0.07, smoothstep(0.04, 0.2, visual_pixel_footprint_m)) * (1.0 - overgrown)
                    * cover_noise(ROCK_TONE_NOISE_FIELD, slab.bedding_m, 14.0, 6u, 0.75).value;
            }
            if overgrown > 0.0 || EVALUATE_ALL_BRANCHES {
                grain += 0.2 * overgrown
                    * cover_noise(ROCK_TONE_NOISE_FIELD, position_m, 9.0, 6u, 0.8).value;
            }
            rock_surface.color *= mix(1.0, (0.86 + 0.28 * kind.x) * (1.0 - 0.22 * rim), loose)
                * mix(1.0, (0.92 + 0.16 * slab.kind.z) * (1.0 - 0.45 * slab.crack), split)
                * max(
                    1.0 + 0.11 * creases(LEAF_NOISE_FIELD, position_m, 1.7, 5u, 0.9) + grain,
                    0.45,
                );
            rock_surface.detail_gradient += loose * (1.1 * (0.3 + 0.7 * rim) * stone.slope + 0.5 * (kind - 0.5))
                + 0.5 * split * (slab.kind.xy - 0.5);
        }
    }
    let composed_surface = TerrainSurface(
        // Palette colours average by their squares, close to their linear
        // light, so a mix keeps the colour of the covers it averages.
        sqrt(vegetation_cover * vegetation_surface.color * vegetation_surface.color
            + intertidal_cover * intertidal_surface.color * intertidal_surface.color
            + sediment_cover * beach_surface.color * beach_surface.color
            + bare_rock_cover * rock_surface.color * rock_surface.color),
        vegetation_cover * vegetation_surface.detail_gradient
            + intertidal_cover * intertidal_surface.detail_gradient
            + sediment_cover * beach_surface.detail_gradient
            + bare_rock_cover * rock_surface.detail_gradient,
        vegetation_cover * vegetation_surface.unresolved_slope
            + intertidal_cover * intertidal_surface.unresolved_slope
            + sediment_cover * beach_surface.unresolved_slope
            + bare_rock_cover * rock_surface.unresolved_slope,
        vec2<f32>(0.0),
    );
    if covers_broken {
        let rank = snow_rank(position_m, max(bare_rock_cover, vegetation_cover * forest_visibility));
        surface_bake_factors.snow_rank = rank;
        snow_amount = ranked_snow(snow_amount, rank);
        snow_surface.color = solid_color_gate.y * snow_color(rank);
    }
    surface_bake_factors.wettable_share = (1.0 - vegetation_cover) * (1.0 - snow_amount);
    surface_bake_factors.sediment_share = (sediment_cover + intertidal_cover)
        / max(1.0 - vegetation_cover, 1e-4);
    surface_bake_factors.sand_cover = sediment_cover;
    surface_bake_factors.unresolved_slope = composed_surface.unresolved_slope;
    if surface_baking {
        // Linear in each amount, so their cross term is dropped.
        let grass_share = land_color_gate.x * vegetation_cover * (1.0 - forest_visibility);
        let forest_share = land_color_gate.y * vegetation_cover * forest_visibility;
        surface_bake_factors.autumn_color = grass_share
            * (seasoned_grass_color(unseasoned_grass_color, 1.0, 0.0) - unseasoned_grass_color)
            + forest_share * (
                seasoned_forest_color(unseasoned_forest_color, 1.0, 0.0, deciduous, autumn_hue)
                    - unseasoned_forest_color
            );
        surface_bake_factors.dormancy_color = grass_share
            * (seasoned_grass_color(unseasoned_grass_color, 0.0, 1.0) - unseasoned_grass_color)
            + forest_share * (
                seasoned_forest_color(unseasoned_forest_color, 0.0, 1.0, deciduous, autumn_hue)
                    - unseasoned_forest_color
            );
        surface_bake_factors.body_height_m = body_height_m;
        surface_bake_factors.snow_detail_gradient = snow_surface.detail_gradient;
    }
    let land_surface = select_terrain_surface(
        blend_terrain_surface(composed_surface, snow_surface, snow_amount),
        snow_surface,
        snow_amount >= 1.0,
    );
    var water_surface: TerrainSurface;
    if (is_water || EVALUATE_ALL_BRANCHES) && !surface_baking {
        water_surface = visual_water_surface(
            position_m,
            select(composed_surface.color, vec3<f32>(0.0), bed_unseen),
            elevation_m,
            atmosphere,
        );
    }
    return select_terrain_surface(land_surface, water_surface, is_water);
}

// Measured wave-ripple fields break their crests at about 0.037 defects per
// ripple length of crest: the median over Jin et al.'s (2020, Geomorphology
// 363, 107229) 42 laboratory fields of their defects per metre of crestline
// times the field's ripple length, taken as 0.69 of its orbital diameter,
// the median ratio of their equilibrium ripples; their quartiles span
// 0.016-0.062. Compromise: fields grown for hours under steady laboratory
// waves stand for beds under the sea's changing waves.
const SAND_RIPPLE_DEFECTS_PER_LENGTH: f32 = 0.0366;

// The width a of the ripple pattern's kernels, exp(-π r²/a²). Its crests fork
// and end at the zeros of the kernels' sum, 1/(2a²) per unit area as for a
// Gaussian field of its spectrum (Berry and Dennis 2000, Proc. R. Soc. A 456),
// which three kernels per cell reach within 2% by Monte Carlo. Crests λ apart
// carry δ/λ² defects per unit area, so a = λ/√(2δ). Compromise: one width
// serves every depth, so the kernel cells stay fixed across the bed: that of
// the table's ripple length 4 m down, which beds from 1 to 64 m deep keep
// within 10%, so their defects run up to 20% denser than measured there, and
// 28% in the shallowest metre.
const SAND_RIPPLE_KERNEL_WIDTH_M: f32 = SAND_RIPPLES[32].x
    / sqrt(2.0 * SAND_RIPPLE_DEFECTS_PER_LENGTH);
// Cells as wide as the radius where kernels fall to 5% of their peak, Lagae
// et al.'s (2009, ACM Trans. Graph. 28) cut, so the 3 × 3 cells around a
// point hold every kernel within it and leave out only kernels weighing less.
const SAND_RIPPLE_CELL_M: f32 = SAND_RIPPLE_KERNEL_WIDTH_M * sqrt(log(20.0) / PI);

// The distance over which the broad bed's depth contours keep their
// direction: λ/2π, over which the island noise's leading octave advances one
// radian, turning its contours. Waves turn toward the contours only across
// the depth the bed's slope gains over it, which fades their turning out on
// level beds. Compromise: real waves turn along their whole path from deep
// water.
const SAND_RIPPLE_CONTOUR_RADIUS_M: f32 = TERRAIN_BROAD_NOISE_WAVELENGTHS_M[TERRAIN_ISLAND_NOISE]
    / TAU;

// The phase of the ripples at `position_m`, of crests across `direction`
// `wavelength_m` apart: phasor noise (Tricard et al. 2019, ACM Trans. Graph.
// 38), the argument of a sum of Gabor kernels of that frequency, so the
// ripples keep their height while their crests fork and end where the
// kernels disagree. Whole cells, no narrower than `SAND_RIPPLE_CELL_M`,
// divide the world's longitude lap, so the pattern wraps with it.
fn sand_ripple_phase(position_m: vec2<f32>, direction: vec2<f32>, wavelength_m: f32) -> f32 {
    let lap_cells = max(1, i32(floor(scene.world_size_m.x / SAND_RIPPLE_CELL_M)));
    let cell_m = vec2<f32>(scene.world_size_m.x / f32(lap_cells), SAND_RIPPLE_CELL_M);
    let base = vec2<i32>(floor(position_m / cell_m));
    let key = noise_key(SAND_RIPPLE_NOISE_FIELD, 1u);
    var sum = vec2<f32>(0.0);
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let cell = base + vec2<i32>(dx, dy);
            var hash = hash32(
                key
                    ^ (u32(positive_mod(cell.x, lap_cells)) * LATTICE_KEY_MULTIPLIERS[0])
                    ^ (u32(cell.y) * LATTICE_KEY_MULTIPLIERS[1]),
            );
            for (var kernel = 0u; kernel < 3u; kernel++) {
                hash = hash32(hash);
                let center_m = (vec2<f32>(cell) + vec2<f32>(
                    f32(hash & 0xffffu),
                    f32(hash >> 16u),
                ) / 65536.0) * cell_m;
                hash = hash32(hash);
                let offset_m = position_m - center_m;
                let weight = exp(
                    -PI * dot(offset_m, offset_m)
                        / (SAND_RIPPLE_KERNEL_WIDTH_M * SAND_RIPPLE_KERNEL_WIDTH_M),
                );
                let phase = TAU * (dot(direction, offset_m) / wavelength_m + f32(hash) / 4294967296.0);
                sum += weight * vec2<f32>(cos(phase), sin(phase));
            }
        }
    }
    return atan2(sum.y, sum.x);
}

// The direction waves cross a bed `depth_m` deep whose broad bed slopes by
// `broad_gradient`, under seas of deep-water peak wavelength
// `wave_length_m`: a seeded storm direction turned toward the depth
// contours by Snell's law, the sine of its angle to their normal in
// proportion to the waves' speed, tanh kh, from the depth the slope gains
// over `SAND_RIPPLE_CONTOUR_RADIUS_M`, with kh by Eckart's approximation.
// Where the storm runs down the slope, the waves turn onshore by the angle
// Snell's law turns waves running along the contours, in proportion to the
// share of their heading along them, so the crests turn continuously as the
// contours turn through the storm direction, and level beds, which turn no
// waves, keep the storm direction on either side. Compromises: one seeded
// storm direction stands for every sea's at that depth; and the turn down
// the slope interpolates, where real waves wrap around the land into its lee.
fn sand_ripple_wave_direction(depth_m: f32, broad_gradient: vec2<f32>, wave_length_m: f32) -> vec2<f32> {
    let angle = TAU * f32(noise_key(SAND_RIPPLE_NOISE_FIELD, 0u)) / 4294967296.0;
    let storm = vec2<f32>(cos(angle), sin(angle));
    let slope = length(broad_gradient);
    let normal = select(vec2<f32>(1.0, 0.0), broad_gradient / slope, slope > 0.0);
    let contour = vec2<f32>(-normal.y, normal.x);
    let deep_wavenumber = TAU / wave_length_m;
    let here = deep_wavenumber * depth_m;
    let entry = deep_wavenumber * (depth_m + slope * SAND_RIPPLE_CONTOUR_RADIUS_M);
    let speed_ratio = min(tanh(here / sqrt(tanh(here))) / tanh(entry / sqrt(tanh(entry))), 1.0);
    let along = dot(storm, contour);
    let across = dot(storm, normal);
    // Angles from the contours' normal.
    let refracted = select(
        atan2(along, across) + (asin(speed_ratio) - 0.5 * PI) * along,
        asin(clamp(speed_ratio * along, -1.0, 1.0)),
        across >= 0.0,
    );
    return cos(refracted) * normal + sin(refracted) * contour;
}

// The slope wave ripples give a bed: the part a lattice of `spacing_m`
// resolves, and the root-mean-square slope of the part too fine for it.
struct SandRipples {
    gradient: vec2<f32>,
    unresolved_slope: f32,
};

// The wave ripples on `sand_cover` of a bed at `elevation_m` whose broad bed
// slopes by `broad_gradient`, as `sand_ripples` sizes them, on a lattice of
// `spacing_m`: crests across the waves of `sand_ripple_wave_direction`, with
// ripples of length λ and height η sloping by up to πη/λ. A lattice
// reconstructs a grating of f cycles per texel bilinearly at sinc²(f) and
// aliases it to 1 - f at sinc²(1 - f), so the ripples fade in over the
// octave above the Nyquist limit, from λ = 2Δ, where the alias matches the
// grating, to 4Δ, where it falls to a ninth of it; the rest of their slope
// stays unresolved. Compromises: the profile is sinusoidal, where real
// ripples have sharper crests; the ripples scale with the share of time a
// sinusoidal tide of the reference range covers the bed, where real flats
// keep ripples through exposure and swash planes them near the waterline.
fn sand_ripple_relief(
    position_m: vec2<f32>,
    elevation_m: f32,
    broad_gradient: vec2<f32>,
    sand_cover: f32,
    spacing_m: f32,
) -> SandRipples {
    let covered = acos(clamp(elevation_m / (0.5 * tide_reference_range_m()), -1.0, 1.0)) / PI;
    let depth_m = max(-elevation_m, 0.25);
    let ripples = sand_ripples(depth_m);
    let slope = sand_cover * covered * PI * ripples.y / ripples.x;
    let resolved = smoothstep(2.0 * spacing_m, 4.0 * spacing_m, ripples.x);
    var relief = SandRipples(vec2<f32>(0.0), slope * sqrt(0.5 * (1.0 - resolved * resolved)));
    if (slope > 0.0 && resolved > 0.0) || EVALUATE_ALL_BRANCHES {
        let direction = sand_ripple_wave_direction(depth_m, broad_gradient, ripples.z);
        let phase = sand_ripple_phase(position_m, direction, ripples.x);
        relief.gradient = resolved * slope * cos(phase) * direction;
    }
    return relief;
}
