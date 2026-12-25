struct OceanForcingSample {
    water_depth_m: f32,
    // The wind that raises the sea, slower than the surface wind.
    sea_wind_m_s: vec2<f32>,
    sea: WindSea,
    // The share of its energy the background swell keeps.
    swell_share: f32,
}

fn ocean_forcing_from_surface(
    position_m: vec2<f32>,
    terrain_elevation_m: f32,
    atmosphere: SurfaceAtmosphereSample,
    surface_tide: SurfaceTideSample,
) -> OceanForcingSample {
    let tide_height_m = ocean_tide_height_sample(atmosphere, surface_tide).value;
    let drivers = sea_drivers(position_m);
    return OceanForcingSample(
        max(tide_height_m - terrain_elevation_m, 0.0),
        drivers.wind_m_s,
        driven_wind_sea(drivers),
        drivers.swell_share,
    );
}

// The fully developed sea of a surface wind, as `wind_sea` in
// crates/game/src/ocean.rs gives it: its peak wavenumber, its variance, and
// Mitsuyasu's spreading parameter at its peak.
struct WindSea {
    peak_wavenumber_per_m: f32,
    variance_m2: f32,
    peak_spread: f32,
};

fn wind_sea(surface_speed_m_s: f32) -> WindSea {
    if surface_speed_m_s <= 0.0 {
        return WindSea(1.0e30, 0.0, 0.0);
    }
    let constant = log(
        10.0 * 9.81 / (0.011 * 0.41 * 0.41 * surface_speed_m_s * surface_speed_m_s),
    );
    var log_height = 10.0;
    for (var iteration = 0u; iteration < 4u; iteration++) {
        log_height = constant + 2.0 * log(log_height);
    }
    let speed_m_s = surface_speed_m_s * (1.0 + log(1.95) / log_height);
    let peak_frequency = 0.877 * 9.81 / speed_m_s;
    return WindSea(
        peak_frequency * peak_frequency / 9.81,
        0.0081 * 9.81 * 9.81 / (5.0 * pow(peak_frequency, 4.0)),
        11.5 * pow(surface_speed_m_s * peak_frequency / 9.81, -2.5),
    );
}

// The shares `OpenWaterMap` in crates/game/src/open_water.rs stores, by column,
// row and sector of travel: the wind sea's, then the swell's. The last layer
// holds the sectors' means.
@group(0) @binding(33)
var open_water_map: texture_2d_array<u32>;

// One layer of the map between its cells, of 65535.
fn open_water_layer(position_m: vec2<f32>, layer: i32) -> vec2<f32> {
    let cells = vec2<i32>(textureDimensions(open_water_map));
    let world = position_m * scene.inverse_world_size_m;
    let column = fract(world.x) * f32(cells.x) - 0.5;
    let row = clamp((world.y + 0.5) * f32(cells.y) - 0.5, 0.0, f32(cells.y - 1));
    let lower = vec2<i32>(i32(floor(column)), min(i32(row), cells.y - 2));
    let weight = vec2<f32>(column - floor(column), row - f32(lower.y));
    let left = (lower.x + cells.x) % cells.x;
    let right = (lower.x + 1) % cells.x;
    return mix(
        mix(
            vec2<f32>(textureLoad(open_water_map, vec2<i32>(left, lower.y), layer, 0).xy),
            vec2<f32>(textureLoad(open_water_map, vec2<i32>(right, lower.y), layer, 0).xy),
            weight.x,
        ),
        mix(
            vec2<f32>(textureLoad(open_water_map, vec2<i32>(left, lower.y + 1), layer, 0).xy),
            vec2<f32>(textureLoad(open_water_map, vec2<i32>(right, lower.y + 1), layer, 0).xy),
            weight.x,
        ),
        weight.y,
    );
}

// The open water that `WindSea::after_open_water` in crates/game/src/ocean.rs
// lets a sea grow over, from the share `OpenWaterMap` stores, on the distances
// `TRUE_DISTANCE_M` in crates/game/src/open_water.rs stretches.
const WIND_SEA_DISTANCE_SCALE_M: f32 = 16000.0;
const TRUE_DISTANCE_M: f32 = 400.0;

fn open_water_m(share: f32) -> f32 {
    let distance_m = -WIND_SEA_DISTANCE_SCALE_M * log(1.0 - share);
    return distance_m * (1.0 + distance_m / TRUE_DISTANCE_M);
}

// The wind sea of `drivers`, grown over their open water as
// `WindSea::after_open_water` in crates/game/src/ocean.rs grows it.
fn driven_wind_sea(drivers: SeaDrivers) -> WindSea {
    let speed_m_s = length(drivers.wind_m_s);
    let sea = wind_sea(speed_m_s);
    // A metre at least keeps the powers finite, where no waves stand anyway.
    let fetch = 9.81 * max(open_water_m(drivers.open_water_share), 1.0)
        / max(speed_m_s * speed_m_s, 1.0e-6);
    let energy = pow(tanh(min(3.13e-3 * pow(fetch, 0.57), 10.0)), 1.74);
    let frequency = pow(tanh(min(5.215e-4 * pow(fetch, 0.73), 10.0)), -0.37);
    return WindSea(
        frequency * frequency * sea.peak_wavenumber_per_m,
        energy * sea.variance_m2,
        sea.peak_spread,
    );
}

// The wind sea's significant wave height over water `depth_m` deep.
fn wind_sea_height_m(sea: WindSea, depth_m: f32) -> f32 {
    return depth_limited_height_m(4.0 * sqrt(sea.variance_m2), depth_m);
}

// A sea of unrestricted significant height `height_m` over water `depth_m`
// deep, as `depth_scale` in crates/game/src/ocean.rs limits it: saturating
// toward McCowan's (1894) breaker limit, 0.78 of the depth, as γd tanh(H/γd).
// The tanh is written with exp(-2x), which stays finite as the depth vanishes.
fn depth_limited_height_m(height_m: f32, depth_m: f32) -> f32 {
    let limit_m = 0.78 * depth_m;
    let decay = exp(-2.0 * height_m / max(limit_m, 1e-6));
    return limit_m * (1.0 - decay) / (1.0 + decay);
}

// The open sea's background swell, as `background_swell` in
// crates/game/src/ocean.rs gives it: its variance, peak wavenumber, and the direction it travels
// toward, anticlockwise from east.
struct BackgroundSwell {
    variance_m2: f32,
    peak_wavenumber_per_m: f32,
    direction_rad: f32,
};

// `scene.ocean_swell_clock` holds the clock's part: the northern annual
// cycle and the slow signals of steepness, period and direction; and
// `scene.ocean_swell_knots` the climate's knots, interpolated as
// `latitude_curve_value` interpolates, from uniforms rather than constant
// arrays, which the shader would copy for every lookup.
fn background_swell(position_m: vec2<f32>) -> BackgroundSwell {
    let clock = scene.ocean_swell_clock;
    let latitude = surface_latitude_degrees_at(position_m);
    let knot_position = clamp(abs(latitude) / 10.0, 0.0, 9.0);
    let lower = min(u32(floor(knot_position)), 8u);
    let fraction = knot_position - f32(lower);
    let amount = fraction * fraction * (3.0 - 2.0 * fraction);
    // Height, its annual amplitude, period and its annual amplitude; then
    // direction, the log spreads of steepness and period, and direction's
    // spread; then the correlation of log steepness with log period.
    let first = mix(
        scene.ocean_swell_knots[3u * lower],
        scene.ocean_swell_knots[3u * lower + 3u],
        amount,
    );
    let second = mix(
        scene.ocean_swell_knots[3u * lower + 1u],
        scene.ocean_swell_knots[3u * lower + 4u],
        amount,
    );
    let correlation = mix(
        scene.ocean_swell_knots[3u * lower + 2u].x,
        scene.ocean_swell_knots[3u * lower + 5u].x,
        amount,
    );
    let hemisphere = select(-1.0, 1.0, latitude >= 0.0);
    let season = hemisphere * clock.x;
    let period_coefficient = 2.0 * second.z + correlation * second.y;
    let steepness_coefficient = second.y * sqrt(1.0 - correlation * correlation);
    let variance = period_coefficient * period_coefficient
        + steepness_coefficient * steepness_coefficient;
    let height_m = first.x * sqrt(1.0 + first.y * season)
        * exp(period_coefficient * clock.z + steepness_coefficient * clock.y - variance);
    let period_s = (first.z + first.w * season)
        * exp(second.z * clock.z - 0.5 * second.z * second.z);
    let equatorward = -hemisphere * sign(surface_latitude_gradient_rad_per_m_at(position_m));
    let local = radians(second.x);
    let peak_frequency = TAU / period_s;
    return BackgroundSwell(
        height_m * height_m / 16.0,
        peak_frequency * peak_frequency / 9.81,
        atan2(equatorward * sin(local), cos(local)) + radians(second.w) * clock.w,
    );
}

// The background swell that open water of `swell_share` leaves at a point.
fn sheltered_swell(position_m: vec2<f32>, swell_share: f32) -> BackgroundSwell {
    var swell = background_swell(position_m);
    swell.variance_m2 *= swell_share;
    return swell;
}

// The swell climate's mean at `latitude_degrees`: the knots' height and
// period, interpolated as `background_swell` interpolates them, which the
// seasons and slow signals there keep as the swell's root-mean-square height
// and mean period over a year.
fn background_swell_climate(latitude_degrees: f32) -> BackgroundSwell {
    let knot_position = clamp(abs(latitude_degrees) / 10.0, 0.0, 9.0);
    let lower = min(u32(floor(knot_position)), 8u);
    let fraction = knot_position - f32(lower);
    // Height, then period.
    let knot = mix(
        scene.ocean_swell_knots[3u * lower].xz,
        scene.ocean_swell_knots[3u * lower + 3u].xz,
        fraction * fraction * (3.0 - 2.0 * fraction),
    );
    let peak_frequency = TAU / knot.y;
    return BackgroundSwell(knot.x * knot.x / 16.0, peak_frequency * peak_frequency / 9.81, 0.0);
}

// The resolved wave modes at a position, with the forcing that sets them.
struct WaterWaveSample {
    significant_height_m: f32,
    // The surface's height above still water, then the slope the pixel
    // resolves, then the mean squares of that slope along x and y and their
    // covariance over the modes' phases.
    displacement_m: f32,
    gradient: vec2<f32>,
    slope_covariance: vec3<f32>,
    surface_wind_m_s: vec2<f32>,
};

// The forcing of the waves the scene last sampled, which the sediment they
// stir at the same point reuses rather than evaluating the winds again.
var<private> sampled_wave_forcing: OceanForcingSample;
// The height above still water of the waves the scene last sampled, which
// the drawn surface stands at.
var<private> sampled_wave_height_m: f32 = 0.0;
// The mean squares along x and y and the covariance of all the slopes, resolved
// and unresolved, of the water the scene last sampled, by which its waves
// shadow and mask its glint.
var<private> sampled_water_slope_covariance: vec3<f32> = vec3<f32>(0.0);
// The slope variance of a short-wave octave in the water the scene last
// sampled, then the slope of its waves that stand in for shorter ones in its
// glint, each layer weighted by how far it does.
var<private> sampled_octave_slope_variance: f32 = 0.0;
var<private> sampled_stand_in_gradient: vec2<f32> = vec2<f32>(0.0);

// Sums over wave modes: the surface's height above still water and its
// quadrature, their gradients, the mean squares along x and y and the
// covariance of the slope, then the surface water's horizontal excursion in
// deep water, which linear theory gives each mode as its gradient over its
// wavenumber.
struct WaveSums {
    displacement_m: f32,
    quadrature_m: f32,
    gradient: vec2<f32>,
    quadrature_gradient: vec2<f32>,
    slope_covariance: vec3<f32>,
    excursion_m: vec2<f32>,
};

// The first table band the wind sea's gameplay window reaches.
fn wind_sea_first_band(sea: WindSea) -> i32 {
    let window_start = WAVE_GAMEPLAY_WINDOW.x * sea.peak_wavenumber_per_m;
    return i32(floor(WAVE_BANDS_PER_OCTAVE * log2(window_start / WAVE_LOWEST_WAVENUMBER_PER_M)));
}

// A table band's wavenumber edges, the part of them within the wind sea's
// gameplay window, absolute and as multiples of the sea's peak wavenumber,
// and the spectrum's variance there, none outside the window.
struct WindSeaBand {
    edges: vec2<f32>,
    window_edges: vec2<f32>,
    ratio: vec2<f32>,
    in_window: bool,
    variance_m2: f32,
};

fn wind_sea_band(sea: WindSea, band: i32) -> WindSeaBand {
    let window = WAVE_GAMEPLAY_WINDOW * sea.peak_wavenumber_per_m;
    let edges = WAVE_LOWEST_WAVENUMBER_PER_M
        * exp2((f32(band) + vec2<f32>(0.0, 1.0)) / WAVE_BANDS_PER_OCTAVE);
    let lower = max(edges.x, window.x);
    let upper = min(edges.y, window.y);
    let in_window = band >= 0 && band < WAVE_BAND_COUNT && upper > lower;
    let ratio = vec2<f32>(lower, upper) / sea.peak_wavenumber_per_m;
    let variance_m2 = select(
        0.0,
        sea.variance_m2 * (exp(-1.25 / (ratio.y * ratio.y)) - exp(-1.25 / (ratio.x * ratio.x))),
        in_window,
    );
    return WindSeaBand(edges, vec2<f32>(lower, upper), ratio, in_window, variance_m2);
}

// The wind sea's band `band`, spanning `ratio` times the sea's peak
// wavenumber within the gameplay window and holding `variance` before the
// depth limit scales its heights by `depth_scale`, at `relative_m` from the
// camera: its visited modes, each filtered by the pixel's footprint.
fn wind_sea_band_sums(
    band: i32,
    ratio: vec2<f32>,
    variance: f32,
    depth_scale: f32,
    sea: WindSea,
    wind_angle: f32,
    relative_m: vec2<f32>,
    footprint_m: f32,
) -> WaveSums {
    let spacing = TAU / f32(WAVE_DIRECTIONS);
    let window_width = 0.5 * f32(WAVE_VISITED_DIRECTIONS) * spacing;
    let table_band = u32(clamp(band, 0, WAVE_BAND_COUNT - 1));
    let frequency_ratio = sqrt(sqrt(ratio.x * ratio.y));
    let spread = sea.peak_spread
        * pow(frequency_ratio, select(-2.5, 5.0, frequency_ratio < 1.0));
    let rotation = scene.ocean_wave_band_rotations[table_band / 4u][table_band % 4u];
    let direction_position = (wind_angle - rotation) / spacing;
    let nearest = floor(direction_position);
    let offset = direction_position - nearest;
    var sums = WaveSums(0.0, 0.0, vec2<f32>(0.0), vec2<f32>(0.0), vec3<f32>(0.0), vec2<f32>(0.0));
    var band_weight = 0.0;
    for (var direction = 0u; direction < WAVE_VISITED_DIRECTIONS; direction++) {
        let step = f32(direction) + 1.0 - 0.5 * f32(WAVE_VISITED_DIRECTIONS);
        let angle = (step - offset) * spacing;
        let root_weight = pow(cos(0.5 * angle), spread)
            * cos(PI * max(abs(angle) / window_width - 0.5, 0.0));
        let table_direction = u32(i32(nearest) + i32(step)) & (WAVE_DIRECTIONS - 1u);
        let mode = scene.ocean_wave_table[table_band * WAVE_DIRECTIONS + table_direction];
        let filtered = mode.z * footprint_m;
        let amplitude = root_weight * exp(-0.5 * filtered * filtered);
        let phase = dot(mode.xy, relative_m) + mode.w;
        let sine = sin(phase);
        let cosine = cos(phase);
        sums.displacement_m += amplitude * cosine;
        sums.quadrature_m += amplitude * sine;
        sums.gradient -= amplitude * sine * mode.xy;
        sums.excursion_m -= amplitude * sine / mode.z * mode.xy;
        sums.quadrature_gradient += amplitude * cosine * mode.xy;
        sums.slope_covariance += amplitude * amplitude
            * vec3<f32>(mode.xy * mode.xy, mode.x * mode.y);
        band_weight += root_weight * root_weight;
    }
    let squared_scale = 2.0 * variance / max(band_weight, 1.0e-20);
    let scale = sqrt(squared_scale) * depth_scale;
    return WaveSums(
        scale * sums.displacement_m,
        scale * sums.quadrature_m,
        scale * sums.gradient,
        scale * sums.quadrature_gradient,
        0.5 * squared_scale * depth_scale * depth_scale * sums.slope_covariance,
        scale * sums.excursion_m,
    );
}

// The drawn surface: the wind sea's waves, as `ocean_wave_state` in
// crates/game/src/ocean.rs gives them without swell, each mode filtered by
// the pixel's footprint, exp(-(k fp)² / 2), and a band skipped once its
// longest mode falls under about two pixels, k fp ≥ 3, where the filter
// leaves 1%. Compromise: the mean squared slope leaves out Tayfun's
// steepening of crests, 1-2% of the modes' slope variance.
fn physical_water_wave_sample_from_surface(
    position_m: vec2<f32>,
    terrain_elevation_m: f32,
    atmosphere: SurfaceAtmosphereSample,
    tide: SurfaceTideSample,
) -> WaterWaveSample {
    var sample = WaterWaveSample(0.0, 0.0, vec2<f32>(0.0), vec3<f32>(0.0), vec2<f32>(0.0));
    sampled_wave_height_m = 0.0;
    let forcing = ocean_forcing_from_surface(
        position_m,
        terrain_elevation_m,
        atmosphere,
        tide,
    );
    sampled_wave_forcing = forcing;
    // The local wind sets the slope statistics of waves too fine to show.
    sample.surface_wind_m_s = resolved_surface_wind_m_s_from_pressure(
        position_m,
        atmosphere.pressure,
    );
    if material_feature_visibility().y <= 0.0 {
        return sample;
    }
    let significant_height_m = wind_sea_height_m(forcing.sea, forcing.water_depth_m);
    sample.significant_height_m = significant_height_m;
    if significant_height_m <= 0.0 && !EVALUATE_ALL_BRANCHES {
        return sample;
    }
    if material_feature_visibility().z <= 0.0 {
        return sample;
    }

    let sea_wind = forcing.sea_wind_m_s;
    let sea = forcing.sea;
    let depth_scale = significant_height_m / max(4.0 * sqrt(sea.variance_m2), 1.0e-6);
    let relative_m = camera_relative_position_m(position_m);
    let footprint_m = visual_pixel_footprint_m;

    // The bands the wave grid holds come from it, scaled by the depth limit,
    // which scales every band alike. The sums start from them because the
    // forced pipelines have no registers to hold them beside the loop. Forced
    // pipelines read the grid and sum its bands per pixel too, as play does in
    // one view or another.
    let grid_bands = wave_grid_bands();
    var grid = WaveSums(0.0, 0.0, vec2<f32>(0.0), vec2<f32>(0.0), vec3<f32>(0.0), vec2<f32>(0.0));
    if grid_bands > 0 || EVALUATE_ALL_BRANCHES {
        let taps = wave_grid_sums(relative_m);
        if grid_bands > 0 {
            grid = taps;
        }
    }
    var displacement_m = depth_scale * grid.displacement_m;
    var quadrature_m = depth_scale * grid.quadrature_m;
    var gradient = depth_scale * grid.gradient;
    var quadrature_gradient = depth_scale * grid.quadrature_gradient;
    sample.slope_covariance = depth_scale * depth_scale * grid.slope_covariance;
    // Tayfun's mean wavenumber weights each band's centre by its variance
    // over the whole window, so it holds as the footprint drops bands.
    var weighted_wavenumber = 0.0;
    var window_variance = 0.0;
    let wind_angle = atan2(sea_wind.y, sea_wind.x);
    let first_band = wind_sea_first_band(sea);
    for (var visited = 0u; visited < WAVE_VISITED_BANDS; visited++) {
        let band = first_band + i32(visited);
        let window_band = wind_sea_band(sea, band);
        weighted_wavenumber += window_band.variance_m2
            * sqrt(window_band.window_edges.x * window_band.window_edges.y);
        window_variance += window_band.variance_m2;
        let skipped = !window_band.in_window || window_band.edges.x * footprint_m >= 3.0
            || band < grid_bands;
        if skipped && !EVALUATE_ALL_BRANCHES {
            continue;
        }
        let band_sums = wind_sea_band_sums(
            band,
            window_band.ratio,
            select(window_band.variance_m2, 0.0, skipped),
            depth_scale,
            sea,
            wind_angle,
            relative_m,
            footprint_m,
        );
        displacement_m += band_sums.displacement_m;
        quadrature_m += band_sums.quadrature_m;
        gradient += band_sums.gradient;
        quadrature_gradient += band_sums.quadrature_gradient;
        sample.slope_covariance += band_sums.slope_covariance;
    }
    let mean_wavenumber = weighted_wavenumber / max(window_variance, 1.0e-20);
    let linear_m = displacement_m;
    displacement_m += 0.5 * mean_wavenumber
        * (linear_m * linear_m - quadrature_m * quadrature_m);
    gradient += mean_wavenumber * (linear_m * gradient - quadrature_m * quadrature_gradient);

    sample.displacement_m = displacement_m;
    sample.gradient = gradient;
    sampled_wave_height_m = displacement_m;
    return sample;
}

fn physical_water_wave_sample(position_m: vec2<f32>) -> WaterWaveSample {
    let terrain = procedural_terrain_sample(position_m);
    return physical_water_wave_sample_from_surface(
        position_m,
        terrain.elevation_m,
        surface_atmosphere_sample_at(position_m),
        surface_tide_sample_at(position_m),
    );
}

// Cox and Munk's (1954, J. Opt. Soc. Am. 44) mean squared slopes of a clean
// sea surface along and across the wind. Their fit puts its 0.003 intercept
// across the wind; it is shared equally here, within the fit's scatter, so the
// slopes lose their wind axis as the wind that sets it calms. Compromise: they
// took the wind at 12.5 m, for which the resolved surface wind stands in.
fn cox_munk_slope_variance(wind_speed_m_s: f32) -> vec2<f32> {
    return vec2<f32>(0.0015 + 3.16e-3 * wind_speed_m_s, 0.0015 + 1.92e-3 * wind_speed_m_s);
}

// The mean squared slope that the ring waves of rain falling at
// `rain_rate_mm_h` add to the sea's: Bliven's (2003, Oceans 2003 MTS/IEEE,
// 521-523) ring-wave height variance in natural rain on a freshwater tank,
// 0.0002 R^1.051 cm² at R mm/h (1-50 mm/h, R² = 0.77), times the mean squared
// wavenumber of his normalized ring-wave spectra, digitized over the 2.6-16 Hz
// they span and taken to wavenumbers by fresh water's capillary-gravity
// dispersion. Ring waves are 2-10 cm long, too short for the game's views to
// resolve, so they stay unresolved.
// Compromises: one shower on one tank, beyond 50 mm/h by extrapolation;
// the spectra end at 16 Hz, where their power-law continuation to 32 Hz
// would add 39% more slope; and rain's damping of short wind waves is left
// out, as laboratory measurements at high rates disagree on how it grows with
// the rate and field evidence is thin.
const RING_WAVE_HEIGHT_VARIANCE_M2: f32 = 2.0e-8;
const RING_WAVE_MEAN_SQUARED_WAVENUMBER_PER_M2: f32 = 3.1e4;

fn rain_ring_wave_slope_variance(rain_rate_mm_h: f32) -> f32 {
    return RING_WAVE_HEIGHT_VARIANCE_M2 * RING_WAVE_MEAN_SQUARED_WAVENUMBER_PER_M2
        * pow(rain_rate_mm_h, 1.051);
}

// The shortest gravity wave, at the gravity-capillary minimum of phase speed.
const GRAVITY_CAPILLARY_WAVELENGTH_M: f32 = 0.017;

// The short-wave tiles' slope a pixel resolves and the mean squares along x
// and y and the covariance of that slope, then the mean squared slope of
// the waves the footprint filters away, which nothing resolves.
struct DecorativeWaterSample {
    gradient: vec2<f32>,
    slope_covariance: vec3<f32>,
    short_wave_slope_variance: f32,
};

// The height above still water that 2% of waves of significant height
// `height_m` and deep-water peak wavelength `wavelength_m` run up a shore of
// `slope`: Stockdon et al.'s (2006, Coastal Eng. 53) general fit, setup and
// swash together, 1.1 (0.35 β √(H₀L₀) + √(H₀L₀ (0.563 β² + 0.004)) / 2), of
// 0.38 m root-mean-square error. Compromise: it stands for dissipative
// shores too, of Iribarren number β / √(H₀/L₀) below 0.3, where their own
// fit, 0.043 √(H₀L₀), runs from 24% higher on the flattest shores to 22%
// lower at that number for the wind sea's steepness, H₀/L₀ = 1/52, and
// would step against the general one wherever a shore's slope crosses it.
fn wave_run_up_m(height_m: f32, wavelength_m: f32, slope: f32) -> f32 {
    let scale_m2 = height_m * wavelength_m;
    return 1.1 * (
        0.35 * slope * sqrt(scale_m2)
            + 0.5 * sqrt(scale_m2 * (0.563 * slope * slope + 0.004))
    );
}

// The decorative octaves' longest wavelength.
const DECORATIVE_WATER_WAVELENGTH_M: f32 = 18.0;

// The wave spectrum's peak wavelength: the wind sea's. Compromise: the peak
// is no shorter than the decorative octaves reach, half an octave above the
// longest, so the octave layout stands in for gravity waves that outlast a
// calm of the local wind, where a real spectrum falls off above its peak.
fn wave_peak_wavelength_m(sea: WindSea) -> f32 {
    return max(
        TAU / sea.peak_wavenumber_per_m,
        1.4142135 * DECORATIVE_WATER_WAVELENGTH_M,
    );
}

// The significant height over water `depth_m` deep of the wind sea and the
// swell together. Compromise: their variances add, so where the two share
// components, which the wave modes count once, this counts them twice; with
// both from one direction at one period, Hs comes out up to √2 too high.
fn combined_sea_height_m(sea: WindSea, swell: BackgroundSwell, depth_m: f32) -> f32 {
    return depth_limited_height_m(4.0 * sqrt(sea.variance_m2 + swell.variance_m2), depth_m);
}

// The peak wavelength of the wind sea and the swell together: each one's
// weighted by its variance, so it moves continuously from one to the other.
// Compromise: as for the wind sea's, it is no shorter than the decorative
// octaves reach.
fn combined_peak_wavelength_m(sea: WindSea, swell: BackgroundSwell) -> f32 {
    let variance = sea.variance_m2 + swell.variance_m2;
    return max(
        (sea.variance_m2 * TAU / sea.peak_wavenumber_per_m
            + swell.variance_m2 * TAU / swell.peak_wavenumber_per_m)
            / max(variance, 1.0e-20),
        1.4142135 * DECORATIVE_WATER_WAVELENGTH_M,
    );
}

// The period of waves of `wavelength_m` in deep water, √(2πλ/g).
fn wave_period_s(wavelength_m: f32) -> f32 {
    return sqrt(TAU * wavelength_m / 9.81);
}

// The peak orbital speed at a bed `depth_m` down under waves of significant
// height `height_m` and deep-water peak wavelength `wavelength_m`: linear
// wave theory's π H / (T sinh kh), with kh from the peak's deep-water k₀h by
// Eckart's (1952) explicit approximation of the dispersion relation,
// k₀h / √tanh(k₀h), within 5%.
fn wave_orbital_speed_at_bed_m_s(height_m: f32, wavelength_m: f32, depth_m: f32) -> f32 {
    let deep_water_depth = TAU * max(depth_m, 0.01) / wavelength_m;
    let wavenumber_depth = deep_water_depth / sqrt(tanh(deep_water_depth));
    return PI * height_m / (wave_period_s(wavelength_m) * sinh(wavenumber_depth));
}

// The orbital speed at the bed that moves quartz sand of 0.25 mm under waves
// of `period_s`: Komar and Miller's (1973) threshold for grains below 0.5 mm,
// [0.118 g (s - 1)]^(2/3) D^(1/3) T^(1/3) with s = 2.65, as Soulsby (1997)
// gives it; 0.176 m/s at 6 s.
fn sand_threshold_orbital_speed_m_s(period_s: f32) -> f32 {
    return 0.096977 * pow(period_s, 1.0 / 3.0);
}

// The orbital speed at the bed that lifts fine sediment: under a wave
// friction factor of 0.02 it exerts the 0.06-0.1 Pa critical stress of
// fine-sediment resuspension models (Chung et al. 2009, Water Resour. Res. 45;
// Green and Coco 2014, Rev. Geophys. 52).
const FINE_SEDIMENT_THRESHOLD_ORBITAL_SPEED_M_S: f32 = 0.1;
// The wave friction factor that turns the orbital speed at the bed into its
// stress there, as that threshold takes it.
const WAVE_FRICTION_FACTOR: f32 = 0.02;
const SEAWATER_DENSITY_KG_M3: f32 = 1025.0;

// The wind climate's shape k and scale c: a Weibull distribution of the
// resolved surface wind, fitted to the game's wind sampled over places and
// seasons, so a wind U is exceeded exp(-(U/c)^k) of the time.
const WIND_CLIMATE_WEIBULL = vec2<f32>(1.7, 9.0);

// The wind climate's mean sea: the wind sea of its root-mean-square wind,
// c √Γ(1 + 2/k), with Γ(1 + 2/k) = 1.0880 for its k, since a fully developed
// sea's height and peak wavelength both grow as the wind's square. Its test,
// `the_mean_sea_holds_the_wind_climates_mean_height`, checks its height
// against the climate's. Compromises as the mobility table's.
fn wave_climate_mean_sea() -> WindSea {
    return wind_sea(WIND_CLIMATE_WEIBULL.y * sqrt(1.0880));
}

// The share of time the waves at a bed `depth_m` below mean sea level move
// sand, then fine sediment: the share of the wind climate's winds whose wind
// sea moves each past its threshold orbital speed, at depths 2^(i/8 - 2) m,
// from 0.25 to 256 m. Compromises: the open sea's climate stands for every
// place, so beds in lees and bays look as stirred as open ones; swell is left
// out, as if beds were sheltered from it; and the tide does not change the
// depth. Its test, `the_seabed_mobility_table_follows_the_wave_climate`, prints
// it afresh from the functions above.
const SEABED_MOBILITY = array<vec2<f32>, 81>(
    vec2<f32>(0.95532, 0.96875), vec2<f32>(0.95361, 0.96777), vec2<f32>(0.95190, 0.96655),
    vec2<f32>(0.95019, 0.96509), vec2<f32>(0.94824, 0.96387), vec2<f32>(0.94629, 0.96240),
    vec2<f32>(0.94434, 0.96118), vec2<f32>(0.94214, 0.95947), vec2<f32>(0.93994, 0.95801),
    vec2<f32>(0.93774, 0.95630), vec2<f32>(0.93530, 0.95483), vec2<f32>(0.93286, 0.95288),
    vec2<f32>(0.93017, 0.95117), vec2<f32>(0.92749, 0.94922), vec2<f32>(0.92456, 0.94726),
    vec2<f32>(0.92163, 0.94507), vec2<f32>(0.91846, 0.94287), vec2<f32>(0.91528, 0.94043),
    vec2<f32>(0.91186, 0.93799), vec2<f32>(0.90820, 0.93530), vec2<f32>(0.90430, 0.93262),
    vec2<f32>(0.90014, 0.92969), vec2<f32>(0.89575, 0.92651), vec2<f32>(0.89087, 0.92309),
    vec2<f32>(0.88598, 0.91943), vec2<f32>(0.88037, 0.91553), vec2<f32>(0.87451, 0.91113),
    vec2<f32>(0.86792, 0.90649), vec2<f32>(0.86084, 0.90137), vec2<f32>(0.85303, 0.89551),
    vec2<f32>(0.84424, 0.88916), vec2<f32>(0.83447, 0.88208), vec2<f32>(0.82324, 0.87402),
    vec2<f32>(0.81079, 0.86474), vec2<f32>(0.79638, 0.85400), vec2<f32>(0.77978, 0.84155),
    vec2<f32>(0.76049, 0.82715), vec2<f32>(0.73828, 0.81030), vec2<f32>(0.71191, 0.79004),
    vec2<f32>(0.68090, 0.76587), vec2<f32>(0.65869, 0.73706), vec2<f32>(0.64135, 0.70239),
    vec2<f32>(0.62329, 0.66674), vec2<f32>(0.60473, 0.65014), vec2<f32>(0.58569, 0.63305),
    vec2<f32>(0.56591, 0.61547), vec2<f32>(0.54540, 0.59716), vec2<f32>(0.52465, 0.57812),
    vec2<f32>(0.50317, 0.55883), vec2<f32>(0.48145, 0.53881), vec2<f32>(0.45924, 0.51806),
    vec2<f32>(0.43653, 0.49708), vec2<f32>(0.41358, 0.47559), vec2<f32>(0.39063, 0.45386),
    vec2<f32>(0.36744, 0.43165), vec2<f32>(0.34400, 0.40919), vec2<f32>(0.32105, 0.38672),
    vec2<f32>(0.29786, 0.36402), vec2<f32>(0.27515, 0.34107), vec2<f32>(0.25293, 0.31836),
    vec2<f32>(0.23096, 0.29590), vec2<f32>(0.20972, 0.27369), vec2<f32>(0.18946, 0.25171),
    vec2<f32>(0.16968, 0.23047), vec2<f32>(0.15088, 0.20948), vec2<f32>(0.13330, 0.18946),
    vec2<f32>(0.11670, 0.17017), vec2<f32>(0.10108, 0.15161), vec2<f32>(0.08692, 0.13428),
    vec2<f32>(0.07398, 0.11768), vec2<f32>(0.06226, 0.10254), vec2<f32>(0.05176, 0.08838),
    vec2<f32>(0.04248, 0.07544), vec2<f32>(0.03442, 0.06372), vec2<f32>(0.02759, 0.05322),
    vec2<f32>(0.02173, 0.04395), vec2<f32>(0.01685, 0.03565), vec2<f32>(0.01270, 0.02881),
    vec2<f32>(0.00952, 0.02271), vec2<f32>(0.00708, 0.01782), vec2<f32>(0.00513, 0.01367),
);

fn seabed_mobility(depth_m: f32) -> vec2<f32> {
    let index = clamp(8.0 * log2(max(depth_m, 0.25)) + 16.0, 0.0, 80.0);
    let lower = min(u32(index), 79u);
    return mix(SEABED_MOBILITY[lower], SEABED_MOBILITY[lower + 1u], index - f32(lower));
}

// The grain diameter of the quartz sand Komar and Miller's threshold moves.
// Keep synchronized with the 0.25 mm in `sand_threshold_orbital_speed_m_s`'s
// 0.096977.
const SAND_GRAIN_DIAMETER_M: f32 = 0.25e-3;

// The length of wave ripples in sand under orbital motion of amplitude
// `orbital_amplitude_m` at the bed: Soulsby and Whitehouse's (2005)
// equilibrium fit, λ/A = 1 / (1 + 1.87e-3 Δ (1 - exp(-(2e-4 Δ)^1.5))) with
// Δ = A/D, as Soulsby et al. (2012, Cont. Shelf Res. 38) give it.
fn wave_ripple_length_m(orbital_amplitude_m: f32) -> f32 {
    let relative = orbital_amplitude_m / SAND_GRAIN_DIAMETER_M;
    return orbital_amplitude_m
        / (1.0 + 1.87e-3 * relative * (1.0 - exp(-pow(2.0e-4 * relative, 1.5))));
}

// The height per length of wave ripples in sand under orbital speed
// `orbital_speed_m_s` and amplitude `orbital_amplitude_m` at the bed:
// Nielsen's (1981) field fit, 0.342 - 0.34 θ'^(1/4), of the skin Shields
// number θ' = f_w u² / (2 (s - 1) g D) for quartz, s = 2.65, under Swart's
// (1974) friction factor for a roughness of 2.5 D,
// exp(5.213 (2.5 D / A)^0.194 - 5.977). At zero and below, near θ' = 1, the
// waves wash the ripples out to a flat bed.
fn wave_ripple_steepness(orbital_speed_m_s: f32, orbital_amplitude_m: f32) -> f32 {
    let friction = exp(
        5.213 * pow(2.5 * SAND_GRAIN_DIAMETER_M / orbital_amplitude_m, 0.194) - 5.977,
    );
    let shields = 0.5 * friction * orbital_speed_m_s * orbital_speed_m_s
        / (1.65 * 9.81 * SAND_GRAIN_DIAMETER_M);
    return 0.342 - 0.34 * pow(shields, 0.25);
}

// Wave ripples on sand at depths 2^(i/8 - 2) m, as `SEABED_MOBILITY` steps
// them: their length and height, then the deep-water peak wavelength of the
// seas that make them, each the mean over the wind climate's seas that move
// sand without washing its ripples out. A sea that washes them out leaves the
// bed to the next waning sea, and ripples last through calms, so the bed
// keeps those its rippling seas leave. Compromises as the mobility table's.
// Its test, `the_sand_ripple_table_follows_the_wave_climate`, prints it
// afresh from the functions above.
const SAND_RIPPLES = array<vec3<f32>, 81>(
    vec3<f32>(0.23704, 0.01608, 90.9), vec3<f32>(0.23499, 0.01491, 91.0), vec3<f32>(0.23264, 0.01375, 91.1),
    vec3<f32>(0.23005, 0.01261, 91.2), vec3<f32>(0.22726, 0.01149, 91.3), vec3<f32>(0.22430, 0.01041, 91.5),
    vec3<f32>(0.22120, 0.00936, 91.6), vec3<f32>(0.21801, 0.00837, 91.8), vec3<f32>(0.21480, 0.00743, 91.9),
    vec3<f32>(0.21158, 0.00654, 92.1), vec3<f32>(0.20842, 0.00571, 92.2), vec3<f32>(0.20245, 0.00584, 99.2),
    vec3<f32>(0.20493, 0.00843, 105.0), vec3<f32>(0.22381, 0.01196, 67.7), vec3<f32>(0.23182, 0.01368, 29.3),
    vec3<f32>(0.23065, 0.01410, 26.0), vec3<f32>(0.22931, 0.01437, 26.1), vec3<f32>(0.22811, 0.01461, 26.1),
    vec3<f32>(0.22691, 0.01480, 26.3), vec3<f32>(0.22575, 0.01499, 26.4), vec3<f32>(0.22463, 0.01515, 26.6),
    vec3<f32>(0.22350, 0.01531, 26.9), vec3<f32>(0.22234, 0.01546, 27.2), vec3<f32>(0.22112, 0.01560, 27.5),
    vec3<f32>(0.21991, 0.01574, 28.0), vec3<f32>(0.21860, 0.01587, 28.4), vec3<f32>(0.21735, 0.01600, 29.0),
    vec3<f32>(0.21595, 0.01612, 29.6), vec3<f32>(0.21455, 0.01625, 30.2), vec3<f32>(0.21322, 0.01636, 31.0),
    vec3<f32>(0.21186, 0.01647, 31.9), vec3<f32>(0.21053, 0.01657, 32.9), vec3<f32>(0.20930, 0.01667, 33.9),
    vec3<f32>(0.20833, 0.01675, 35.2), vec3<f32>(0.20763, 0.01683, 36.6), vec3<f32>(0.20741, 0.01691, 38.2),
    vec3<f32>(0.20790, 0.01699, 40.1), vec3<f32>(0.20940, 0.01711, 42.4), vec3<f32>(0.21242, 0.01726, 45.1),
    vec3<f32>(0.21778, 0.01751, 48.6), vec3<f32>(0.22039, 0.01785, 51.8), vec3<f32>(0.22115, 0.01821, 54.8),
    vec3<f32>(0.22179, 0.01856, 58.0), vec3<f32>(0.22241, 0.01890, 61.4), vec3<f32>(0.22300, 0.01924, 65.1),
    vec3<f32>(0.22352, 0.01959, 69.0), vec3<f32>(0.22394, 0.01993, 73.2), vec3<f32>(0.22436, 0.02027, 77.7),
    vec3<f32>(0.22470, 0.02062, 82.5), vec3<f32>(0.22500, 0.02095, 87.6), vec3<f32>(0.22516, 0.02126, 93.1),
    vec3<f32>(0.22536, 0.02158, 98.9), vec3<f32>(0.22538, 0.02189, 105.2), vec3<f32>(0.22538, 0.02218, 111.9),
    vec3<f32>(0.22532, 0.02247, 119.1), vec3<f32>(0.22515, 0.02275, 126.7), vec3<f32>(0.22484, 0.02299, 135.0),
    vec3<f32>(0.22443, 0.02322, 143.8), vec3<f32>(0.22404, 0.02347, 153.1), vec3<f32>(0.22344, 0.02368, 163.2),
    vec3<f32>(0.22271, 0.02384, 174.0), vec3<f32>(0.22185, 0.02399, 185.6), vec3<f32>(0.22087, 0.02414, 198.0),
    vec3<f32>(0.21970, 0.02422, 211.3), vec3<f32>(0.21838, 0.02428, 225.7), vec3<f32>(0.21700, 0.02435, 240.9),
    vec3<f32>(0.21550, 0.02440, 257.1), vec3<f32>(0.21376, 0.02439, 274.7), vec3<f32>(0.21187, 0.02434, 293.5),
    vec3<f32>(0.20965, 0.02423, 314.0), vec3<f32>(0.20756, 0.02417, 335.4), vec3<f32>(0.20502, 0.02398, 359.0),
    vec3<f32>(0.20293, 0.02396, 383.4), vec3<f32>(0.20025, 0.02376, 410.3), vec3<f32>(0.19693, 0.02337, 440.1),
    vec3<f32>(0.19386, 0.02308, 471.6), vec3<f32>(0.19198, 0.02315, 503.2), vec3<f32>(0.18773, 0.02248, 542.1),
    vec3<f32>(0.18499, 0.02230, 580.1), vec3<f32>(0.18235, 0.02205, 622.9), vec3<f32>(0.18081, 0.02238, 660.1),
);

fn sand_ripples(depth_m: f32) -> vec3<f32> {
    let index = clamp(8.0 * log2(max(depth_m, 0.25)) + 16.0, 0.0, 80.0);
    let lower = min(u32(index), 79u);
    return mix(SAND_RIPPLES[lower], SAND_RIPPLES[lower + 1u], index - f32(lower));
}

// The times in a row the wind climate must leave a bed still for fine
// sediment to settle in its sand and consolidate there. Calibrated so a bed
// all sand 5 m deep holds 1.5 g/m³ under the climate's median wind, the
// median background of the fringing reefs of Magnetic Island, within their
// 1-2 mg/L (Waterhouse et al. 2021) and Cleveland Bay's background of under
// 5 mg/L (Larcombe et al. 1995, Coral Reefs 14), as Jones et al. (2021, Front.
// Mar. Sci. 8, 727206) cite them: there the median wind's waves lift
// all the fine sediment it holds, 100 g/m³ over 5 m, so N = ln(1.5 / 100) /
// ln(1 - M), with M = 0.8468 the share of time its waves move fine sediment.
const FINE_SEDIMENT_QUIET_SPELLS: f32 = 2.238;

// The share of a bed `bed_depth_m` below mean sea level, of `sand_cover`,
// that holds fine sediment: the share of time its waves leave fine sediment
// still, M, held for `FINE_SEDIMENT_QUIET_SPELLS` spells in a row, (1 - M)^N.
// Compromise: fine sediment settles only among the sand, for want of rivers
// and other sources of mud.
fn fine_sediment_availability(sand_cover: f32, bed_depth_m: f32) -> f32 {
    return sand_cover * pow(1.0 - seabed_mobility(bed_depth_m).y, FINE_SEDIMENT_QUIET_SPELLS);
}

// The rise in fine sediment held in suspension per unit of the excess of the
// squared orbital speed at the bed over the threshold's: Schoellhamer (1995,
// Estuar. Coast. Shelf Sci. 40) finds orbital speeds of 15-20 cm/s
// resuspending Old Tampa Bay's bed 1.5 and 4 m down, and Sheng et al. (1995)
// its water rising from about 10 to over 40 mg/L in storms, as Green and Coco
// (2014, Rev. Geophys. 52) cite them: 10-24 g/m³ over that excess of 1.25-3.
const FINE_SEDIMENT_RESUSPENSION_G_M3: f32 = 15.0;

// The fine sediment a bed of it alone can give up to waves stressing it by
// `stress_pa`, in g/m²: Sanford and Maa's (2001, Mar. Geol. 179) depth-limited
// erosion, which stops where the bed's critical stress, rising with the mass
// eroded, meets the waves'. Its profile is the York River's,
// m = 1.43 (τ - 0.01)^1.97 kg/m² (Dickhudt et al. 2009, Mar. Geol. 267, as Ha
// and Ha 2021, Front. Mar. Sci. 8, tabulate it), up to the 0.5 kg/m² it gives
// at 0.6 Pa, the top of the stresses measured. Compromise: that ceiling is
// where the measurements stop, not what a bed holds, so above 0.6 Pa, which a
// moderate wind's waves reach over beds to about 6 m deep, a storm raises the
// load no further, where real coasts rise to tens of mg/L in wind events.
// Extrapolated past 0.6 Pa, the fit holds storm water over sandy beds 10-20 m
// deep at about ten times the tens to low hundreds of mg/L measured (Sheng et
// al. 1995; Ferré et al. 2005, Cont. Shelf Res. 25). Revisit once beds of fine
// sediment alone exist.
fn erodible_fine_sediment_g_m2(stress_pa: f32) -> f32 {
    return 1000.0 * min(1.43 * pow(max(stress_pa - 0.01, 0.0), 1.97), 0.5);
}

// The depth to which `wind_m_s` mixes a stratified sea from its surface:
// Pollard, Rhines and Thompson's (1973, Geophys. Fluid Dyn. 4)
// 2^(3/4) u* / √(N f), with the water's friction velocity u* from Large and
// Pond's (1981, J. Phys. Oceanogr. 11) drag; 25 m at 12 m/s, 43 m at 18 m/s.
// Compromise: a shelf's stratification in the warm season, N = 0.01 1/s, and
// the turning rate f = 10⁻⁴ 1/s of 43° latitude stand for every place and
// season, where a winter shelf may mix to its bed.
fn wind_mixed_depth_m(wind_m_s: f32) -> f32 {
    let drag = 1.0e-3 * max(1.2, 0.49 + 0.065 * wind_m_s);
    let friction_velocity_m_s = wind_m_s * sqrt(1.22 / SEAWATER_DENSITY_KG_M3 * drag);
    return 1.6817928 * friction_velocity_m_s / sqrt(0.01 * 1.0e-4);
}

// How far above a deep bed the waves of a storm lift its sediment: the plume
// two hurricanes left over a bed 70 m deep topped 30 m (Dickey et al. 1998,
// Geophys. Res. Lett. 25).
const SEDIMENT_PLUME_HEIGHT_M: f32 = 30.0;

// Fine sediment that the upper water, which returns the light, holds over a
// bed `depth_m` deep, of which `availability` holds fine sediment, under waves
// moving the bed at `orbital_speed_m_s` and `wind_m_s`: in proportion to the
// excess of the squared speed over the threshold's where erosion by an
// excess-stress law balances settling, up to what the bed gives up to the
// waves' stress, τ = ρ f_w u² / 2, mixed through the column. Over deeper beds
// it thins out as the wind's mixed layer ends within the plume above the bed
// and then short of it, since a storm's sediment reaches the upper water only
// once mixing from the surface and from the bed meet (Gentil et al. 2021,
// EGU21-7239). Compromises: the load follows the present waves without settling
// lag; and a plume beneath clear water is not drawn.
fn stirred_fine_sediment_g_m3(
    availability: f32,
    orbital_speed_m_s: f32,
    depth_m: f32,
    wind_m_s: f32,
) -> f32 {
    let squared_speed = orbital_speed_m_s * orbital_speed_m_s;
    let threshold = FINE_SEDIMENT_THRESHOLD_ORBITAL_SPEED_M_S;
    let excess = max(squared_speed / (threshold * threshold) - 1.0, 0.0);
    let stress_pa = 0.5 * SEAWATER_DENSITY_KG_M3 * WAVE_FRICTION_FACTOR * squared_speed;
    let mixed_depth_m = wind_mixed_depth_m(wind_m_s);
    let risen_share = 1.0 - smoothstep(mixed_depth_m, mixed_depth_m + SEDIMENT_PLUME_HEIGHT_M, depth_m);
    return risen_share * availability * min(
        FINE_SEDIMENT_RESUSPENSION_G_M3 * excess,
        erodible_fine_sediment_g_m2(stress_pa) / max(depth_m, 0.01),
    );
}

// What wave modes of slope variance `modes_variance`, in a sea raised by
// `sea_speed_m_s`, leave of Cox and Munk's total at `wind_speed_m_s` for the
// short waves. In a lull or a lee the modes may alone hold more than that
// total, yet the wind there still raises short waves: they then get the share
// of their total that the modes leave of the total at the sea's own wind.
fn short_wave_slope_budget(wind_speed_m_s: f32, sea_speed_m_s: f32, modes_variance: f32) -> f32 {
    let total = cox_munk_slope_variance(wind_speed_m_s);
    let raised = cox_munk_slope_variance(sea_speed_m_s);
    let share = min((total.x + total.y) / (raised.x + raised.y), 1.0);
    return total.x + total.y - share * modes_variance;
}

// The slope variance of each octave the wave tiles draw, then that of the
// octaves no layer resolves, as `decorative_water_normal_sample` shares Cox
// and Munk's total among them.
fn short_wave_slope_variances(
    wind_speed_m_s: f32,
    peak_wavelength_m: f32,
    slope_budget: f32,
) -> vec2<f32> {
    let total = cox_munk_slope_variance(wind_speed_m_s);
    let phillips_octave_variance = (total.x + total.y)
        / log2(peak_wavelength_m / GRAVITY_CAPILLARY_WAVELENGTH_M);
    let octaves = wave_tile_octaves();
    // The octaves a tier skips take the drawn octaves' share, as a tier that
    // draws them would give them, and stay unresolved.
    let unresolved = phillips_octave_variance * octaves.x;
    let octave_variance = phillips_octave_variance * clamp(
        (slope_budget - unresolved)
            / max(phillips_octave_variance * (octaves.y + octaves.z), 1.0e-20),
        0.0,
        1.0,
    );
    return vec2<f32>(octave_variance, unresolved);
}

// Short waves the wave modes leave out. In Phillips' (1958) saturation range
// each octave of wavelength holds equal slope variance, so each octave
// carries an equal share of Cox and Munk's total over the octaves from the
// spectrum's peak to the shortest gravity wave. The wave tiles draw the
// octaves from the decorative layout's longest down to the pixel's
// footprint; the waves the footprint filters away, and those shorter than
// any tile, always keep their share. Cox and Munk measured the slopes of all
// waves, so the drawn octaves share only what those and the resolved wave
// modes leave of that total, their `slope_budget`, scaled alike. A lower
// tier draws fewer layers, around a wavelength that follows the view's size,
// and leaves the other layers' slopes unresolved at the drawn layers' share.
// Below about 5.3 m/s the peak's floor gives every octave a full share, an
// 18 m octave included. Keep the drawn octaves' share synchronized with
// `drawn_short_waves_leave_unresolved_slopes_along_and_across_the_wind` in
// crates/browser/src/wave_tiles.rs.
fn decorative_water_normal_sample(
    position_m: vec2<f32>,
    wind_speed_m_s: f32,
    peak_wavelength_m: f32,
    slope_budget: f32,
) -> DecorativeWaterSample {
    var sample = DecorativeWaterSample(vec2<f32>(0.0), vec3<f32>(0.0), 0.0);
    let short_waves = short_wave_slope_variances(wind_speed_m_s, peak_wavelength_m, slope_budget);
    let octave_variance = short_waves.x;
    sample.short_wave_slope_variance = short_waves.y + octave_variance * wave_tile_octaves().z;
    sampled_octave_slope_variance = octave_variance;
    sampled_stand_in_gradient = vec2<f32>(0.0);
    if material_feature_visibility().w <= 0.0 {
        return sample;
    }
    let offset_m = camera_relative_position_m(position_m);
    let window = wave_tile_window();
    // The forced evaluation reads as many layers as the tier draws at any
    // zoom.
    let read = select(window.y, window.z, EVALUATE_ALL_BRANCHES);
    var gradient = vec2<f32>(0.0);
    var stand_in = vec2<f32>(0.0);
    var octaves_along_and_across = vec2<f32>(0.0);
    for (var slot = 0u; slot < read; slot++) {
        let layer = window.x + slot;
        let shown = slot < window.y;
        let slope = wave_tile_slope(layer, slot, offset_m);
        gradient += select(vec2<f32>(0.0), slope, shown);
        stand_in += select(vec2<f32>(0.0), wave_tile_stands_in(layer) * slope, shown);
        octaves_along_and_across += select(
            vec2<f32>(0.0),
            wave_tile_resolved_octaves(layer),
            shown,
        );
    }
    sample.gradient = sqrt(octave_variance) * gradient;
    sampled_stand_in_gradient = sqrt(octave_variance) * stand_in;
    let wind = wave_tile_wind_direction();
    let variances = octave_variance * octaves_along_and_across;
    sample.slope_covariance = vec3<f32>(
        variances.x * wind.x * wind.x + variances.y * wind.y * wind.y,
        variances.x * wind.y * wind.y + variances.y * wind.x * wind.x,
        (variances.x - variances.y) * wind.x * wind.y,
    );
    return sample;
}

// The surface wind over water at `position_m`, where the resolved wind
// blows `resolved_m_s`: that wind and its gusts. Compromise: the convective
// gusts follow the weather's ascent, which decorrelates within a minute or
// two, so where they blow the water's roughness flickers with it.
fn water_surface_wind_m_s(position_m: vec2<f32>, resolved_m_s: vec2<f32>) -> vec2<f32> {
    return resolved_m_s + surface_gust_velocity_m_s(position_m, resolved_m_s);
}

// The water surface's slope a pixel resolves, from the wave modes and the
// decorative octaves, then the mean squares along x and y and the covariance
// of the slopes too fine for it. Those carry what Cox and Munk's mean squared
// slope leaves beyond the resolved slopes', and always at least the short
// waves' share. Cox and Munk's total takes the gusting wind and the resolved
// slopes the sustained wind, so a gust's roughness is unresolved. While the
// wind that raised the sea is no stronger than the local one, and the resolved
// modes hold no more slope variance than Cox and Munk's total less that share,
// the mean squared slope is theirs at every zoom and graphics tier. Compromises: beyond that, the surface is rougher than theirs by the
// modes' excess, alike on every tier; the unresolved slopes split between the
// axes along and across the wind as the positive part of the remainder does,
// so where resolved slopes overfill one axis while leaving the short waves'
// share, that axis keeps no unresolved slopes; and the resolved slopes'
// covariance between those axes is left out. Cox and Munk measured without
// rain, so the ring waves of rain falling on the water add their slopes to
// the unresolved ones, alike in every direction, as remote sensing adds a
// ring-wave spectrum to the wind's (Sobieski et al. 2009, Radio Sci. 44).
struct WaterSurfaceSlopes {
    gradient: vec2<f32>,
    unresolved_covariance: vec3<f32>,
};

fn visual_water_slopes_from_surface(
    position_m: vec2<f32>,
    terrain_elevation_m: f32,
    atmosphere: SurfaceAtmosphereSample,
    tide: SurfaceTideSample,
) -> WaterSurfaceSlopes {
    let waves = physical_water_wave_sample_from_surface(
        position_m,
        terrain_elevation_m,
        atmosphere,
        tide,
    );
    // Land upwind lays the short waves, which the wind raises within metres.
    let land_share = land_wind_share(position_m, waves.surface_wind_m_s);
    let sustained_speed_m_s = land_share * length(waves.surface_wind_m_s);
    // The wave sample leaves its forcing in `sampled_wave_forcing`.
    let decorative = decorative_water_normal_sample(
        position_m,
        sustained_speed_m_s,
        wave_peak_wavelength_m(sampled_wave_forcing.sea),
        short_wave_slope_budget(
            sustained_speed_m_s,
            length(sampled_wave_forcing.sea_wind_m_s),
            waves.slope_covariance.x + waves.slope_covariance.y,
        ),
    );
    let resolved_covariance = waves.slope_covariance + decorative.slope_covariance;
    let wind_m_s = land_share * water_surface_wind_m_s(position_m, waves.surface_wind_m_s);
    let wind_speed_m_s = length(wind_m_s);
    let total = cox_munk_slope_variance(wind_speed_m_s);
    let upwind = select(
        vec2<f32>(1.0, 0.0),
        wind_m_s / wind_speed_m_s,
        wind_speed_m_s > 0.0,
    );
    let squares = vec2<f32>(upwind.x * upwind.x, upwind.y * upwind.y);
    let cross_term = upwind.x * upwind.y;
    let resolved = vec2<f32>(
        dot(resolved_covariance.xy, squares) + 2.0 * resolved_covariance.z * cross_term,
        dot(resolved_covariance.xy, squares.yx) - 2.0 * resolved_covariance.z * cross_term,
    );
    // The unresolved slopes hold what the resolved slopes leave of the total,
    // shaped along and across the wind as that remainder is where positive.
    // Where that falls short of the short waves, the shortfall takes Cox and
    // Munk's proportions, so both axes keep slopes.
    let remainder = total - resolved;
    let shape = max(remainder, vec2<f32>(0.0));
    let left = max(remainder.x + remainder.y, 0.0);
    let unresolved = left * select(
        vec2<f32>(0.5),
        shape / (shape.x + shape.y),
        shape.x + shape.y > 0.0,
    ) + max(decorative.short_wave_slope_variance - left, 0.0) * total / (total.x + total.y);
    let rain = 0.5 * surface_cloud_weather.liquid_precipitation_share
        * rain_ring_wave_slope_variance(rain_rate_mm_h(surface_cloud_weather.rain));
    let unresolved_covariance = vec3<f32>(
        dot(unresolved, squares) + rain,
        dot(unresolved, squares.yx) + rain,
        (unresolved.x - unresolved.y) * cross_term,
    );
    sampled_water_slope_covariance = resolved_covariance + unresolved_covariance;
    if SURF_TRIAL {
        // Surf's waves stand in for the sea's own where they are high for the
        // depth, and a thin sheet carries no waves.
        let thick = smoothstep(0.0, 0.5, select(10.0, surf_trial.sheet_m, surf_trial.sheet_m > 0.0 && surf_trial_drawn()));
        let own = (1.0 - surf_trial.taken) * thick;
        surf_trial.sea_wave_height_m = sampled_wave_height_m;
        sampled_wave_height_m *= own;
        // A front's small ripples break up its glint; the variance is chosen by eye.
        let ripples = vec3<f32>(vec2<f32>(0.04 * surf_trial.rough), 0.0);
        sampled_water_slope_covariance += ripples;
        return WaterSurfaceSlopes(
            own * waves.gradient + thick * mix(0.4, 1.0, own) * decorative.gradient + surf_trial.slope,
            unresolved_covariance + ripples,
        );
    }
    return WaterSurfaceSlopes(waves.gradient + decorative.gradient, unresolved_covariance);
}

fn visual_water_slopes(position_m: vec2<f32>) -> WaterSurfaceSlopes {
    let terrain = procedural_terrain_sample(position_m);
    return visual_water_slopes_from_surface(
        position_m,
        terrain.elevation_m,
        surface_atmosphere_sample_at(position_m),
        surface_tide_sample_at(position_m),
    );
}
