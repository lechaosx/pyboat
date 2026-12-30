// How a surface weights each light, per colour channel: a factor of the
// clear sky's diffuse light, of the canopy's, and of the light ground and sky
// exchange, then of each beam's colour, the latter including the beam's light
// on the surface. Water's response includes its reflectance; land's leaves
// out its albedo, which multiplies the composed light.
struct SurfaceLightResponse {
    clear_sky: vec3<f32>,
    canopy: vec3<f32>,
    bounce: vec3<f32>,
    sun: vec3<f32>,
    moon: vec3<f32>,
};

// The light on a surface: `ambient`, then the colours of the Sun's and the
// Moon's beams.
struct SurfaceLight {
    ambient: AtmosphericAmbientLight,
    sun_color: vec3<f32>,
    moon_color: vec3<f32>,
};

fn surface_light_at(
    canopy: RegionalCanopyConditions,
    receiver: CelestialReceiverLight,
) -> SurfaceLight {
    return SurfaceLight(
        calculate_atmospheric_ambient_light(canopy, receiver),
        sun_direct_light_color(receiver),
        moon_direct_light_color(receiver),
    );
}

// The light that reaches a surface from all around, by what sends it.
struct DiffuseLight {
    clear_sky: vec3<f32>,
    canopy: vec3<f32>,
    bounce: vec3<f32>,
};

// The diffuse part of `light` where the region's clouds pass
// `beam_transmittance` of the Sun's and the Moon's beams on average.
fn surface_diffuse_light(
    light: SurfaceLight,
    beam_transmittance: vec2<f32>,
    bounce_conditions: GroundBounceConditions,
    contribution: vec4<f32>,
) -> DiffuseLight {
    let split = light.ambient.split;
    let clear_sky = split.diffuse_share * contribution.z * light.ambient.clear_sky;
    let canopy = contribution.w * (light.ambient.canopy + light.ambient.canopy_scattered);
    let first_pass_light = clear_sky + canopy
        + contribution.x * beam_transmittance.x * split.direct.x * light.sun_color
        + contribution.y * beam_transmittance.y * split.direct.y * light.moon_color;
    return DiffuseLight(clear_sky, canopy, ground_bounce_light(
        first_pass_light,
        bounce_conditions.sky_reflectance.x + bounce_conditions.sky_reflectance.y,
        bounce_conditions.albedo,
    ));
}

// The shares of the Sun's and the Moon's beams that the clouds' shadows leave,
// where `moon_weight` of the Moon's show.
fn surface_cloud_shadows(
    direct_light: CelestialReceiverLight,
    beam_transmittance: vec2<f32>,
    moon_weight: f32,
    visibility: f32,
) -> vec2<f32> {
    let cloud_transmittance = mix(
        vec2<f32>(1.0),
        celestial_cloud_transmittance_at(direct_light),
        visibility,
    );
    let regional_cloud_transmittance = mix(
        vec2<f32>(1.0),
        beam_transmittance,
        visibility * tuning.cloud_shadows.x,
    );
    return vec2<f32>(
        cloud_shadow_transmittance(
            cloud_transmittance.x,
            regional_cloud_transmittance.x,
            direct_light.sun_direction,
            1.0,
        ),
        cloud_shadow_transmittance(
            cloud_transmittance.y,
            regional_cloud_transmittance.y,
            direct_light.moon_direction,
            moon_weight,
        ),
    );
}

// The light a surface returns by its `response`, of whose Sun and Moon
// beams the boats leave `boat_shadow`. `contribution` and
// `cloud_shadow_visibility` gate light contributions and cloud shadows out
// of it.
fn fragment_surface_light(
    direct_light: CelestialReceiverLight,
    terrain_shadow_transmittance: vec2<f32>,
    boat_shadow: vec2<f32>,
    response: SurfaceLightResponse,
    light: SurfaceLight,
    bounce_conditions: GroundBounceConditions,
    contribution: vec4<f32>,
    cloud_shadow_visibility: f32,
) -> vec3<f32> {
    let beam_transmittance = bounce_conditions.cumulus_beam_transmittance
        * light.ambient.beam_transmittance;
    let cloud_shadow = surface_cloud_shadows(
        direct_light,
        beam_transmittance,
        moon_cloud_shadow_weight(direct_light, light.ambient),
        cloud_shadow_visibility,
    );
    let diffuse = surface_diffuse_light(light, beam_transmittance, bounce_conditions, contribution);
    return response.clear_sky * diffuse.clear_sky
        + response.canopy * diffuse.canopy
        + response.bounce * diffuse.bounce
        + contribution.x
            * terrain_shadow_transmittance.x
            * boat_shadow.x
            * cloud_shadow.x
            * response.sun
            * light.sun_color
        + contribution.y
            * terrain_shadow_transmittance.y
            * boat_shadow.y
            * cloud_shadow.y
            * response.moon
            * light.moon_color;
}

// The composed surface at a rendered position: its height, the relief
// gradient the pixel resolves, as it lights it, and whether it lies above the
// water. On land its surface's unresolved slope includes the terrain's, as
// lit; `wettable` is the share of the ground that wets, `sediment_share` the
// share of that which is sand or intertidal ground, and `slope` the
// terrain's. Beneath water, `bed_unresolved_slope` is the bed's.
struct SceneSurface {
    elevation_m: f32,
    gradient: vec2<f32>,
    is_land: bool,
    surface: TerrainSurface,
    wettable: f32,
    sediment_share: f32,
    sand_cover: f32,
    slope: f32,
    bed_unresolved_slope: f32,
    // The baked `BakedHeight.standing`, none where composed directly.
    standing: f32,
};

fn composed_scene_surface(
    position_m: vec2<f32>,
    terrain: TerrainSample,
    water_height_m: f32,
    atmosphere: SurfaceAtmosphereSample,
) -> SceneSurface {
    let is_land = terrain.elevation_m >= water_height_m;
    let bare_land = is_land && terrain.water_ice_amount == 0.0;
    // The bed beneath water keeps its ground's composition.
    let ground_shows = bare_land
        || (!is_land && water_shows_bed(water_height_m - terrain.elevation_m, SEAWATER_OPTICS));
    var land_surface = 0.0;
    if ground_shows || EVALUATE_ALL_BRANCHES {
        land_surface = select(0.0, material_fractal_value(
            LAND_SURFACE_NOISE_FIELD,
            position_m,
            96.0,
            4u,
        ), ground_shows);
    }
    let sea_ice = terrain.water_ice_amount > 0.0;
    let land_ice = !sea_ice && is_land && terrain.ice_amount >= 1.0;
    let composed = !(sea_ice || land_ice);
    // The ice follows the terrain surface: with every branch forced, the
    // compiler shares the land and sea ice's noise and would hold it in
    // registers through the terrain's waves.
    var surface: TerrainSurface;
    if composed || EVALUATE_ALL_BRANCHES {
        surface = terrain_surface(
            position_m,
            terrain.elevation_m,
            terrain.gradient,
            terrain.material_elevation_m,
            terrain.material_gradient,
            terrain.coastal_rock_amount,
            terrain.coastal_outcrop_amount,
            terrain.coastal_sediment_amount,
            water_height_m,
            land_surface,
            atmosphere,
        );
    }
    if sea_ice || EVALUATE_ALL_BRANCHES {
        surface = select_terrain_surface(surface, sea_ice_surface(
            sea_ice_detail(sampled_floe, position_m, ice_micro_relief_sample(position_m)),
            sea_ice_openness(
                atmosphere.climate,
                terrain.cluster.value,
                terrain.bedrock_elevation_m,
            ),
            sampled_floe.openness_gradient,
            sea_ice_melt(atmosphere.climate),
        ), sea_ice);
    }
    let factors = surface_bake_factors;
    let partial_land_ice = bare_land
        && terrain.ice_amount > 0.0
        && terrain.ice_amount < 1.0;
    if land_ice || partial_land_ice || EVALUATE_ALL_BRANCHES {
        let ice = ice_surface(position_m, land_surface);
        surface = select_terrain_surface(surface, ice, land_ice);
        surface = select_terrain_surface(surface, TerrainSurface(
            mix(surface.color, ice.color, terrain.ice_amount),
            mix(surface.detail_gradient, ice.detail_gradient, terrain.ice_amount),
            mix(surface.unresolved_slope, ice.unresolved_slope, terrain.ice_amount),
            mix(
                surface.unresolved_slope_anisotropy,
                ice.unresolved_slope_anisotropy,
                terrain.ice_amount,
            ),
        ), partial_land_ice);
    }
    // Water's slopes are its own, independent of the bed beneath.
    surface.unresolved_slope = select(
        surface.unresolved_slope,
        lit_unresolved_slope(terrain, surface.unresolved_slope),
        is_land,
    );
    return SceneSurface(
        terrain.elevation_m,
        lit_terrain_gradient(terrain),
        is_land,
        surface,
        select(0.0, factors.wettable_share * (1.0 - terrain.ice_amount), bare_land && composed),
        factors.sediment_share,
        factors.sand_cover,
        length(terrain.gradient),
        lit_unresolved_slope(terrain, factors.unresolved_slope),
        0.0,
    );
}

// The fine sediment the wind sea the scene sampled with the water's surface
// holds over the bed of `scene_surface` beneath water standing at
// `water_height_m`, which it stirs only from beds that hold it. It reads
// `sampled_wave_forcing`, so `scene_surface_at` must have sampled the water's
// surface at the same point first, as it does for every point under water.
// Compromise: beds feel only the wind sea, as the mobility table and the
// calibration of fine sediment's availability do, so they act as if sheltered
// from swell. Compromise: winds above about 20 m/s would mix sediment up from
// beds below 80 m too; there it fades out with the bed it is read from.
fn scene_stirred_sediment_g_m3(scene_surface: SceneSurface, water_height_m: f32) -> f32 {
    let depth_m = water_height_m - scene_surface.elevation_m;
    var sediment_g_m3 = 0.0;
    if scene_surface.sand_cover > 0.0 || EVALUATE_ALL_BRANCHES {
        sediment_g_m3 = drawn_bed_share(depth_m) * stirred_fine_sediment_g_m3(
            fine_sediment_availability(scene_surface.sand_cover, -scene_surface.elevation_m),
            wave_orbital_speed_at_bed_m_s(
                wind_sea_height_m(
                    sampled_wave_forcing.sea,
                    sampled_wave_forcing.water_depth_m,
                ),
                wave_peak_wavelength_m(sampled_wave_forcing.sea),
                depth_m,
            ),
            depth_m,
            length(sampled_wave_forcing.sea_wind_m_s),
        );
    }
    return sediment_g_m3;
}

// The steepest foreshore of the beaches Stockdon et al. fitted run-up on
// (Dalinghaus et al. 2023, Nat. Hazards Earth Syst. Sci. 23, Table 1).
const STEEPEST_FITTED_SHORE_SLOPE: f32 = 0.16;

// The present weather that wets ground: the surface air's temperature and
// total water, and the significant height and peak wavelength of the sea over
// deep water, the wind sea and the swell together.
struct GroundWeather {
    air_temperature_c: f32,
    total_water_g_kg: f32,
    wave_height_m: f32,
    wave_peak_wavelength_m: f32,
    deck_rain_index: f32,
};

fn ground_weather(
    position_m: vec2<f32>,
    elevation_m: f32,
    atmosphere: SurfaceAtmosphereSample,
) -> GroundWeather {
    let drivers = sea_drivers(position_m);
    let sea = driven_wind_sea(drivers);
    let swell = sheltered_swell(position_m, drivers.swell_share);
    return GroundWeather(
        // Cooled by the standard atmosphere's lapse rate with height, as the
        // snow cover takes the air.
        surface_current_air_temperature_c_from_atmosphere(
            atmosphere.temperature_anomaly.value,
            atmosphere.climate,
        ) - 0.0065 * max(elevation_m, 0.0),
        atmosphere.water_vapor_g_kg,
        combined_sea_height_m(sea, swell, OCEAN_FLOOR_DEPTH_M),
        combined_peak_wavelength_m(sea, swell),
        deck_rain_index(position_m, atmosphere),
    );
}

// How high the waves of `weather` run up ground of a terrain `slope`, with
// `sediment_share` of it sand and the rest rock. Rock takes the steepest fitted
// slope: waves wash over its level spots from the steep ones around them, where
// their own slope would leave them as dry patches amid wet rock.
fn ground_run_up_m(slope: f32, sediment_share: f32, weather: GroundWeather) -> f32 {
    return wave_run_up_m(
        weather.wave_height_m,
        weather.wave_peak_wavelength_m,
        mix(STEEPEST_FITTED_SHORE_SLOPE, min(slope, STEEPEST_FITTED_SHORE_SLOPE), sediment_share),
    );
}

// The share of wettable ground at `elevation_m` on a terrain `slope` that is
// wet under the present `weather`, with `sediment_share` of it sand and the
// rest rock, of linear `color`. Compromises: the wind sea's and the swell's
// variances add, so components the two share count twice, up to √2 in height
// for one direction and period, where the sea's state counts them once;
// Stockdon's beach fit stands for rock too, and all rock for a steep shore;
// the run-up takes the present waves; on sand the pixel's terrain slope stands
// in for the shore's; and the reach is a level, so ground below it
// wets however far it lies from the water, as the water itself fills ground
// below the tide wherever it lies.
fn ground_wet_share(
    position_m: vec2<f32>,
    elevation_m: f32,
    slope: f32,
    sediment_share: f32,
    color: vec3<f32>,
    weather: GroundWeather,
) -> f32 {
    let run_up_m = ground_run_up_m(slope, sediment_share, weather);
    let waves = RUN_UP_SECONDS / wave_period_s(weather.wave_peak_wavelength_m);
    let albedo = dot(color, LUMINANCE_WEIGHTS);
    let tidal = tidal_wet_share(
        position_m,
        elevation_m,
        sediment_share,
        run_up_m,
        waves,
        albedo,
        weather.air_temperature_c,
    );
    let present = weather_wet_share(
        position_m,
        weather.total_water_g_kg,
        weather.air_temperature_c,
        regional_canopy_conditions(surface_cloud_weather).sky_fraction,
        weather.deck_rain_index,
        albedo,
    );
    return 1.0 - (1.0 - tidal) * (1.0 - present);
}

// The canopy's optical depth from which the share of it that can rain grows,
// linearly in its logarithm, to all of it at ISCCP's thick class, 23, which
// holds nimbostratus and deep convection (Rossow and Schiffer 1999, Bull. Am.
// Meteorol. Soc. 80). Calibrated as the smallest whole depth at which at least
// 0.99 of the rain-capable canopy lies where the deck's own cloud rains, in
// each of 32 seeded worlds (0x5eed and 7919 k + 11 for k from 1 to 31), over
// the whole world at 128 by 128 points and eight clocks 3.37 days apart from
// 37 s, as `lighting_weather_wetness_calibration` and
// `lighting_weather_wetness` show them; the canopy then covers 0.72 to 0.84
// of that rain.
const RAIN_CAPABLE_OPTICAL_DEPTH: f32 = 18.0;
const THICK_CLOUD_OPTICAL_DEPTH: f32 = 23.0;

// The share of a sky that cloud of `cover` and mean `optical_thickness` can
// rain from.
fn rain_capable_share(cover: f32, optical_thickness: f32) -> f32 {
    return cover * clamp(
        log(max(optical_thickness, 1e-6) / RAIN_CAPABLE_OPTICAL_DEPTH)
            / log(THICK_CLOUD_OPTICAL_DEPTH / RAIN_CAPABLE_OPTICAL_DEPTH),
        0.0,
        1.0,
    );
}
// How far clear nights cool the ground below the air: within the 2-6 K that
// the grass minimum falls below the screen's air on clear nights (Vieira
// Junior et al. 2018, Semina: Ciênc. Agrár. 39, and the values they gather).
// Compromise: one value for every clear night.
const CLEAR_NIGHT_SURFACE_COOLING_C: f32 = 3.0;
// Clear evening skies cool a surface by 25-100 W/m² (Beysens et al. 2006,
// Energy 31), here mid-range.
const CLEAR_NIGHT_COOLING_W_M2: f32 = 60.0;
// A night's dew: grassland gathers about 0.15 mm a dew night (Jacobs et al.
// 2006, Water Resour. Res. 42), within 0.1-0.3 mm a night in the Negev and
// below the 0.8 mm the night's energy allows (Monteith 1957, via Jacobs et al.).
const NIGHT_DEW_MM: f32 = 0.2;

// How long the deck has rained on a place at its present rate. A named
// estimate: decks follow pressure systems, which take hours to pass.
const DECK_RAIN_HOURS: f32 = 6.0;

// The share of wettable ground that the present weather wets, of linear
// luminance `albedo`, under air of `total_water_g_kg` at `air_temperature_c`
// and cloud over `sky_fraction` of the sky, whose deck rains at
// `deck_rain_index`: where the surface air condenses, as the cloud scheme's
// cover at no lift; where the deck's rain, its drops falling at random, has
// filled the ground's surface; and where dew forms, which the weather's
// clear-sky cooling of the ground below the air allows. Each night condenses onto the dew the day left, saturating
// toward a night's dew, and each day's clear-sky sunlight evaporates what the
// night left. The days and nights repeat the present one's, so at sunrise
// there is the dew at which a night's condensing and a day's drying balance:
// what one night condenses where the day evaporates it whole, and more where
// it outlasts the day. Dew so changes continuously through sunrise and sunset
// and with the length of day, polar night holds a night's dew and polar day
// none. Only liquid water darkens. Compromises:
// the present weather stands in for the night's in dew and for the past hours'
// in rain; rain from the finer bands' lift, beyond the decks, wets no ground;
// wind leaves the ground's cooling unchanged; every night condenses toward one typical depth
// of dew; and frost, which brightens ground, is left out.
fn weather_wet_share(
    position_m: vec2<f32>,
    total_water_g_kg: f32,
    air_temperature_c: f32,
    sky_fraction: f32,
    deck_rain_index: f32,
    albedo: f32,
) -> f32 {
    let condensing = low_cloud(total_water_g_kg, air_temperature_c, 0.0).x;
    let raining = 1.0
        - exp(-DECK_RAIN_HOURS * rain_rate_mm_h(deck_rain_index) / WET_SURFACE_WATER_MM);
    let dewy = low_cloud(
        total_water_g_kg,
        air_temperature_c - CLEAR_NIGHT_SURFACE_COOLING_C * (1.0 - sky_fraction),
        0.0,
    ).x;
    var dew = 0.0;
    if dewy > 0.0 || EVALUATE_ALL_BRANCHES {
        let latitude_rad = radians(surface_latitude_phase_degrees_at(position_m));
        let sun = solar_day(latitude_rad, scene.celestial_orbit_angles.x);
        let hour_angle = TAU * (surface_local_solar_phase_at(position_m) - 0.5);
        let from_noon = hour_angle - sun.noon_hour_angle;
        let local = from_noon - TAU * floor((from_noon + PI) / TAU);
        let sunset = sun.sunset_hour_angle;
        // Shares of a night's dew per second of night and per second of
        // zenith sunlight.
        let forming = CLEAR_NIGHT_COOLING_W_M2 / (WATER_LATENT_HEAT_J_KG * NIGHT_DEW_MM);
        let drying = clear_sky_evaporation_mm(1.0, albedo, air_temperature_c) / NIGHT_DEW_MM;
        let seconds_per_radian = WORLD_DAY_SECONDS / TAU;
        // The share of the gap to a night's dew that a whole night leaves.
        let night_left = exp(-forming * (TAU - 2.0 * sunset) * seconds_per_radian);
        let day_dried = drying * daily_sunlit_hour_angle(sun) * seconds_per_radian;
        // The fixed point of a night's condensing and a day's drying: dew the
        // day dries away, or dew that outlasts it.
        let at_sunrise = select(
            1.0 - night_left,
            1.0 - day_dried * night_left / (1.0 - night_left),
            1.0 - night_left > day_dried,
        );
        let since_sunset_s = (local - sunset + select(0.0, TAU, local < -sunset))
            * seconds_per_radian;
        let since_sunrise_sunlit_s = clear_sky_sunlit_seconds(
            latitude_rad,
            scene.celestial_orbit_angles.x,
            hour_angle - (local + sunset),
            hour_angle,
        );
        let remaining = select(
            max(at_sunrise - drying * since_sunrise_sunlit_s, 0.0),
            1.0 - (1.0 - max(at_sunrise - day_dried, 0.0)) * exp(-forming * since_sunset_s),
            abs(local) > sunset,
        );
        dew = select(0.0, dewy * remaining, dewy > 0.0);
    }
    let liquid = liquid_precipitation_share(air_temperature_c);
    return liquid * (1.0 - (1.0 - condensing) * (1.0 - raining) * (1.0 - dew));
}

// Hazen's capillary rise C / (e D₁₀), with C = 0.3 cm², mid-range of the
// 0.1-0.5 cm² Terzaghi and Peck (1948, Soil Mechanics in Engineering
// Practice) give, for fine beach sand of void ratio e = 0.6 and effective
// grain size D₁₀ = 0.15 mm. Compromise: one sand, which intertidal ground
// shares.
const SAND_CAPILLARY_RISE_M: f32 = 0.33;
// The water that keeps ground's surface looking wet: the pores of its
// optically active top millimetre at a porosity of 0.4. A named estimate.
const WET_SURFACE_WATER_MM: f32 = 0.4;

// How long run-ups keep ground wet: about as long as `WET_SURFACE_WATER_MM`
// lasts by day. A named estimate, to which the reach is not sensitive: over
// three hours it lies 9% higher.
const RUN_UP_SECONDS: f32 = 3600.0;

// The share of ground `above_m` over the water that any of `waves` wets. Their
// run-ups are Rayleigh-distributed, as on natural beaches (Nielsen and Hanslow
// 1991, J. Coastal Res. 7), and 2% of them pass `run_up_m`. Half the ground is
// wet at 1.25 times that height for 330 waves. Compromise: the share is even
// along the shore, where each wave leaves its own tongues.
fn run_up_wet_share(above_m: f32, run_up_m: f32, waves: f32) -> f32 {
    let run_ups = max(above_m, 0.0) / max(run_up_m, 1e-3);
    return 1.0 - exp(-waves * pow(0.02, run_ups * run_ups));
}

// The share of wettable ground at `elevation_m`, with `sediment_share` of it
// sand, of linear luminance `albedo` under air at `air_temperature_c`, that
// the tide and its `waves` leave wet. Ground is wet
// where the water reaches it, sand to its capillary rise above the water, and
// dries by first-stage evaporation at a constant rate of the clear-sky
// sunlight it has received since the water last reached it, which the tide's
// phase dates. Waves raise the reach by their `run_up_m`, and the few that run
// higher wet a share of the ground above it now, and at high water a share that
// has dried since. Compromises: the
// phase advances at the lunar tide's rate, which drifts over the spring-neap
// cycle; the present amplitude stands in for the last high water's, so toward
// springs ground just above that water already counts as reached; a higher
// earlier tide is forgotten; and the beach's water table, which lags the
// falling tide and seeps out below its level, is left out.
fn tidal_wet_share(
    position_m: vec2<f32>,
    elevation_m: f32,
    sediment_share: f32,
    run_up_m: f32,
    waves: f32,
    albedo: f32,
    air_temperature_c: f32,
) -> f32 {
    let level_m = elevation_m - SAND_CAPILLARY_RISE_M * sediment_share;
    let reach_m = level_m - run_up_m;
    let tide = tide_amplitude_and_phase();
    // The phase at which the falling tide last left the reach, and the phase
    // since: the water stands above the reach until it turns past φ_z.
    let left = acos(clamp(reach_m / tide.x, -1.0, 1.0));
    let since = tide.y - TAU * floor(tide.y / TAU) - left;
    let at_high_water = run_up_wet_share(level_m - tide.x, run_up_m, waves);
    let exposed = at_high_water > 0.001 && since >= 0.0 && since <= TAU - 2.0 * left;
    var wet = 1.0;
    if exposed || EVALUATE_ALL_BRANCHES {
        let hour_angle = TAU * (surface_local_solar_phase_at(position_m) - 0.5);
        let sunlit_s = clear_sky_sunlit_seconds(
            radians(surface_latitude_phase_degrees_at(position_m)),
            scene.celestial_orbit_angles.x,
            hour_angle - since / LUNAR_TIDE_TURNS_PER_SOLAR_TURN,
            hour_angle,
        );
        let evaporated_mm = clear_sky_evaporation_mm(sunlit_s, albedo, air_temperature_c);
        wet = select(wet, clamp(1.0 - evaporated_mm / WET_SURFACE_WATER_MM, 0.0, 1.0), exposed);
    }
    let share = max(wet * at_high_water, run_up_wet_share(level_m - tide.x * cos(tide.y), run_up_m, waves));
    return surf_trial_tongues(position_m, share, sediment_share);
}

// The terrain slope a pixel resolves, as it lights the surface.
fn lit_terrain_gradient(terrain: TerrainSample) -> vec2<f32> {
    return terrain.gradient - terrain.unresolved_gradient;
}

// Root-mean-square unresolved slope that lights a surface: the terrain's and
// the surface detail's, independent of it.
fn lit_unresolved_slope(terrain: TerrainSample, surface_slope: f32) -> f32 {
    return sqrt(terrain.unresolved_slope_variance + surface_slope * surface_slope);
}

// `landform_light_grade` of a land surface.
fn land_relief_light(
    scene_surface: SceneSurface,
    receiver: CelestialReceiverLight,
    normal_light: vec2<f32>,
) -> vec3<f32> {
    return landform_light_grade(
        scene_surface.gradient + scene_surface.surface.detail_gradient,
        scene_surface.surface.unresolved_slope,
        receiver,
        normal_light,
    );
}

// The light the bed beneath level water takes, per unit of level ground's,
// as `land_relief_light` gives it for beams of unit light, each refracted
// toward the vertical by Snell's law in its own vertical plane. Compromise:
// the bed's material detail lights it only through its unresolved slope,
// where on land its resolved detail gradient adds to the terrain's.
fn bed_relief_light(
    scene_surface: SceneSurface,
    receiver: CelestialReceiverLight,
) -> vec3<f32> {
    var refracted = receiver;
    refracted.sun_direction = refracted_beam(receiver.sun_direction);
    refracted.moon_direction = refracted_beam(receiver.moon_direction);
    let light = landform_light_grade(
        scene_surface.gradient,
        scene_surface.bed_unresolved_slope,
        refracted,
        vec2<f32>(1.0),
    );
    return vec3<f32>(
        light.x,
        light.y / refracted.sun_direction.z,
        light.z / refracted.moon_direction.z,
    );
}

// Petzold's average particle phase function: the share it backscatters
// (Mobley, Ocean Optics Web Book), then, as the Fournier-Forand function of
// that share gives it (n 1.10, μ 3.5835; Mobley et al. 2002, Appl. Opt. 41),
// the share of its forward scattering within 5°, Haltrin's forward peak, and
// the mean squared angles 2 (1 - cos ψ) within the peak and beyond it.
// Stirred sediment takes it. Compromise: open-ocean particles keep
// Petzold's peak and its angles, where their smaller backscattered share
// would narrow them.
const PARTICLE_BACKSCATTERED_SHARE: f32 = 0.0183;
const PARTICLE_PEAK_SHARE: f32 = 0.568;
const PARTICLE_PEAK_ANGLE_SQUARED: f32 = 0.0014;
const PARTICLE_WIDE_ANGLE_SQUARED: f32 = 0.202;
// Seawater's own backscattering in the 531.2 nm band, as
// `WATER_BACKSCATTERING` takes it from Morel.
const WATER_MOLECULAR_BACKSCATTERING_531: f32 = 0.5 * 0.00288 * pow(531.2 / 500.0, -4.32);
// The forward scattering of the open-ocean particles `WATER_BACKSCATTERING`
// holds in that band, by Morel and Maritorena's own backscattered share at
// 0.1 mg/m³ of chlorophyll: 0.002 + 0.0075 (λ/550 nm)^-0.65.
const OCEAN_PARTICLE_FORWARD_SCATTERING_531: f32 = (WATER_BACKSCATTERING.low.w - WATER_MOLECULAR_BACKSCATTERING_531)
    * (1.0 / (0.002 + 0.0075 * pow(531.2 / 550.0, -0.65)) - 1.0);

// The depth below the surface beyond which the bed's caustics add less than
// 1% to clear seawater in every band: the bed's own share, as
// `bed_unseen_depth_m` takes it, of the beam the particles leave within
// their forward peak, which alone keeps its caustics. Compromise: the
// caustics' contrast, a coefficient of variation of 0.4-0.5, stands at one,
// which keeps the test conservative.
fn caustics_unseen_depth_m() -> f32 {
    return bed_unseen_depth_m(
        water_optics(SEAWATER_OPTICS),
        (1.0 - PARTICLE_PEAK_SHARE) * OCEAN_PARTICLE_FORWARD_SCATTERING_531,
    );
}

// The length of every sand ripple the refracted view moves and blurs: the
// table's ripple length 4 m down.
const SAND_RIPPLE_LENGTH_M: f32 = SAND_RIPPLES[32].x;

// Where the view, refracted through the drawn facet, meets the bed beneath
// the water the scene last sampled, from the point beneath the pixel, then
// the variance per axis by which the view's spread blurs the bed there.
var<private> bed_view_offset_m: vec2<f32> = vec2<f32>(0.0);
var<private> bed_view_blur_variance_m2: f32 = 0.0;

// The relief gradient `offset_m` away from a point of sand ripples whose
// gradient is `gradient` and its derivatives along x and y `jacobian`, then
// the relief's mean squared gradient over a ripple.
struct ShiftedRipples {
    gradient: vec2<f32>,
    mean_square: f32,
};

// Locally the ripples are a sinusoid of wavenumber k along û, whose gradient
// A k cos θ û has the derivative ûᵀ J û = -A k² sin θ along û, so the
// gradient Δ along û is g·û cos(kΔ) + (ûᵀ J û / k) sin(kΔ), and its mean
// square A² k² / 2 is half the sum of the two terms' squared factors; the
// gradient across û adds its square. û is the principal axis of
// g gᵀ + J Jᵀ / k², which a sinusoid holds at every phase. Compromises: one
// ripple length stands for every ripple, so the table's shortest and
// longest ripples' phase errs by up to half a radian at a 10 cm shift, about
// 10 m deep, where the blur has faded most ripples; forks and ends do not
// move; and where the axis turns quickly isolated dark specks appear.
fn ripple_phase_shifted_gradient(
    gradient: vec2<f32>,
    jacobian: mat2x2<f32>,
    offset_m: vec2<f32>,
) -> ShiftedRipples {
    let k = TAU / SAND_RIPPLE_LENGTH_M;
    let held = (1.0 / (k * k)) * (jacobian * transpose(jacobian));
    let spread = vec3<f32>(
        gradient.x * gradient.x + held[0][0],
        gradient.y * gradient.y + held[1][1],
        gradient.x * gradient.y + held[1][0],
    );
    // The principal axis of the symmetric `spread`, without trigonometry.
    let split = spread.x - spread.y;
    let root = sqrt(split * split + 4.0 * spread.z * spread.z);
    let principal = select(
        vec2<f32>(2.0 * spread.z, root - split),
        vec2<f32>(split + root, 2.0 * spread.z),
        split >= 0.0,
    );
    let axis = principal * inverseSqrt(max(dot(principal, principal), 1e-30));
    let along = dot(gradient, axis);
    let phase = k * dot(offset_m, axis);
    let across = dot(axis, jacobian * axis) / k;
    let moved = along * cos(phase) + across * sin(phase);
    let crossing = gradient - along * axis;
    return ShiftedRipples(
        gradient + (moved - along) * axis,
        0.5 * (along * along + across * across) + dot(crossing, crossing),
    );
}

// The share of the Sun's beam the birds leave at `position_m`. The map's
// second channel holds the birds alone.
fn bird_shadow_transmittance(position_m: vec3<f32>) -> f32 {
    let shown = boat_shadow_frame.bird_sun.z > 0.0;
    if !shown && !EVALUATE_ALL_BRANCHES {
        return 1.0;
    }
    let sun = select(vec3<f32>(0.0, 0.0, 1.0), boat_shadow_frame.bird_sun.xyz, shown);
    let uv = boat_sun_coverage_uv(position_m, sun);
    let lit = textureSampleLevel(boat_sun_coverage_map, boat_sun_coverage_sampler, uv, 0.0).g;
    return select(1.0, lit, shown && all(uv > vec2<f32>(0.0)) && all(uv < vec2<f32>(1.0)));
}

// The Sun's light on the bed `depth_m` beneath `receiver_m`, where the view
// meets it (`bed_view_offset_m`), where `bed_shows`, per unit of level
// water's, as the boats, and where `kelp` grows the kelp, leave it and the
// drawn waves focus it, then the share the boats leave in the column above it
// toward `view`, where the beam enters through the drawn `surface`. The
// bed-light map holds the bed's light.
// Compromises: in the column, and for
// the spread on the bed, the pixel's own facet stands in for the one the beam
// entered through, and the 531.2 nm band, nearest the eye's luminous peak,
// sets the scattering and the column's attenuation for every band.
fn underwater_sun_boat_shadow(
    receiver_m: vec3<f32>,
    depth_m: f32,
    bed_shows: bool,
    inherent: InherentOptics,
    sun: vec3<f32>,
    view: vec3<f32>,
    surface: TerrainSurface,
    kelp: bool,
) -> vec2<f32> {
    var shadow = vec2<f32>(1.0);
    let boats = boat_shadow_frame.coverage.z > 0.0;
    let mapped = bed_shows && sun.z > 0.0 && bed_light_drawn();
    if boats || mapped || EVALUATE_ALL_BRANCHES {
        let n = WATER_REFRACTIVE_INDEX;
        // A facet turned away from the Sun takes none of its beam, which
        // reaches the bed beneath it through the level surface.
        let normal = normalize(vec3<f32>(-surface.detail_gradient, 1.0));
        let facet_beam = -refract(-sun, normal, 1.0 / n);
        let beam = select(refracted_beam(sun), facet_beam, dot(sun, normal) > 0.0 && facet_beam.z > 0.0);
        let mu = beam.z;
        // A slope s tilts the refracted beam by (1 - cos θ_a / (n cos θ_w)) s,
        // which moves where it reaches depth z z / cos² θ_w as far, so the
        // slopes the pixel does not draw spread it.
        let slopes = unresolved_slope_covariance(surface);
        let waves = (1.0 - sun.z / (n * mu)) / (mu * mu) * sqrt(0.5 * (slopes.x + slopes.y));
        // Particles scatter b = b_b / B̃, all but b_b forward. Light they
        // scatter only within the forward peak keeps to its beam, spread by
        // small-angle diffusion's (Fermi-Eyges) b θ² l³ / 6; light they
        // scatter beyond it spreads by θ² l² / 6 for each of the
        // b l / (1 - e^(-b l)) times it scattered so.
        let forward = OCEAN_PARTICLE_FORWARD_SCATTERING_531
            + max(inherent.backscattering.low.w - WATER_BACKSCATTERING.low.w, 0.0)
                * (1.0 / PARTICLE_BACKSCATTERED_SHARE - 1.0);
        // The bed where the view meets it, which the view's spread blurs.
        let bed_m = receiver_m + vec3<f32>(bed_view_offset_m, 0.0);
        let uv = boat_sun_coverage_uv(bed_m + vec3<f32>(depth_m * beam.xy / mu, 0.0), sun);
        let covered = boats && bed_shows && all(uv > vec2<f32>(0.0)) && all(uv < vec2<f32>(1.0));
        let shaded = covered || kelp;
        let waves_m = waves * depth_m;
        let path_m = depth_m / mu;
        let wide = (1.0 - PARTICLE_PEAK_SHARE) * forward * path_m;
        let kept = exp(-wide);
        let sharp_variance = waves_m * waves_m
            + PARTICLE_PEAK_SHARE * forward * PARTICLE_PEAK_ANGLE_SQUARED / 6.0 * path_m * path_m * path_m
            + bed_view_blur_variance_m2;
        // The map holds the beam's light on the bed as the boats and the kelp
        // leave it and the drawn waves focus it.
        let caustics = mapped && depth_m < caustics_unseen_depth_m() && bed_light_shows_caustics();
        let read = mapped && (shaded || caustics);
        if read || EVALUATE_ALL_BRANCHES {
            // Only the beam the particles leave within their forward peak
            // keeps its caustics and the shadow's edge, spread as that beam is
            // and by the Sun's disc, 4.65 mrad in radius, which the water
            // narrows by cos θ_a / (n cos θ_w) as it does the slopes; a
            // uniform disc of radius r spreads it by r / 2 along each axis.
            let disc_m = 0.5 * 0.00465 * sun.z / (n * mu) / (mu * mu) * depth_m;
            let focused = bed_sunlight(bed_m.xy, sqrt(sharp_variance + disc_m * disc_m)).y;
            // Light they scatter beyond it loses its caustics, so it keeps
            // the shadows' cover of the light over its spread.
            var spread = 1.0;
            if shaded || EVALUATE_ALL_BRANCHES {
                let wide_variance = PARTICLE_WIDE_ANGLE_SQUARED / 6.0 * path_m * path_m
                    * select(1.0, wide / (1.0 - kept), wide > 1e-4);
                let light = bed_sunlight(bed_m.xy, sqrt(sharp_variance + wide_variance));
                spread = select(1.0, light.y / max(light.x, 1e-6), shaded);
            }
            shadow.x = select(1.0, mix(spread, focused, kept), read);
        }
        if boats || EVALUATE_ALL_BRANCHES {
            // The column returns the beam toward the view from depth z in
            // proportion to e^(-kz), with k = (a + b_b)(1/μ_w + 1/μ_v) as
            // `water_body_response` attenuates it. Light from depth z leaves
            // along the refracted view z tan θ_v away from the surface point,
            // and the beam reached there z tan θ_w from where it entered, so it
            // entered `reach` z away. Only the beam the particles leave within
            // their forward peak keeps the shadow, e^(-wz/μ_w) of it with w
            // their scattering beyond the peak, so the shadowed light returns
            // from depths weighted e^(-Kz), K = k + w/μ_w: of a column d deep,
            // a share k (1 - e^(-Kd)) / (K (1 - e^(-kd))) of its light. One
            // read averages the boats' cover over a box along `reach` from the
            // surface to twice those depths' median, which the smeared read
            // spans when given the box's variance, and spreads it as the
            // forward-peak beam is spread at the median.
            // Compromises: light scattered beyond the peak lights the column
            // unshadowed; the box stands for the depths' falling weight, and
            // the spread at the median for each depth's. Against reads along
            // the whole weight, each spread as at its depth, they match over
            // shallow beds and in stirred water. In deep clear water they
            // widen the middle of the shadow's streak, about as dark at its
            // peak, to two to four times its width and end it within about two
            // thirds of its length: up to 0.3 L* darker along it and lighter
            // beyond it, at most ΔE00 2.1.
            let view_mu = water_refracted_cosine(view.z);
            let k = (inherent.absorption.low.w + inherent.backscattering.low.w) * (1.0 / mu + 1.0 / view_mu);
            let shadowed_k = k + (1.0 - PARTICLE_PEAK_SHARE) * forward / mu;
            let tail = exp(-shadowed_k * depth_m);
            let median_m = -log(0.5 + 0.5 * tail) / shadowed_k;
            let share = k / shadowed_k * (1.0 - tail) / max(1.0 - exp(-k * depth_m), 1e-6);
            let reach = beam.xy / mu - view.xy / (n * view_mu);
            let slant = length(reach);
            let direction = select(vec2<f32>(1.0, 0.0), reach / slant, slant > 0.0);
            let box_m = 2.0 * median_m * slant;
            let waves_m = waves * median_m;
            let path_m = median_m / mu;
            let blur_m = sqrt(waves_m * waves_m
                + PARTICLE_PEAK_SHARE * forward * PARTICLE_PEAK_ANGLE_SQUARED / 6.0 * path_m * path_m * path_m);
            let uv = boat_sun_coverage_uv(receiver_m + vec3<f32>(median_m * reach, 0.0), sun);
            let inside = all(uv > vec2<f32>(0.0)) && all(uv < vec2<f32>(1.0));
            if inside || EVALUATE_ALL_BRANCHES {
                let lit = boat_sun_coverage_smeared(
                    uv,
                    direction,
                    sqrt(box_m * box_m / 12.0 + blur_m * blur_m),
                    blur_m,
                );
                shadow.y -= select(0.0, share * (1.0 - lit), inside);
            }
        }
    }
    return shadow;
}

fn refracted_beam(direction: vec3<f32>) -> vec3<f32> {
    let cos_refracted = water_refracted_cosine(direction.z);
    let horizontal = length(direction.xy);
    let azimuth = select(vec2<f32>(1.0, 0.0), direction.xy / horizontal, horizontal > 0.0);
    return vec3<f32>(sqrt(1.0 - cos_refracted * cos_refracted) * azimuth, cos_refracted);
}

// How land returns each light, per unit of the light on it as `relief` from
// `land_relief_light` for beams of unit light gives it: by its albedo, and on
// a `wetness` share as ground beneath water of no depth does, so level ground
// keeps its brightness as the tide covers it. Compromises: wet ground takes
// the pixel's mean colour, where each cover would darken by its own; the
// film passes each beam at its mean incidence on the pixel's slopes and the
// view as level water does; it leaves out the film's own surface reflection;
// and with that and Lee et al.'s 1.7 r for the light the surface reflects
// back down, the column at no depth puts wet ground from 26% darker than
// Lekner and Dorf's (1988, Appl. Opt. 27) film over a diffuse surface at a
// dry albedo of 0.1 to 10% brighter at 0.8, where ground brighter than about
// 0.87, beyond every wettable cover, would brighten when wet.
fn land_light_response(
    albedo: vec3<f32>,
    wetness: f32,
    relief: vec3<f32>,
    view_z: f32,
) -> SurfaceLightResponse {
    var wet = WaterBodyResponse(albedo, albedo, albedo);
    if wetness > 0.0 || EVALUATE_ALL_BRANCHES {
        wet = immersed_ground_response(albedo, view_z, relief.yz);
    }
    let diffuse = relief.x * mix(albedo, wet.diffuse, wetness);
    return SurfaceLightResponse(
        diffuse,
        diffuse,
        diffuse,
        relief.y * mix(albedo, wet.sun, wetness),
        relief.z * mix(albedo, wet.moon, wetness),
    );
}

// The unit vector from the rendered point, at `height_m`, to the drone camera.
fn camera_view_direction(height_m: f32) -> vec3<f32> {
    return normalize(vec3<f32>(-surface_view_offset_m, scene.drone_camera.x - height_m));
}

// The flashes' light on a rendered surface whose response to an isotropic
// sky's light is `diffuse`: their glow lights it as that sky would, and
// water's surface mirrors the glow where the view's reflection meets it,
// unless `illumination` asks for the light alone.
fn lightning_scene_light(
    receiver: CelestialReceiverLight,
    scene_surface: SceneSurface,
    diffuse: vec3<f32>,
    view: vec3<f32>,
    illumination: bool,
) -> vec3<f32> {
    var mirrored = vec3<f32>(0.0, 0.0, -1.0);
    var reflectance = 0.0;
    if !scene_surface.is_land && !illumination {
        let normal = normalize(vec3<f32>(-scene_surface.surface.detail_gradient, 1.0));
        mirrored = reflect(-view, normal);
        reflectance = water_material_color_visibility().z * water_fresnel_reflectance(dot(view, normal));
    }
    let glow = lightning_glow(receiver, mirrored);
    return LIGHTNING_COLOR * (glow.x * diffuse + reflectance * (glow.y - glow.x));
}

fn lantern_scene_light(
    receiver: CelestialReceiverLight,
    scene_surface: SceneSurface,
    albedo: vec3<f32>,
    view: vec3<f32>,
    illumination: bool,
) -> vec3<f32> {
    if lantern_frame.metadata.x == 0u { return vec3<f32>(0.0); }
    let position = vec3<f32>(camera_relative_position_m(receiver.position_m), receiver.height_m);
    let normal = normalize(vec3<f32>(-scene_surface.gradient - scene_surface.surface.detail_gradient, 1.0));
    let range = lantern_cell_range(position.xy);
    let gradient = scene_surface.surface.detail_gradient;
    let facet = normalize(vec3<f32>(-gradient, 1.0));
    let water = !scene_surface.is_land && !illumination;
    var foam = vec2<f32>(0.0);
    var facets = GlintFacets();
    if water && range.x < range.y {
        foam = wake_foam_cover(position.xy);
        facets = glint_facets(scene_surface.surface, 1.0);
    }
    var total = vec3<f32>(0.0);
    for (var entry = range.x; entry < range.y; entry++) {
        let index = lantern_cells[entry];
        let source = lantern_light(position, facet, index);
        if source.irradiance == 0.0 { continue; }
        var response = albedo * max(dot(normal, source.direction), 0.0);
        if water {
            response = vec3<f32>((1.0 - wake_foam_hiding(foam)) * water_material_color_visibility().z * water_glint(view, source.direction,
                facets, sampled_water_slope_covariance,
                LANTERN_RADIUS_M / max(distance(position, lantern_frame.sources[index].light.xyz), LANTERN_RADIUS_M))
                + wake_foam_white(foam) * max(dot(facet, source.direction), 0.0));
        }
        // Water mirrors a lamp only around the spot below it, so this leaves
        // most of the sea without a shadow lookup.
        let returned = source.irradiance * response;
        if max(returned.x, max(returned.y, returned.z)) > LANTERN_UNSEEN_LIGHT || EVALUATE_ALL_BRANCHES {
            total += returned * lantern_visibility(position, receiver, facet, index);
        }
    }
    return LANTERN_COLOR * total;
}

// The colour of a rendered surface, or with `illumination` the light reaching
// it: its colour were it white and without water's surface reflection.
// `contribution` and `cloud_shadow_visibility` as `fragment_surface_light`
// takes them.
fn lit_scene_surface(
    position_m: vec2<f32>,
    atmosphere: SurfaceAtmosphereSample,
    surface_circle_position: vec4<f32>,
    illumination: bool,
    contribution: vec4<f32>,
    cloud_shadow_visibility: f32,
) -> vec3<f32> {
    let ambient_sky = regional_canopy_conditions(surface_cloud_weather);
    let tide_m = tide_height_m();
    sample_surf_trial(camera_relative_position_m(position_m));
    let scene_surface = scene_surface_at(
        position_m,
        surface_circle_position,
        tide_m,
        atmosphere,
    );
    let water_height_m = surf_trial_water_height_m(tide_m, scene_surface.elevation_m);
    let is_land = scene_surface.is_land;
    let surface = scene_surface.surface;
    let albedo = select(linear_material_color(surface.color), vec3<f32>(1.0), illumination);
    let surface_height_m = max(scene_surface.elevation_m, water_height_m);
    // Water stands at the waves `scene_surface_at` sampled for it.
    drawn_surface_height_m = select(
        max(scene_surface.elevation_m, water_height_m + sampled_wave_height_m),
        surface_height_m,
        is_land,
    );
    let surface_direct_light = celestial_receiver_light_at_height(drawn_surface_height_m);
    if SURF_TRIAL && !is_land {
        // Boats float on the sea without its surf, so it must not hide them.
        drawn_surface_height_m = max(scene_surface.elevation_m, tide_m + surf_trial.sea_wave_height_m);
    }
    let receiver_m = vec3<f32>(
        camera_relative_position_m(surface_direct_light.position_m),
        surface_direct_light.height_m,
    );
    var boat_shadow = vec2<f32>(
        boat_shadow_transmittance(receiver_m, 0u) * bird_shadow_transmittance(receiver_m),
        boat_shadow_transmittance(receiver_m, 1u),
    );
    let light = scene_surface_light(is_land, ambient_sky, surface_direct_light);
    let ambient_light = light.ambient;
    let split = ambient_light.split;
    // Land returns the light on it by its albedo and wetness; water returns its
    // reflectance of each light, its albedo the bed's. The light reaching
    // water is that on level ground.
    var response = SurfaceLightResponse(
        vec3<f32>(1.0),
        vec3<f32>(1.0),
        vec3<f32>(1.0),
        vec3<f32>(split.direct.x),
        vec3<f32>(split.direct.y),
    );
    let view = camera_view_direction(surface_height_m);
    if is_land {
        var wetness = 0.0;
        let wettable = scene_surface.wettable > 0.0 && !illumination;
        if wettable || EVALUATE_ALL_BRANCHES {
            wetness = select(0.0, scene_surface.wettable * ground_wet_share(
                position_m,
                scene_surface.elevation_m,
                scene_surface.slope,
                scene_surface.sediment_share,
                albedo,
                ground_weather(position_m, scene_surface.elevation_m, atmosphere),
            ), wettable);
            if SURF_TRIAL && wettable {
                wetness = max(wetness, scene_surface.sediment_share * min(surf_trial.wet, 1.0));
            }
        }
        response = land_light_response(
            albedo,
            wetness,
            land_relief_light(scene_surface, surface_direct_light, vec2<f32>(1.0)),
            view.z,
        );
        response.sun *= split.normal.x * ground_body_light(
            position_m,
            max(-scene_surface.standing, 0.0),
            surface_direct_light.sun_direction,
        );
        response.moon *= split.normal.y;
        if SURF_TRIAL {
            let film = select(max(scene_surface.sediment_share * (surf_trial.wet - 1.0), 0.0), 0.0, illumination);
            if film > 0.004 || EVALUATE_ALL_BRANCHES {
                response = surf_trial_film_response(
                    response,
                    film,
                    scene_surface.gradient,
                    view,
                    surface_direct_light,
                    ambient_light,
                    boat_shadow,
                );
            }
        }
    } else if !illumination {
        let depth_m = water_height_m - scene_surface.elevation_m;
        let sediment_g_m3 = scene_stirred_sediment_g_m3(scene_surface, water_height_m);
        let stirred = sediment_g_m3 > 0.0;
        let inherent = scene_water_optics(albedo, sediment_g_m3);
        var bed_light = vec3<f32>(1.0);
        let bed_shows = select(
            water_shows_bed(depth_m, SEAWATER_OPTICS),
            water_shows_bed(depth_m, inherent),
            stirred,
        );
        // A canopy shades the bed beneath and beside it where the bake marks
        // that the climate lets kelp grow within shadow reach. Compromise,
        // sparing the deeper beds the water shows the shadow's reads: only
        // beds within the kelp's depths take its shadow, which ends where the
        // bed beside a canopy drops below them.
        let kelp_zone = -scene_surface.elevation_m < KELP_DEEPEST_M.y && scene_surface.standing > 0.0;
        let kelp_density = max(scene_surface.standing - 1.0, 0.0);
        // Kelp is drawn only with caustics; otherwise the bake holds none.
        let drawn = kelp_drawn();
        var sun_shadow = underwater_sun_boat_shadow(
            receiver_m,
            depth_m,
            bed_shows,
            inherent,
            surface_direct_light.sun_direction,
            view,
            surface,
            kelp_zone,
        );
        if bed_shows || EVALUATE_ALL_BRANCHES {
            bed_light = select(
                bed_light,
                bed_relief_light(scene_surface, surface_direct_light),
                bed_shows,
            );
        }
        // The bed-light map holds the canopy's shadow on the Sun's beam. The
        // canopy above the bed hides about half its sky. Compromises: the
        // Moon's beam takes the canopy straight above the bed, and the column
        // takes no shadow from it.
        if (bed_shows && kelp_zone) || (drawn && EVALUATE_ALL_BRANCHES) {
            bed_light = select(
                bed_light,
                bed_light * vec3<f32>(1.0 - 0.5 * kelp_density, 1.0, 1.0 - kelp_density),
                bed_shows && kelp_zone,
            );
        }
        let fish_m = fish_depth_m(depth_m);
        // Compromise: fish and their shadows are read straight beneath the
        // pixel, as the bed's colour and the kelp are, so waves don't sway them.
        // A pixel's own slope lacks the blur of the waves too small to draw and
        // would tear a fish apart.
        let fish = fish_cover(receiver_m.xy, depth_m);
        sun_shadow.x *= fish_shadow_transmittance(
            receiver_m.xy,
            depth_m,
            refracted_beam(surface_direct_light.sun_direction),
        );
        // The canopy is read straight beneath the pixel, as the bed is, ahead
        // of the water's body, so that only its pose stays live across it.
        var canopy = KelpPose(0.0, 0.0, 0.0, 0.0);
        if kelp_density > 0.0 || (drawn && EVALUATE_ALL_BRANCHES) {
            let sea = sampled_wave_forcing.sea;
            let sway_m = kelp_hold(kelp_density) * kelp_excursion_m(
                camera_relative_position_m(position_m),
                4.0 * sqrt(sea.variance_m2),
                sea.peak_wavenumber_per_m,
                sampled_wave_forcing.water_depth_m,
            );
            let layer = baked_kelp_layer(position_m - sway_m);
            canopy = KelpPose(layer.x, select(0.0, layer.y, kelp_density > 0.0), 2.0 * layer.z - 1.0, layer.w);
        }
        let visibility = water_material_color_visibility()
            * vec3<f32>(1.0, effect_feature_visibility().y, 1.0);
        let normal = normalize(vec3<f32>(-surface.detail_gradient, 1.0));
        let view_transmittance = 1.0 - water_fresnel_reflectance(dot(view, normal));
        let light_z = vec2<f32>(surface_direct_light.sun_direction.z, surface_direct_light.moon_direction.z);
        // Water holding no sediment passes seawater's optics as constants,
        // which the compiler folds through the column.
        var body: WaterBodyResponse;
        if stirred || EVALUATE_ALL_BRANCHES {
            body = water_body_response(
                albedo,
                depth_m,
                inherent,
                view_transmittance,
                view.z,
                light_z,
                visibility.xy,
                bed_light,
                sun_shadow.y,
                sun_shadow.x,
            );
        } else {
            body = water_body_response(
                albedo,
                depth_m,
                SEAWATER_OPTICS,
                view_transmittance,
                view.z,
                light_z,
                visibility.xy,
                bed_light,
                sun_shadow.y,
                sun_shadow.x,
            );
        }
        if canopy.cover + fish.y > 0.0 || (drawn && EVALUATE_ALL_BRANCHES) {
            var canopy_depth_m = min(kelp_depth_m(canopy.density), max(depth_m - 0.1, 0.02));
            // The brown cover's sourced albedo, varied by blade and patch
            // (placeholder).
            var kelp_albedo = linear_material_color(SUBTIDAL_BIOTA_COLOR) * (1.0 + canopy.brightness);
            // Lower blades showing between the top ones lie in their shade,
            // which covers about the top layer's share of the sky and the
            // beams; the mat's density stands in for that share. Compromise:
            // under a boat the kelp takes the column's share of the Sun's
            // beam.
            var shade = canopy.under * smoothstep(0.2, 0.9, canopy.density);
            // Fish stand in the water as the canopy does, and swim over it or
            // below it.
            let above = fish.y * select(1.0 - canopy.cover, 1.0, fish_m < canopy_depth_m);
            let cover = above + canopy.cover * (1.0 - above);
            let fish_share = above / max(cover, 1e-3);
            canopy_depth_m = mix(canopy_depth_m, fish_m, fish_share);
            kelp_albedo = mix(kelp_albedo, fish.x * FISH_ALBEDO, fish_share);
            shade *= 1.0 - fish_share;
            let kelp_light = vec3<f32>(1.0 - 0.5 * shade, (1.0 - shade) * sun_shadow.y, 1.0 - shade);
            let kelp = kelp_body_response(
                kelp_albedo,
                canopy_depth_m,
                view_transmittance,
                view.z,
                light_z,
                visibility.xy,
                kelp_light,
                sun_shadow.y,
            );
            body = WaterBodyResponse(
                mix(body.diffuse, kelp.diffuse, cover),
                mix(body.sun, kelp.sun, cover),
                mix(body.moon, kelp.moon, cover),
            );
        }
        // Dense foam toward the Sun casts its short shadow on the glint. The
        // foam itself reads the field again, so no cover stays live across
        // the water's surface.
        let foam_offset_m = camera_relative_position_m(position_m);
        let sunward_m = wake_foam_shadow_offset_m(surface_direct_light.sun_direction);
        response = water_surface_response(
            body,
            surface,
            view,
            surface_direct_light,
            ambient_light,
            visibility.z,
            vec2<f32>(boat_shadow.x * (1.0 - wake_foam_cover(foam_offset_m + sunward_m).x), 1.0),
        );
        let foam = wake_foam_cover(foam_offset_m);
        if foam.x + foam.y > 0.0 || (SURF_TRIAL && surf_trial.aerated > 0.0) || EVALUATE_ALL_BRANCHES {
            response = wake_foam_light_response(
                response,
                foam,
                wake_foam_cover(foam_offset_m + sunward_m).x,
                sunward_m,
                surface,
                surface_direct_light,
                split.normal,
                boat_shadow.x,
            );
        }
        // The response holds the boats' shadows on the Sun's glint, the bed
        // and the column. Compromise: the Moon's shadow dims its whole
        // response at the surface point, as moonlit boat shadows are barely
        // visible to the night eye.
        boat_shadow.x = 1.0;
    }
    let terrain_shadow_transmittance = landform_shadow_transmittance(surface_direct_light);
    var lamplight = vec3<f32>(0.0);
    if !NIGHT_TRIAL {
        lamplight = lantern_scene_light(surface_direct_light, scene_surface, albedo, view, illumination);
        lantern_illumination = dot(lamplight, LUMINANCE_WEIGHTS);
    } else if !illumination && night_trial_shows_lamps {
        lamplight = night_trial_lamp_light(
            surface_direct_light, scene_surface, select(response.bounce, albedo, is_land), light, view);
    }
    return fragment_surface_light(
        surface_direct_light,
        terrain_shadow_transmittance,
        boat_shadow,
        response,
        light,
        sampled_ground_bounce_conditions(position_m),
        contribution,
        cloud_shadow_visibility,
    ) + max(contribution.x, contribution.y) * lightning_scene_light(
        surface_direct_light, scene_surface, response.bounce, view, illumination)
        + lamplight;
}

// The surface water's horizontal excursion at camera-relative `relative_m`
// under a wind sea of deep-water significant height `sea_height_m` and peak
// wavenumber `peak_wavenumber_per_m` over water `depth_m` deep: the wave
// grid's deep-water excursion, scaled by the depth limit as the scene scales
// the grid's heights, and by coth kh, which linear theory gives the surface's
// excursion over water of finite depth h, at the peak, with kh by Eckart's
// approximation. Compromises: every band takes the peak's depth factor; the
// bands the scene sums per pixel are left out; and while the grid holds none
// of the sea's bands nothing moves.
fn kelp_excursion_m(
    relative_m: vec2<f32>,
    sea_height_m: f32,
    peak_wavenumber_per_m: f32,
    depth_m: f32,
) -> vec2<f32> {
    let held = wave_grid_bands() > 0;
    if !held && !EVALUATE_ALL_BRANCHES {
        return vec2<f32>(0.0);
    }
    let depth_scale = depth_limited_height_m(sea_height_m, depth_m) / max(sea_height_m, 1.0e-6);
    let deep_kh = peak_wavenumber_per_m * max(depth_m, 0.05);
    let kh = deep_kh / sqrt(tanh(deep_kh));
    let excursion_m = depth_scale / tanh(kh) * wave_grid_excursion_m(relative_m);
    return select(vec2<f32>(0.0), excursion_m, held);
}

// The optics of water holding `sediment_g_m3` of fine sediment stirred from a
// bed of linear `bed_albedo`: seawater's without any.
fn scene_water_optics(bed_albedo: vec3<f32>, sediment_g_m3: f32) -> InherentOptics {
    var inherent = SEAWATER_OPTICS;
    let stirred = sediment_g_m3 > 0.0;
    if stirred || EVALUATE_ALL_BRANCHES {
        let turbid = stirred_sediment_optics(bed_albedo, sediment_g_m3);
        inherent = InherentOptics(
            WaterBands(
                select(inherent.absorption.low, turbid.absorption.low, stirred),
                select(inherent.absorption.high, turbid.absorption.high, stirred),
            ),
            WaterBands(
                select(inherent.backscattering.low, turbid.backscattering.low, stirred),
                select(inherent.backscattering.high, turbid.backscattering.high, stirred),
            ),
        );
    }
    return inherent;
}

fn final_scene_color(
    input: VertexOutput,
    atmosphere: SurfaceAtmosphereSample,
    surface_circle_position: vec4<f32>,
    illumination: bool,
) -> vec4<f32> {
    var fragment_color = vec3<f32>(0.0);
    if NIGHT_TRIAL { night_trial_shows_lamps = input.veiled > 0.0; }
    if input.is_terrain > 0.5 {
        fragment_color = lit_scene_surface(
            input.world_position_m,
            atmosphere,
            surface_circle_position,
            illumination,
            fragment_light_visibility(),
            fragment_layer_visibility().y,
        );
    }
    return vec4<f32>(fragment_color, 1.0);
}

// The light reaching the surface at a rendered position, in scene light. The
// eye's white and its rods adapt to it, its cones to it times the view's
// reflectance. It leaves out the surface's reflectance, glint included, and
// stays downstream of the lab's light and cloud shadow gates, as exposure does.
fn scene_illumination(
    position_m: vec2<f32>,
    atmosphere: SurfaceAtmosphereSample,
    surface_circle_position: vec4<f32>,
) -> vec3<f32> {
    return lit_scene_surface(
        position_m,
        atmosphere,
        surface_circle_position,
        true,
        vec4<f32>(1.0),
        1.0,
    );
}

// Broadband albedos under diffuse light: open ocean 0.07 (Jin et al. 2004,
// Geophys. Res. Lett. 31), vegetated and bare land 0.17, snow 0.8, and
// snow-covered sea ice 0.75.
const REGIONAL_ALBEDOS: vec4<f32> = vec4<f32>(0.07, 0.17, 0.80, 0.75);

// Depth of the air whose rain and haze veil the sea. Compromise: rain falls
// from clouds a kilometre or more up, and that much would hide a boat outright
// in a squall; this much leaves it findable.
const AIR_DEPTH_M: f32 = 250.0;
// Scale height of maritime aerosol, whose optical depth over it is the
// extinction at sea level (Hess et al. 1998, Bull. Amer. Meteor. Soc. 79). At
// 80% humidity it gives 0.10 per km here, and they give 0.09.
const MARITIME_AEROSOL_SCALE_HEIGHT_M: f32 = 1000.0;
// Drops drift apart as they fall: the wind's shear of about an eighth of its
// speed over the minute they take spreads the rain over a point along the
// wind's run of this long.
const RAIN_DRIFT_SECONDS: f32 = 7.0;

// Sines of the Sun's height below which haze is left out and above which it
// counts whole.
const HAZE_SUN_HEIGHTS: vec2<f32> = vec2<f32>(0.12, 0.35);

// Optical depths of the rain and of the haze between the camera and the sea.
// Rain counts at eight points of its drift. Each block of 2×2 illumination
// texels shares them out, every `texel` taking two at equal distances to either
// side of it, for `blended_air_depths` to blend.
// Rain's is Marshall and Palmer's (1948) for its rate, halved: the half that
// large drops diffract stays within a few centimetres of its course here.
// Compromises: high ground lies under as much air as the sea, snow counts as
// the rain it would melt to, and haze fades out under a low Sun, whose light on
// it would turn the dark blue sea slate grey.
fn air_depths(
    texel: vec2<u32>,
    position_m: vec2<f32>,
    pressure: PressureFieldSample,
) -> vec2<f32> {
    let pair = f32(texel.x % 2u + 2u * (texel.y % 2u));
    let drift_m = (pair + 0.5) / 8.0 * RAIN_DRIFT_SECONDS
        * resolved_surface_wind_m_s_from_pressure(position_m, pressure);
    // A loop, because every call is another copy of the weather in the program.
    // Not from the weather grid, whose small errors grow where rain sets in.
    var rain_depth = 0.0;
    for (var side = -1.0; side <= 1.0; side += 2.0) {
        let overhead = cloud_weather_at(canonical_world_position(position_m + side * drift_m));
        let rain_mm_h = rain_rate_mm_h(overhead.rain);
        rain_depth += 0.5 * pow(rain_mm_h, 0.63);
    }
    return air_visibility() * vec2<f32>(
        0.5 * 0.365e-3 * AIR_DEPTH_M * rain_depth,
        local_aerosol_optical_depth * AIR_DEPTH_M / MARITIME_AEROSOL_SCALE_HEIGHT_M
            * smoothstep(HAZE_SUN_HEIGHTS.x, HAZE_SUN_HEIGHTS.y, sun_direction().z),
    );
}

// The share of light that air of these depths sends back. Two-stream, with 1
// less the asymmetry of each kind's scattering: 0.74 for the light that drops
// refract and reflect, 0.772 for maritime aerosol (Hess et al. 1998).
fn air_reflectance(depths: vec2<f32>) -> vec3<f32> {
    let backward = 0.26 * depths.x + 0.228 * depths.y * AEROSOL_SPECTRAL_SCALES;
    return backward / (2.0 + backward);
}

// The air between the camera and a scene in `light`: the light it sends to the
// camera, then the share of the scene's own that it passes. `shares` holds the
// luminances of the lanterns' part of the light, which reaches only the air
// around the boat and stays out, and of the scene. Compromises: one share
// passed stands for all colours, the clear air itself, which would send back
// 0.2% of the light, is left out, and what the air scatters onward from the
// scene arrives as the light's colour at the scene's mean reflectance, which
// turns deep water beside a bright beach slightly mauve in heavy rain. What the
// air sends back is not taken from the light on the scene.
fn air_veil(light: vec3<f32>, shares: vec2<f32>, depths: vec2<f32>) -> vec4<f32> {
    let transmittance = exp(-(depths.x + depths.y));
    let reflectance = air_reflectance(depths);
    let onward = max(1.0 - transmittance - reflectance, vec3<f32>(0.0));
    let scene_reflectance = shares.y / max(dot(light, LUMINANCE_WEIGHTS), 1e-30);
    let far_light = max(light - shares.x * LANTERN_COLOR, vec3<f32>(0.0));
    return vec4<f32>(far_light * (reflectance + scene_reflectance * onward), transmittance);
}

// What the adapting field pools, in the scene's targets. Light is times
// `STORED_ILLUMINATION_SCALE`.
struct IlluminationFragment {
    // The light falling on the terrain, lantern-lit decks included, then the
    // share of its luminance that the air sends back.
    @location(0) light: vec4<f32>,
    // The luminance of the lanterns' part of the light.
    @location(1) lanterns: f32,
    // `air_depths`.
    @location(2) air: vec4<f32>,
};

// `surface_light` is the light `lit_scene_surface` finds at `input`.
fn illumination_fragment(
    input: VertexOutput,
    atmosphere: SurfaceAtmosphereSample,
    surface_light: vec3<f32>,
) -> IlluminationFragment {
    var deck = vec3<f32>(0.0);
    if !NIGHT_TRIAL { deck = lantern_deck_irradiance(input.position.xy); }
    let light = surface_light + deck;
    let luminance = dot(light, LUMINANCE_WEIGHTS);
    let lanterns = lantern_illumination + dot(deck, LUMINANCE_WEIGHTS);
    let depths = air_depths(
        vec2<u32>(input.position.xy),
        input.world_position_m,
        atmosphere.pressure,
    );
    let returned = dot(air_reflectance(depths), LUMINANCE_WEIGHTS)
        * max(1.0 - lanterns / max(luminance, 1e-30), 0.0);
    return IlluminationFragment(
        vec4<f32>(min(light * STORED_ILLUMINATION_SCALE, vec3<f32>(65504.0)), returned),
        min(lanterns * STORED_ILLUMINATION_SCALE, 65504.0),
        vec4<f32>(depths, 0.0, 0.0),
    );
}

// What ground-sky exchange of light needs from a region: the ground's albedo,
// the share of each beam the cumulus field passes, and the sky's reflectance
// from below by its open part, cumulus included, and its canopy.
struct GroundBounceConditions {
    albedo: f32,
    cumulus_beam_transmittance: f32,
    sky_reflectance: vec2<f32>,
};

fn ground_bounce_conditions_from_field(field: vec4<f32>) -> GroundBounceConditions {
    return GroundBounceConditions(field.x, field.y, field.zw);
}

// The conditions at a position, packed as `ground_bounce_conditions_from_field`
// reads them, from the weather that sets the cumulus shadows there.
fn ground_bounce_field(
    position_m: vec2<f32>,
    atmosphere: SurfaceAtmosphereSample,
    weather: CloudWeatherSample,
) -> vec4<f32> {
    let canopy = regional_canopy_conditions(weather);
    let cumulus = cumulus_drivers(weather);
    // Cumulus optical depth as `cumulus_shadow` in clouds.wgsl takes it; keep
    // the two synchronized. At four or more, cumulus pass under 2% of the beam
    // they cover.
    let cumulus_reflectance = cloud_diffuse_reflectance(mix(4.0, 25.0, cumulus.y));
    return vec4<f32>(
        regional_ground_albedo(
            position_m,
            periodic_noise_circle_position(position_m),
            atmosphere,
            weather.rain,
        ),
        1.0 - cumulus.x,
        (1.0 - canopy.sky_fraction) * mix(
            clear_sky_reflectance_from_below(weather.regional),
            cumulus_reflectance,
            cumulus.x,
        ),
        canopy.sky_fraction * cloud_diffuse_reflectance(max(canopy.mean_optical_thickness, 0.0)),
    );
}

// Ground albedo over the kilometres a cloud base overhead sees, from causes
// that vary over that distance. Land takes the island-cluster relief, where
// 0.78 cluster + 0.22 island exceeds `SHORELINE_LAND_DENSITY` for the island
// noise across its range; ice and snow take sea level's climate and weather.
fn regional_ground_albedo(
    position_m: vec2<f32>,
    circle_position: vec4<f32>,
    atmosphere: SurfaceAtmosphereSample,
    rain: f32,
) -> f32 {
    let climate = atmosphere.climate;
    let cluster = terrain_broad_noise(TERRAIN_CLUSTER_NOISE, position_m, circle_position).value;
    let land = smoothstep(
        (SHORELINE_LAND_DENSITY - 0.22) / 0.78,
        (SHORELINE_LAND_DENSITY + 0.22) / 0.78,
        cluster,
    );
    let sea_ice = 1.0 - smoothstep(
        -2.0,
        0.0,
        water_temperature_c_from_climate(climate)
            + maritime_temperature_scale_c(climate) * cluster,
    );
    let land_ice = 1.0 - smoothstep(
        -1.0,
        3.0,
        climate.annual_mean_air_temperature_c + 0.5 * climate.seasonal_temperature_range_c,
    );
    var snow = 0.0;
    if land > 0.0 || EVALUATE_ALL_BRANCHES {
        snow = seasonal_snow_cover_from_fields(
            0.0,
            atmosphere.temperature_anomaly.value,
            atmosphere.water_vapor_g_kg,
            climate,
            rain,
        );
    }
    return mix(
        mix(REGIONAL_ALBEDOS.x, REGIONAL_ALBEDOS.w, sea_ice),
        mix(REGIONAL_ALBEDOS.y, REGIONAL_ALBEDOS.z, max(land_ice, snow)),
        land,
    );
}
