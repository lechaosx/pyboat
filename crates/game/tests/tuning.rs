use std::{
    collections::{HashMap, VecDeque},
    ops::RangeInclusive,
};

use game::{
    AtmospherePrimary, CelestialConditions, ClimateConditions, ClimatePressureBand,
    TidalConditions, celestial_lighting, celestial_lighting_at_height, climate_surface,
    current_500_hpa_air_temperature_c, current_air_temperature_c, derive_weather, moon_phase,
    procedural_atmosphere_primary as procedural_atmosphere_primary_in_world,
    procedural_cloud_cover as procedural_cloud_cover_in_world, procedural_ground_elevation_m,
    procedural_match_environment as procedural_match_environment_in_world,
    procedural_solid_surface_elevation_m as procedural_solid_surface_elevation_m_in_world,
    procedural_terrain_elevation_m as procedural_terrain_elevation_m_in_world,
    procedural_unsheltered_wind_velocity_m_s as procedural_unsheltered_wind_velocity_m_s_in_world,
    procedural_water_depth_m as procedural_water_depth_m_in_world,
    procedural_weather as procedural_weather_in_world, procedural_world_environment,
    rain_rate_mm_h, tide_height_m, weather_climate_conditions,
    world_celestial_conditions as world_celestial_conditions_in_world, world_climate_conditions,
};
use physics::glamx::Vec2 as Vector;
use simulation::WorldGeometry;

/// Seeds of a terrain population. Terrain statistics vary strongly between
/// worlds, so they are measured over a population. Bounds are set from the
/// statistic of the terrain the original thresholds were tuned on (commit
/// 2f3a2fa), measured with the same test code. Occupancy and region shares may
/// change by up to a factor of two, the change that turns sparse islands into a
/// patchwork or into isolated rocks. Relief at the 90th percentile may fall by up
/// to a quarter: these statistics lose about half their value when the relief
/// term they test is removed, so a quarter is about half of that term's
/// amplitude.
fn terrain_population_seeds(count: u64) -> impl Iterator<Item = u64> {
    (0..count).map(|index| 10 + 7_919 * index)
}

fn procedural_atmosphere_primary(
    match_seed: u64,
    tick: u64,
    position_m: Vector,
) -> AtmospherePrimary {
    procedural_atmosphere_primary_in_world(WorldGeometry::default(), match_seed, tick, position_m)
}

fn procedural_cloud_cover(match_seed: u64, tick: u64, position_m: Vector) -> f32 {
    procedural_cloud_cover_in_world(WorldGeometry::default(), match_seed, tick, position_m)
}

fn procedural_match_environment(
    match_seed: u64,
    tick: u64,
    position_m: Vector,
) -> simulation::Environment {
    procedural_match_environment_in_world(
        WorldGeometry::default(),
        match_seed,
        tick,
        position_m.as_dvec2(),
        0.0,
    )
}

fn procedural_solid_surface_elevation_m(
    match_seed: u64,
    position_m: Vector,
    annual_mean_air_temperature_c: f32,
    water_temperature_c: f32,
) -> f32 {
    procedural_solid_surface_elevation_m_in_world(
        WorldGeometry::default(),
        match_seed,
        position_m,
        annual_mean_air_temperature_c,
        water_temperature_c,
    )
}

fn procedural_terrain_elevation_m(match_seed: u64, position_m: Vector) -> f32 {
    procedural_terrain_elevation_m_in_world(WorldGeometry::default(), match_seed, position_m)
}

fn procedural_unsheltered_wind_velocity_m_s(
    match_seed: u64,
    tick: u64,
    position_m: Vector,
) -> Vector {
    procedural_unsheltered_wind_velocity_m_s_in_world(
        WorldGeometry::default(),
        match_seed,
        tick,
        position_m,
    )
}

fn procedural_water_depth_m(match_seed: u64, world_time_seconds: f64, position_m: Vector) -> f32 {
    procedural_water_depth_m_in_world(
        WorldGeometry::default(),
        match_seed,
        world_time_seconds,
        position_m,
    )
}

fn procedural_weather(match_seed: u64, tick: u64, position_m: Vector) -> game::ProceduralWeather {
    procedural_weather_in_world(WorldGeometry::default(), match_seed, tick, position_m)
}

fn world_celestial_conditions(world_time_seconds: f64) -> CelestialConditions {
    world_celestial_conditions_in_world(
        WorldGeometry::default(),
        world_time_seconds,
        Vector::new(12.0, -7.0),
    )
}

/// The weather of `primary` with surface air at `surface_air_temperature_c`,
/// which the climate sets over sea ice.
fn derive_weather_at_surface_temperature(
    mut primary: AtmospherePrimary,
    surface_air_temperature_c: f32,
) -> game::ProceduralWeather {
    primary.surface_air_temperature_anomaly_c = 0.0;
    derive_weather(
        primary,
        ClimateConditions {
            annual_mean_air_temperature_c: surface_air_temperature_c,
            seasonal_temperature_range_c: 0.0,
            diurnal_temperature_range_c: 0.0,
            annual_mean_water_temperature_c: -10.0,
            seasonal_water_temperature_range_c: 0.0,
        },
        CelestialConditions {
            geographic_latitude_degrees: 45.0,
            celestial_latitude_degrees: 45.0,
            season_phase: 0.0,
            day_phase: 0.0,
            lunar_longitude_phase: 0.0,
        },
    )
}

#[test]
fn procedural_wind_is_seeded_and_varies_across_space_and_time() {
    let seed = 0x5eed_u64;
    let position_m = Vector::new(12.0, -7.0);
    let wind = procedural_match_environment(seed, 600, position_m);

    assert_eq!(wind, procedural_match_environment(seed, 600, position_m));
    assert!(wind.true_water_velocity_m_s.length() > 0.01);

    let distant = procedural_match_environment(seed, 600, position_m + Vector::new(64.0, 0.0));
    let later = procedural_match_environment(seed, 4200, position_m);
    let other_seed = procedural_match_environment(seed + 1, 600, position_m);
    assert!((distant.true_wind_velocity_m_s - wind.true_wind_velocity_m_s).length() > 0.01);
    assert!((later.true_wind_velocity_m_s - wind.true_wind_velocity_m_s).length() > 0.01);
    assert!((other_seed.true_wind_velocity_m_s - wind.true_wind_velocity_m_s).length() > 0.01);
}

#[test]
fn procedural_wind_and_currents_are_spatially_and_temporally_coherent() {
    let position_m = Vector::new(12.0, -7.0);
    let mut spatial_change_sum = 0.0;
    // Changes over one tick and over one second.
    let mut wind_change_sums = [0.0; 2];
    let mut current_change_sums = [0.0; 2];
    for sample in 0..512 {
        // Winds a day apart in four worlds.
        let seed = sample % 4;
        let tick = 12_345 + sample * 24 * 60 * 60 * 60;
        let now = procedural_match_environment(seed, tick, position_m);
        let adjacent = procedural_match_environment(seed, tick, position_m + Vector::new(3.0, 0.0));
        spatial_change_sum +=
            (adjacent.true_wind_velocity_m_s - now.true_wind_velocity_m_s).length();
        for (index, step) in [1, 60].into_iter().enumerate() {
            let later = procedural_match_environment(seed, tick + step, position_m);
            wind_change_sums[index] +=
                (later.true_wind_velocity_m_s - now.true_wind_velocity_m_s).length();
            current_change_sums[index] +=
                (later.true_water_velocity_m_s - now.true_water_velocity_m_s).length();
        }
    }
    assert!(spatial_change_sum / 512.0 < 0.75);
    assert!(wind_change_sums[1] / 512.0 < 1.25);
    // A smooth field changes over a tick by about a sixtieth of what it changes
    // over a second; the rest is room for variation within the second.
    for (field, [tick, second]) in [("wind", wind_change_sums), ("current", current_change_sums)] {
        assert!(
            tick < second / 20.0,
            "the {field} changes by {} m/s over a tick and {} m/s over a second",
            tick / 512.0,
            second / 512.0,
        );
    }

    let seed = 0x5eed_u64;
    let mut minimum_speed = f64::MAX;
    let mut maximum_speed: f64 = 0.0;
    for tick in (0..=120 * 60).step_by(60) {
        let speed = procedural_match_environment(seed, tick, position_m)
            .true_wind_velocity_m_s
            .length();
        minimum_speed = minimum_speed.min(speed);
        maximum_speed = maximum_speed.max(speed);
    }
    assert!(maximum_speed - minimum_speed > 1.0);
}

#[test]
fn significant_gusts_require_mean_wind_or_moist_convection() {
    let primary = AtmospherePrimary {
        pressure_hpa: 1018.0,
        pressure_potential_gradient_hpa_per_m: Vector::ZERO,
        synoptic_pressure_potential_gradient_hpa_per_m: Vector::ZERO,
        surface_gust_signal: 1.0,
        surface_air_temperature_anomaly_c: 0.0,
        air_temperature_500_hpa_c: -4.0,
        local_temperature_gradient_c_per_m: Vector::ZERO,
        water_vapor_g_kg: 2.0,
        surface_wind_convergence_per_s: 0.0,
        surface_wind_strain_per_s: 0.0,
        climate_air_temperature_gradient_c_per_m: Vector::ZERO,
        climate_band: Default::default(),
    };

    let weather = derive_weather_at_surface_temperature(primary, 20.0);

    assert!(
        weather.wind_velocity_m_s.length() < 0.05,
        "calm stable air produced {:?} m/s wind",
        weather.wind_velocity_m_s,
    );
}

#[test]
fn mechanical_gusts_follow_and_scale_with_mean_surface_wind() {
    let weak = AtmospherePrimary {
        pressure_hpa: 1013.0,
        pressure_potential_gradient_hpa_per_m: Vector::new(0.0005, 0.0),
        synoptic_pressure_potential_gradient_hpa_per_m: Vector::new(0.0005, 0.0),
        surface_gust_signal: 1.0,
        surface_air_temperature_anomaly_c: 0.0,
        air_temperature_500_hpa_c: -4.0,
        local_temperature_gradient_c_per_m: Vector::ZERO,
        water_vapor_g_kg: 2.0,
        surface_wind_convergence_per_s: 0.0,
        surface_wind_strain_per_s: 0.0,
        climate_air_temperature_gradient_c_per_m: Vector::ZERO,
        climate_band: Default::default(),
    };
    let strong = AtmospherePrimary {
        pressure_potential_gradient_hpa_per_m: 2.0 * weak.pressure_potential_gradient_hpa_per_m,
        synoptic_pressure_potential_gradient_hpa_per_m: 2.0
            * weak.synoptic_pressure_potential_gradient_hpa_per_m,
        ..weak
    };
    let without_pulse = |primary: AtmospherePrimary| AtmospherePrimary {
        surface_gust_signal: 0.0,
        ..primary
    };
    let weak_weather = derive_weather_at_surface_temperature(weak, 20.0);
    let weak_mean = derive_weather_at_surface_temperature(without_pulse(weak), 20.0);
    let strong_weather = derive_weather_at_surface_temperature(strong, 20.0);
    let strong_mean = derive_weather_at_surface_temperature(without_pulse(strong), 20.0);
    let weak_gust = weak_weather.wind_velocity_m_s - weak_mean.wind_velocity_m_s;
    let strong_gust = strong_weather.wind_velocity_m_s - strong_mean.wind_velocity_m_s;

    assert!(weak_gust.dot(weak_mean.wind_velocity_m_s) > 0.0);
    assert!(strong_gust.dot(strong_mean.wind_velocity_m_s) > 0.0);
    assert!(strong_gust.length() > 1.8 * weak_gust.length());
}

#[test]
fn moist_convection_mixes_faster_upper_wind_into_surface_gusts() {
    // Moist, unstable air, which converging surface wind lifts to its
    // condensation level and the same air without that ascent does not.
    let unlifted = AtmospherePrimary {
        pressure_hpa: 995.0,
        pressure_potential_gradient_hpa_per_m: Vector::new(0.0005, 0.0),
        synoptic_pressure_potential_gradient_hpa_per_m: Vector::new(0.0, -0.0015),
        surface_gust_signal: 1.0,
        surface_air_temperature_anomaly_c: 0.0,
        air_temperature_500_hpa_c: -30.0,
        local_temperature_gradient_c_per_m: Vector::ZERO,
        water_vapor_g_kg: 25.0,
        surface_wind_convergence_per_s: 0.0,
        surface_wind_strain_per_s: 0.0,
        climate_air_temperature_gradient_c_per_m: Vector::ZERO,
        climate_band: Default::default(),
    };
    let convective = AtmospherePrimary {
        surface_wind_convergence_per_s: 0.01,
        ..unlifted
    };
    let without_pulse = |primary: AtmospherePrimary| AtmospherePrimary {
        surface_gust_signal: 0.0,
        ..primary
    };
    let unlifted_weather = derive_weather_at_surface_temperature(unlifted, 30.0);
    let unlifted_mean = derive_weather_at_surface_temperature(without_pulse(unlifted), 30.0);
    let convective_weather = derive_weather_at_surface_temperature(convective, 30.0);
    let convective_mean = derive_weather_at_surface_temperature(without_pulse(convective), 30.0);
    let unlifted_gust = unlifted_weather.wind_velocity_m_s - unlifted_mean.wind_velocity_m_s;
    let convective_gust = convective_weather.wind_velocity_m_s - convective_mean.wind_velocity_m_s;

    assert!(convective_gust.length() > unlifted_gust.length());
    let upper_direction = convective_weather.upper_wind_velocity_m_s.normalize();
    assert!(
        convective_gust.dot(upper_direction) > unlifted_gust.dot(upper_direction),
        "convective gust {convective_gust:?} did not add momentum from upper wind {:?}",
        convective_weather.upper_wind_velocity_m_s,
    );
}

/// The condensation level that moist convection needs air lifted to is the
/// dew point's, over water on both sides of freezing, so convective gusts of
/// air lifted partway to it change no faster across 0 °C than beside it.
#[test]
fn convective_gusts_change_continuously_through_freezing() {
    // Unstable air at about 70% humidity, lifted about a third of a kilometre
    // under a faster upper wind.
    let primary = AtmospherePrimary {
        pressure_hpa: 995.0,
        pressure_potential_gradient_hpa_per_m: Vector::new(0.0005, 0.0),
        synoptic_pressure_potential_gradient_hpa_per_m: Vector::new(0.0, -0.0015),
        surface_gust_signal: 1.0,
        surface_air_temperature_anomaly_c: 0.0,
        air_temperature_500_hpa_c: -40.0,
        local_temperature_gradient_c_per_m: Vector::ZERO,
        water_vapor_g_kg: 2.6,
        surface_wind_convergence_per_s: 0.001,
        surface_wind_strain_per_s: 0.003,
        climate_air_temperature_gradient_c_per_m: Vector::ZERO,
        climate_band: Default::default(),
    };
    let gust = |surface_air_temperature_c| {
        derive_weather_at_surface_temperature(primary, surface_air_temperature_c)
            .surface_gust_velocity_m_s
            .length()
    };
    let [colder, below, above, warmer] = [-0.03, -0.01, 0.01, 0.03].map(gust);
    let lifted = derive_weather_at_surface_temperature(primary, 0.0);
    assert!(
        (100.0..500.0).contains(&lifted.ascent_m),
        "ascent {} m",
        lifted.ascent_m
    );
    let across = (above - below).abs();
    let beside = (below - colder).abs().max((warmer - above).abs());

    assert!(
        across <= beside,
        "gusts {colder}, {below}, {above}, {warmer} m/s change by {across} across freezing"
    );
}

#[test]
fn surface_gust_activity_varies_between_weather_regions() {
    let world = WorldGeometry::default();
    let mut minimum_rms = f32::MAX;
    let mut maximum_rms = 0.0_f32;

    for region_y in 0..4 {
        for region_x in 0..8 {
            let center = Vector::new(
                (region_x as f32 / 8.0 - 0.4375) * (world.width_m() as f32),
                (region_y as f32 / 4.0 - 0.375) * (world.height_m() as f32),
            );
            let mut square_speed_sum = 0.0;
            for sample_y in 0..16 {
                for sample_x in 0..16 {
                    let offset = Vector::new(
                        (sample_x as f32 - 7.5) * 64.0,
                        (sample_y as f32 - 7.5) * 64.0,
                    );
                    let gust = procedural_weather_in_world(world, 0x5eed, 12_345, center + offset)
                        .surface_gust_velocity_m_s;
                    square_speed_sum += gust.length_squared();
                }
            }
            let rms = (square_speed_sum / 256.0).sqrt();
            minimum_rms = minimum_rms.min(rms);
            maximum_rms = maximum_rms.max(rms);
        }
    }

    assert!(
        maximum_rms > 1.5 * minimum_rms,
        "regional gust RMS range was {minimum_rms}..{maximum_rms} m/s",
    );
}

#[test]
fn resolved_pressure_is_dominated_by_broad_structure() {
    let world = WorldGeometry::default();
    let position_m = Vector::new(12.0, 0.25 * (world.height_m() as f32));
    let mut anomaly_square_sum = 0.0;
    let mut local_difference_square_sum = 0.0;

    for seed in 0..4_096 {
        let pressure_hpa =
            procedural_atmosphere_primary_in_world(world, seed, 12_345, position_m).pressure_hpa;
        let nearby_pressure_hpa = procedural_atmosphere_primary_in_world(
            world,
            seed,
            12_345,
            position_m + Vector::new(128.0, 0.0),
        )
        .pressure_hpa;
        anomaly_square_sum += (pressure_hpa - 1013.25).powi(2);
        local_difference_square_sum += (nearby_pressure_hpa - pressure_hpa).powi(2);
    }

    let anomaly_rms_hpa = (anomaly_square_sum / 4_096.0).sqrt();
    let local_difference_rms_hpa = (local_difference_square_sum / 4_096.0).sqrt();
    assert!(anomaly_rms_hpa > 0.5, "pressure RMS {anomaly_rms_hpa} hPa");
    assert!(
        local_difference_rms_hpa < 0.15 * anomaly_rms_hpa,
        "128 m pressure difference RMS {local_difference_rms_hpa} hPa vs anomaly RMS {anomaly_rms_hpa} hPa",
    );
}

/// Coriolis grows with latitude, so the same wind needs a steeper pressure
/// gradient poleward: sea-level pressure spreads several times wider in the
/// storm tracks than in the tropics, enough for lows below 980 hPa.
#[test]
fn sea_level_pressure_spreads_more_in_the_storm_tracks_than_in_the_tropics() {
    let world = WorldGeometry::default();
    let deviation_and_deepest = |latitudes_degrees: [f32; 4]| {
        let mut pressures_hpa = Vec::new();
        for seed in 0..32 {
            for tick in [0, 7_654_321, 15_308_642, 22_962_963] {
                for latitude_degrees in latitudes_degrees {
                    let y = latitude_degrees / 180.0 * (world.height_m() as f32);
                    for x_index in 0..16 {
                        let x = (x_index as f32 / 16.0 - 0.5) * (world.width_m() as f32);
                        pressures_hpa.push(
                            procedural_atmosphere_primary_in_world(
                                world,
                                seed,
                                tick,
                                Vector::new(x, y),
                            )
                            .pressure_hpa,
                        );
                    }
                }
            }
        }
        let count = pressures_hpa.len() as f32;
        let mean = pressures_hpa.iter().sum::<f32>() / count;
        let variance = pressures_hpa
            .iter()
            .map(|pressure| (pressure - mean).powi(2))
            .sum::<f32>()
            / count;
        (
            variance.sqrt(),
            pressures_hpa.into_iter().fold(f32::INFINITY, f32::min),
        )
    };
    let (tropical_deviation_hpa, _) = deviation_and_deepest([-7.5, -2.5, 2.5, 7.5]);
    let (storm_track_deviation_hpa, storm_track_deepest_hpa) =
        deviation_and_deepest([-55.0, -45.0, 45.0, 55.0]);

    assert!(
        (1.5..4.0).contains(&tropical_deviation_hpa),
        "tropical pressure standard deviation {tropical_deviation_hpa} hPa",
    );
    assert!(
        storm_track_deviation_hpa > 2.5 * tropical_deviation_hpa,
        "storm-track pressure standard deviation {storm_track_deviation_hpa} hPa against \
         {tropical_deviation_hpa} hPa in the tropics",
    );
    assert!(
        storm_track_deepest_hpa < 980.0,
        "deepest storm-track pressure {storm_track_deepest_hpa} hPa",
    );
}

/// Pressure systems strengthen in each hemisphere's winter and weaken in its
/// summer. At 2011–2020 MERRA-2 open-ocean points between 40° and 70°,
/// sea-level pressure varies 1.6 to 2.0 times as much over 2–6 days in
/// December to February as in June to August, northern seasons with the
/// southern shifted by half a year; at these latitudes the world's pressure
/// varies about 2.0 times as much over those months. Over 24 sets of seeds,
/// the ratio this test takes, of January to March against July to September,
/// has a standard deviation of 0.09 about 1.85 at each latitude.
#[test]
fn storm_track_pressure_varies_more_in_winter() {
    let geometry = WorldGeometry::default();
    let latitudes_degrees = [45.0, 55.0, -45.0, -55.0];
    // Sums of pressure, of its square, and counts by latitude and quarter of
    // the local year from January.
    let mut sums = [[(0.0_f64, 0.0_f64, 0_usize); 4]; 4];
    for case in 0..2048_u64 {
        let seed = 0x5707_3a1e_u64.wrapping_add(case * 0x9e37_79b9);
        let world_time_seconds = (case as f64 + 0.5) / 2048.0 * 365.0 * 86_400.0;
        let tick = (world_time_seconds * simulation::TICKS_PER_SECOND as f64) as u64;
        for (latitude_degrees, latitude_sums) in latitudes_degrees.into_iter().zip(&mut sums) {
            let y_m = latitude_degrees / 180.0 * (geometry.height_m() as f32);
            for x in 0..16 {
                let position_m =
                    Vector::new((x as f32 / 16.0 - 0.5) * (geometry.width_m() as f32), y_m);
                let season_phase =
                    world_celestial_conditions_in_world(geometry, world_time_seconds, position_m)
                        .season_phase;
                // Phase 0.25 is the March equinox, day 79.
                let local_phase = season_phase + if latitude_degrees < 0.0 { 0.5 } else { 0.0 };
                let quarter =
                    ((local_phase - 0.25 + 79.0 / 365.0).rem_euclid(1.0) * 4.0) as usize % 4;
                let pressure_hpa = f64::from(
                    procedural_atmosphere_primary_in_world(geometry, seed, tick, position_m)
                        .pressure_hpa,
                );
                let cell = &mut latitude_sums[quarter];
                cell.0 += pressure_hpa;
                cell.1 += pressure_hpa * pressure_hpa;
                cell.2 += 1;
            }
        }
    }
    for (latitude_degrees, latitude_sums) in latitudes_degrees.into_iter().zip(sums) {
        let [winter, _, summer, _] = latitude_sums.map(|(sum, square_sum, count)| {
            let mean = sum / count as f64;
            square_sum / count as f64 - mean * mean
        });
        assert!(
            (1.5..=2.3).contains(&(winter / summer)),
            "at {latitude_degrees}°, pressure variance {winter} hPa² in winter and {summer} hPa² \
             in summer",
        );
    }
}

#[test]
fn procedural_wind_has_a_local_prevailing_direction_without_a_worldwide_one() {
    let position_m = Vector::new(12.0, -7.0);
    let mut local_alignment_sum = 0.0;
    let mut regional_alignment_sum = 0.0;
    let mut local_samples = 0;
    let mut regional_samples = 0;

    for seed in 0..4_096 {
        let wind = procedural_unsheltered_wind_velocity_m_s(seed, 12_345, position_m);
        let local = procedural_unsheltered_wind_velocity_m_s(
            seed,
            12_345,
            position_m + Vector::new(128.0, 0.0),
        );
        let regional = procedural_unsheltered_wind_velocity_m_s(
            seed,
            12_345,
            position_m + Vector::new(32_000.0, 0.0),
        );
        if wind.length() >= 3.0 && local.length() >= 3.0 {
            local_alignment_sum += wind.normalize().dot(local.normalize());
            local_samples += 1;
        }
        if wind.length() >= 3.0 && regional.length() >= 3.0 {
            regional_alignment_sum += wind.normalize().dot(regional.normalize());
            regional_samples += 1;
        }
    }

    assert!(local_samples > 3_200, "local samples {local_samples}");
    assert!(
        regional_samples > 3_000,
        "regional samples {regional_samples}"
    );
    assert!(local_alignment_sum / local_samples as f32 > 0.85);
    assert!((regional_alignment_sum / regional_samples as f32).abs() < 0.25);
}

#[test]
fn one_world_contains_distinct_coherent_wind_systems() {
    let world = WorldGeometry::default();
    let mut direction_bins = [false; 8];
    let mut velocity_sum = Vector::ZERO;
    let mut speed_sum = 0.0;
    let mut minimum_speed = f32::MAX;
    let mut maximum_speed = 0.0_f32;
    let mut neighboring_alignment_sum = 0.0;
    let mut neighboring_alignment_count = 0;

    for y in 0..16 {
        for x in 0..16 {
            let position_m = Vector::new(
                (x as f32 / 16.0 - 0.5) * (world.width_m() as f32),
                (y as f32 / 16.0 - 0.5) * (world.height_m() as f32),
            );
            let wind = procedural_unsheltered_wind_velocity_m_s_in_world(
                world, 0x5eed, 12_345, position_m,
            );
            let speed = wind.length();
            velocity_sum += wind;
            speed_sum += speed;
            minimum_speed = minimum_speed.min(speed);
            maximum_speed = maximum_speed.max(speed);
            if speed >= 2.0 {
                let angle = wind.y.atan2(wind.x).rem_euclid(std::f32::consts::TAU);
                let bin = (8.0 * angle / std::f32::consts::TAU).floor() as usize % 8;
                direction_bins[bin] = true;

                let neighboring = procedural_unsheltered_wind_velocity_m_s_in_world(
                    world,
                    0x5eed,
                    12_345,
                    position_m + Vector::new(128.0, 0.0),
                );
                if neighboring.length() >= 2.0 {
                    neighboring_alignment_sum += wind.normalize().dot(neighboring.normalize());
                    neighboring_alignment_count += 1;
                }
            }
        }
    }

    assert!(
        direction_bins
            .into_iter()
            .filter(|occupied| *occupied)
            .count()
            >= 6
    );
    assert!(
        maximum_speed - minimum_speed > 12.0,
        "speed range was {}",
        maximum_speed - minimum_speed,
    );
    assert!(velocity_sum.length() < 0.35 * speed_sum);
    assert!(neighboring_alignment_count > 192);
    assert!(
        neighboring_alignment_sum / neighboring_alignment_count as f32 > 0.5,
        "128 m alignment was {}",
        neighboring_alignment_sum / neighboring_alignment_count as f32,
    );
}

#[test]
fn procedural_cloud_cover_is_seeded_and_continuous_in_spacetime() {
    let position_m = Vector::new(12.0, -7.0);
    let mut nearby_change = 0.0;
    let mut one_second_change = 0.0;
    let mut distant_change = 0.0;
    let mut one_minute_change = 0.0;
    let mut other_seed_change = 0.0;

    for seed in 0..512 {
        let cover = procedural_cloud_cover(seed, 12_345, position_m);
        assert_eq!(cover, procedural_cloud_cover(seed, 12_345, position_m));
        assert!((0.0..=1.0).contains(&cover));
        nearby_change += (procedural_cloud_cover(seed, 12_345, position_m + Vector::new(1.0, 0.0))
            - cover)
            .abs();
        one_second_change += (procedural_cloud_cover(seed, 12_405, position_m) - cover).abs();
        distant_change +=
            (procedural_cloud_cover(seed, 12_345, position_m + Vector::new(8_192.0, 0.0)) - cover)
                .abs();
        one_minute_change += (procedural_cloud_cover(seed, 15_945, position_m) - cover).abs();
        other_seed_change +=
            (procedural_cloud_cover(seed + 10_000, 12_345, position_m) - cover).abs();
    }

    assert!(nearby_change / 512.0 < 0.02);
    assert!(one_second_change / 512.0 < 0.1);
    assert!(
        distant_change / 512.0 > 0.1,
        "mean distant density change was {}",
        distant_change / 512.0
    );
    assert!(
        one_minute_change / 512.0 > 0.03,
        "mean one-minute density change was {}",
        one_minute_change / 512.0
    );
    assert!(other_seed_change / 512.0 > 0.1);
}

/// Weather over a population of worlds, each sampled across its whole surface
/// at a different time, judged against observed oceans. CloudSat sees
/// precipitation over the oceans 10.9% of the time, most often under the
/// intertropical convergence zone and the midlatitude storm tracks and least
/// often under the subtropical highs between them (Ellis et al. 2009, Geophys.
/// Res. Lett. 36), and heavy rain takes about a twentieth of precipitating
/// time (Kay et al. 2018, J. Geophys. Res. Atmos. 123). Bands allow a factor
/// of two on rain's shares.
///
/// CALIPSO-GOCCP v3.1.2's 2006–2018 monthly climatology puts ocean low cloud
/// (below 3.2 km) at 0.30, 0.36, 0.40, 0.44, 0.53, 0.58 and 0.57 in the 10°
/// bands from the equator to 70°, the hemispheres averaged; the months
/// sampled here, January to May, are opposite seasons in the two. Bands allow
/// 0.08, the largest difference between GOCCP's and ERA5's 1991–2020 ice-free
/// ocean low cloud in any of these bands, widened by three times the
/// population's sampling spread: between sixteen disjoint 64-world blocks of
/// seeds, each band's mean cover has a standard deviation of at most 0.01.
///
/// Surface relative humidity over the oceans averages 0.75 to 0.80 (Dai 2006,
/// J. Climate 19). In 2011–2020 MERRA-2 hourly values at open-ocean points it
/// averages 0.85 pooled over 10° bands, with a standard deviation of 0.09, and
/// rises from 0.79 within 30° of the equator to 0.91 poleward of 60°. Bands
/// allow twice that spread and half of that rise.
#[test]
fn procedural_weather_population_rains_and_clouds_as_often_as_observed_oceans() {
    // COSP's CloudSat simulator flags rain as heavy where the radar's two-way
    // attenuation exceeds 40 dB (quickbeam.F90 in CFMIP/COSPv2.0). Rain at
    // 94 GHz attenuates by 1.32 R^0.686 dB/km for R in mm/h (ITU-R P.838-3),
    // so through rain below a tropical freezing level of about 5 km that is
    // about 5 mm/h; a 3 km column puts it near 11 mm/h.
    const HEAVY_RAIN_MM_H: f32 = 5.0;
    let geometry = WorldGeometry::default();
    const OBSERVED_LOW_CLOUD_BY_BAND: [f32; 7] = [0.30, 0.36, 0.40, 0.44, 0.53, 0.58, 0.57];
    let (mut raining, mut heavy, mut samples) = (0, 0, 0);
    // Low cover and sample count in each 10° band.
    let mut bands = [(0.0, 0); 9];
    let (mut humidity, mut humidity_squared) = (0.0, 0.0);
    // Raining count, relative humidity and sample count under the convergence
    // zone, the subtropics, the midlatitudes and the polar latitudes.
    let mut belts = [(0, 0.0, 0); 4];
    for case in 0..64_u64 {
        let seed = 0x5eed_cafe_dead_beef_u64.wrapping_add(case * 0x9e37_79b9);
        for y in 0..36 {
            let y_m = ((y as f32 + 0.5) / 36.0 - 0.5) * (geometry.height_m() as f32);
            let latitude = geometry.latitude_degrees(f64::from(y_m)).abs();
            let belt = match latitude {
                latitude if latitude < 10.0 => 0,
                latitude if latitude < 30.0 => 1,
                latitude if latitude < 60.0 => 2,
                _ => 3,
            };
            let band = ((latitude / 10.0) as usize).min(8);
            for x in 0..16 {
                let weather = procedural_weather_in_world(
                    geometry,
                    seed,
                    case * 9_876_543,
                    Vector::new((x as f32 / 16.0 - 0.5) * (geometry.width_m() as f32), y_m),
                );
                let rains = weather.rain_intensity > 0.0;
                bands[band].0 += weather.cloudiness;
                bands[band].1 += 1;
                raining += usize::from(rains);
                heavy += usize::from(rain_rate_mm_h(weather.rain_intensity) >= HEAVY_RAIN_MM_H);
                humidity += weather.relative_humidity;
                humidity_squared += weather.relative_humidity * weather.relative_humidity;
                samples += 1;
                belts[belt].0 += usize::from(rains);
                belts[belt].1 += weather.relative_humidity;
                belts[belt].2 += 1;
            }
        }
    }
    let share = |count: usize| count as f32 / samples as f32;
    let heavy_share = heavy as f32 / raining as f32;
    let mean_humidity = humidity / samples as f32;
    let humidity_deviation =
        (humidity_squared / samples as f32 - mean_humidity * mean_humidity).sqrt();
    let [convergence_zone, subtropics, midlatitudes, _] =
        belts.map(|(raining, _, samples)| raining as f32 / samples as f32);
    let tropical_humidity = (belts[0].1 + belts[1].1) / (belts[0].2 + belts[1].2) as f32;
    let polar_humidity = belts[3].1 / belts[3].2 as f32;

    assert!(
        (0.055..=0.22).contains(&share(raining)),
        "raining {}",
        share(raining)
    );
    assert!(
        (0.025..=0.10).contains(&heavy_share),
        "heavy share of rain {heavy_share}"
    );
    for (band, observed) in OBSERVED_LOW_CLOUD_BY_BAND.into_iter().enumerate() {
        let cover = bands[band].0 / bands[band].1 as f32;
        assert!(
            (cover - observed).abs() <= 0.11,
            "low cover {cover} at {}–{}°, observed {observed}",
            10 * band,
            10 * band + 10,
        );
    }
    assert!(
        subtropics < convergence_zone && subtropics < midlatitudes,
        "raining {convergence_zone} under the convergence zone, {subtropics} in the \
         subtropics and {midlatitudes} in the midlatitudes"
    );
    assert!(
        (0.75..=0.95).contains(&mean_humidity),
        "mean relative humidity {mean_humidity}"
    );
    assert!(
        humidity_deviation < 0.18,
        "relative humidity's standard deviation {humidity_deviation}"
    );
    assert!(
        polar_humidity > tropical_humidity + 0.06,
        "relative humidity {tropical_humidity} within 30° and {polar_humidity} poleward of 60°"
    );
}

/// Over the oceans, drizzle falls most often between midnight and early
/// morning, and the daily harmonic of its frequency has an amplitude of about
/// 20–30% of its daily mean; that of nonshowery precipitation is at most a fifth
/// (Dai 2001, J. Climate 14, from 1975–1997 three-hourly ship reports). A
/// harmonic of 30% peaking within one of two opposite six-hour windows moves
/// their means 0.30 · sin(π/4) / (π/4) ≈ 27% from their joint mean. Over a
/// population of worlds, each sampled across its surface at a different time of
/// year, rain's shares of the hours from midnight to 06 h and from noon to 18 h
/// local solar time depart from their mean by less than that.
#[test]
fn rain_at_sea_varies_less_through_the_day_than_observed() {
    let geometry = WorldGeometry::default();
    // Raining count and sample count from 00 to 06 h and from 12 to 18 h.
    let mut windows = [(0, 0); 2];
    for case in 0..128_u64 {
        let seed = 0x5eed_cafe_dead_beef_u64.wrapping_add(case * 0x9e37_79b9);
        // A 128th of a year and an hour apart.
        let tick = case * 14_998_500;
        for y in 0..36 {
            let y_m = ((y as f32 + 0.5) / 36.0 - 0.5) * (geometry.height_m() as f32);
            for x in 0..32 {
                let position_m =
                    Vector::new((x as f32 / 32.0 - 0.5) * (geometry.width_m() as f32), y_m);
                let hour = 24.0
                    * world_celestial_conditions_in_world(
                        geometry,
                        tick as f64 / simulation::TICKS_PER_SECOND as f64,
                        position_m,
                    )
                    .day_phase;
                let window = match hour {
                    hour if hour < 6.0 => 0,
                    hour if (12.0..18.0).contains(&hour) => 1,
                    _ => continue,
                };
                let weather = procedural_weather_in_world(geometry, seed, tick, position_m);
                windows[window].0 += usize::from(weather.rain_intensity > 0.0);
                windows[window].1 += 1;
            }
        }
    }
    let [early_morning, afternoon] =
        windows.map(|(raining, samples)| raining as f32 / samples as f32);
    assert!(
        (early_morning - afternoon).abs() < 0.27 * (early_morning + afternoon),
        "raining {early_morning} from 00 to 06 h and {afternoon} from 12 to 18 h"
    );
}

/// Where the weather population of
/// `procedural_weather_population_rains_and_clouds_as_often_as_observed_oceans`
/// rains, its rain rate follows the lognormal that Kedem and Chiu (1987, Proc.
/// Natl. Acad. Sci. 84) fit to GATE's tropical Atlantic rain rates: median
/// 0.24 mm/h, and a standard deviation of its logarithm of 1.90. Bands allow
/// a factor of 1.5 on the median and a fifth of the spread. Dry weather has
/// no rain rate.
#[test]
fn procedural_rain_rates_follow_observed_ocean_rain_rates() {
    let geometry = WorldGeometry::default();
    let mut logarithms = Vec::new();
    for case in 0..64_u64 {
        let seed = 0x5eed_cafe_dead_beef_u64.wrapping_add(case * 0x9e37_79b9);
        for y in 0..36 {
            let y_m = ((y as f32 + 0.5) / 36.0 - 0.5) * (geometry.height_m() as f32);
            for x in 0..16 {
                let weather = procedural_weather_in_world(
                    geometry,
                    seed,
                    case * 9_876_543,
                    Vector::new((x as f32 / 16.0 - 0.5) * (geometry.width_m() as f32), y_m),
                );
                let rate_mm_h = rain_rate_mm_h(weather.rain_intensity);
                if weather.rain_intensity > 0.0 {
                    logarithms.push(rate_mm_h.ln());
                } else {
                    assert_eq!(rate_mm_h, 0.0, "rain rate without rain");
                }
            }
        }
    }
    logarithms.sort_by(f32::total_cmp);
    let median_mm_h = logarithms[logarithms.len() / 2].exp();
    let mean = logarithms.iter().sum::<f32>() / logarithms.len() as f32;
    let deviation = (logarithms
        .iter()
        .map(|value| (value - mean).powi(2))
        .sum::<f32>()
        / logarithms.len() as f32)
        .sqrt();
    assert!(
        (0.16..=0.36).contains(&median_mm_h),
        "median rain rate {median_mm_h} mm/h"
    );
    assert!(
        (1.52..=2.28).contains(&deviation),
        "standard deviation of the rain rate's logarithm {deviation}"
    );
}

/// Rain rate stays at its top fitted quantile's, about 100 mm/h, for any rain
/// index beyond the population's, rather than growing without bound.
#[test]
fn rain_rate_stays_within_the_fitted_quantiles() {
    let top_mm_h = rain_rate_mm_h(0.95);
    for index in [0.96, 0.98, 1.0] {
        let rate_mm_h = rain_rate_mm_h(index);
        assert!(
            rate_mm_h.is_finite() && rate_mm_h <= top_mm_h,
            "rain rate {rate_mm_h} mm/h at index {index}, {top_mm_h} mm/h at 0.95"
        );
    }
}

#[test]
fn pressure_gradient_drives_nearly_isobaric_surface_wind() {
    let primary = AtmospherePrimary {
        pressure_hpa: 1000.0,
        pressure_potential_gradient_hpa_per_m: Vector::new(0.001, 0.0),
        synoptic_pressure_potential_gradient_hpa_per_m: Vector::new(0.001, 0.0),
        surface_gust_signal: 0.0,
        surface_air_temperature_anomaly_c: 0.0,
        air_temperature_500_hpa_c: -15.0,
        local_temperature_gradient_c_per_m: Vector::ZERO,
        water_vapor_g_kg: 8.0,
        surface_wind_convergence_per_s: 0.0,
        surface_wind_strain_per_s: 0.0,
        climate_air_temperature_gradient_c_per_m: Vector::ZERO,
        climate_band: Default::default(),
    };

    let wind = derive_weather_at_surface_temperature(primary, 20.0).wind_velocity_m_s;

    assert!(wind.y > 5.0, "surface wind was {wind:?}");
    assert!(
        wind.x < 0.0,
        "surface wind did not cross toward low pressure: {wind:?}"
    );
    assert!(
        wind.x.abs() < wind.y * 0.2,
        "surface wind was not nearly isobaric: {wind:?}"
    );
}

#[test]
fn coriolis_reverses_pressure_driven_circulation_between_hemispheres() {
    let primary = AtmospherePrimary {
        pressure_hpa: 1000.0,
        pressure_potential_gradient_hpa_per_m: Vector::new(0.001, 0.0),
        synoptic_pressure_potential_gradient_hpa_per_m: Vector::new(0.001, 0.0),
        surface_gust_signal: 0.0,
        surface_air_temperature_anomaly_c: 0.0,
        air_temperature_500_hpa_c: -15.0,
        local_temperature_gradient_c_per_m: Vector::ZERO,
        water_vapor_g_kg: 8.0,
        surface_wind_convergence_per_s: 0.0,
        surface_wind_strain_per_s: 0.0,
        climate_air_temperature_gradient_c_per_m: Vector::ZERO,
        climate_band: Default::default(),
    };
    let climate = ClimateConditions {
        annual_mean_air_temperature_c: 20.0,
        seasonal_temperature_range_c: 0.0,
        diurnal_temperature_range_c: 0.0,
        annual_mean_water_temperature_c: 20.0,
        seasonal_water_temperature_range_c: 0.0,
    };
    let wind_at = |latitude| {
        derive_weather(
            primary,
            climate,
            CelestialConditions {
                geographic_latitude_degrees: latitude,
                celestial_latitude_degrees: latitude,
                season_phase: 0.0,
                day_phase: 0.0,
                lunar_longitude_phase: 0.0,
            },
        )
        .wind_velocity_m_s
    };

    let north = wind_at(45.0);
    let equator = wind_at(0.0);
    let south = wind_at(-45.0);

    assert!(north.y > 5.0, "northern wind was {north:?}");
    assert!(south.y < -5.0, "southern wind was {south:?}");
    assert!(equator.x < -5.0, "equatorial wind was {equator:?}");
    assert!((north.length() - south.length()).abs() < 1.0e-5);
    assert!((north.length() - equator.length()).abs() < 1.0e-5);
}

#[test]
fn pressure_driven_turning_weakens_continuously_from_the_equator_to_the_poles() {
    let primary = AtmospherePrimary {
        pressure_hpa: 1000.0,
        pressure_potential_gradient_hpa_per_m: Vector::new(0.001, 0.0),
        synoptic_pressure_potential_gradient_hpa_per_m: Vector::new(0.001, 0.0),
        surface_gust_signal: 0.0,
        surface_air_temperature_anomaly_c: 0.0,
        air_temperature_500_hpa_c: -15.0,
        local_temperature_gradient_c_per_m: Vector::ZERO,
        water_vapor_g_kg: 8.0,
        surface_wind_convergence_per_s: 0.0,
        surface_wind_strain_per_s: 0.0,
        climate_air_temperature_gradient_c_per_m: Vector::ZERO,
        climate_band: Default::default(),
    };
    let climate = ClimateConditions {
        annual_mean_air_temperature_c: 20.0,
        seasonal_temperature_range_c: 0.0,
        diurnal_temperature_range_c: 0.0,
        annual_mean_water_temperature_c: 20.0,
        seasonal_water_temperature_range_c: 0.0,
    };
    // Low pressure lies to the west, so the westward component is the share of
    // the wind that crosses the north-south isobars.
    let cross_isobar_degrees = |latitude: f32| {
        let wind = derive_weather(
            primary,
            climate,
            CelestialConditions {
                geographic_latitude_degrees: latitude,
                celestial_latitude_degrees: latitude,
                season_phase: 0.0,
                day_phase: 0.0,
                lunar_longitude_phase: 0.0,
            },
        )
        .wind_velocity_m_s;
        (-wind.x).atan2(wind.y.abs()).to_degrees()
    };

    let angles = [0.0, 1.0, 5.0, 10.0, 20.0, 40.0, 70.0].map(cross_isobar_degrees);

    assert!(
        angles.windows(2).all(|pair| pair[0] > pair[1]),
        "cross-isobar angles at 0°, 1°, 5°, 10°, 20°, 40° and 70°: {angles:?}"
    );
}

#[test]
fn horizontal_temperature_gradient_produces_vertical_wind_shear() {
    let calm_aloft = AtmospherePrimary {
        pressure_hpa: 1000.0,
        pressure_potential_gradient_hpa_per_m: Vector::new(0.0008, 0.0),
        synoptic_pressure_potential_gradient_hpa_per_m: Vector::new(0.0008, 0.0),
        surface_gust_signal: 0.0,
        surface_air_temperature_anomaly_c: 0.0,
        air_temperature_500_hpa_c: -15.0,
        local_temperature_gradient_c_per_m: Vector::ZERO,
        water_vapor_g_kg: 10.0,
        surface_wind_convergence_per_s: 0.0,
        surface_wind_strain_per_s: 0.0,
        climate_air_temperature_gradient_c_per_m: Vector::ZERO,
        climate_band: Default::default(),
    };
    let sheared = AtmospherePrimary {
        local_temperature_gradient_c_per_m: Vector::new(0.0004, 0.0),
        ..calm_aloft
    };

    let calm_weather = derive_weather_at_surface_temperature(calm_aloft, 24.0);
    let sheared_weather = derive_weather_at_surface_temperature(sheared, 24.0);

    assert_eq!(
        calm_weather.wind_velocity_m_s,
        sheared_weather.wind_velocity_m_s
    );
    assert!(
        (sheared_weather.upper_wind_velocity_m_s - calm_weather.upper_wind_velocity_m_s).length()
            > 0.3
    );
    assert_eq!(
        sheared_weather.wind_shear_m_s,
        sheared_weather.upper_wind_velocity_m_s - sheared_weather.wind_velocity_m_s
    );
}

#[test]
fn moisture_increases_humidity_clouds_and_rain_without_overriding_the_result() {
    let dry = AtmospherePrimary {
        pressure_hpa: 990.0,
        pressure_potential_gradient_hpa_per_m: Vector::new(0.0012, 0.0),
        synoptic_pressure_potential_gradient_hpa_per_m: Vector::new(0.001, 0.0),
        surface_gust_signal: 0.0,
        surface_air_temperature_anomaly_c: 0.0,
        air_temperature_500_hpa_c: -20.0,
        local_temperature_gradient_c_per_m: Vector::new(0.0003, 0.0),
        water_vapor_g_kg: 4.0,
        surface_wind_convergence_per_s: 0.0,
        surface_wind_strain_per_s: 0.0,
        climate_air_temperature_gradient_c_per_m: Vector::ZERO,
        climate_band: Default::default(),
    };
    let moist = AtmospherePrimary {
        water_vapor_g_kg: 28.0,
        ..dry
    };

    let dry_weather = derive_weather_at_surface_temperature(dry, 28.0);
    let moist_weather = derive_weather_at_surface_temperature(moist, 28.0);

    assert!(moist_weather.relative_humidity > dry_weather.relative_humidity);
    assert!(moist_weather.cloudiness > dry_weather.cloudiness);
    assert!(moist_weather.rain_intensity > dry_weather.rain_intensity);
}

/// Air at 20 °C whose surface wind strongly and purely diverges (`forced` false)
/// or converges (`forced` true), displacing it by the boundary layer's depth,
/// holding `total_water_g_kg`.
fn low_cloud_weather(forced: bool, total_water_g_kg: f32) -> game::ProceduralWeather {
    low_cloud_weather_at(forced, total_water_g_kg, 20.0)
}

/// `low_cloud_weather` with surface air at `surface_air_temperature_c`.
fn low_cloud_weather_at(
    forced: bool,
    total_water_g_kg: f32,
    surface_air_temperature_c: f32,
) -> game::ProceduralWeather {
    let primary = if forced {
        AtmospherePrimary {
            pressure_hpa: 985.0,
            pressure_potential_gradient_hpa_per_m: Vector::new(0.002, 0.0),
            synoptic_pressure_potential_gradient_hpa_per_m: Vector::new(0.001, 0.0),
            surface_gust_signal: 0.0,
            surface_air_temperature_anomaly_c: 0.0,
            air_temperature_500_hpa_c: -15.0,
            local_temperature_gradient_c_per_m: Vector::new(0.0006, 0.0),
            water_vapor_g_kg: total_water_g_kg,
            surface_wind_convergence_per_s: 1.0,
            surface_wind_strain_per_s: 0.0,
            climate_air_temperature_gradient_c_per_m: Vector::ZERO,
            climate_band: Default::default(),
        }
    } else {
        AtmospherePrimary {
            pressure_hpa: 1020.0,
            pressure_potential_gradient_hpa_per_m: Vector::ZERO,
            synoptic_pressure_potential_gradient_hpa_per_m: Vector::ZERO,
            surface_gust_signal: 0.0,
            surface_air_temperature_anomaly_c: 0.0,
            air_temperature_500_hpa_c: -15.0,
            local_temperature_gradient_c_per_m: Vector::ZERO,
            water_vapor_g_kg: total_water_g_kg,
            surface_wind_convergence_per_s: -1.0,
            surface_wind_strain_per_s: 0.0,
            climate_air_temperature_gradient_c_per_m: Vector::ZERO,
            climate_band: Default::default(),
        }
    };
    let weather = derive_weather_at_surface_temperature(primary, surface_air_temperature_c);
    assert!((weather.ascent_m - if forced { 1000.0 } else { -1000.0 }).abs() < 1.0);
    weather
}

/// Total water that saturates the 20 °C surface air.
fn surface_saturation_g_kg() -> f32 {
    10.0 / low_cloud_weather(false, 10.0).relative_humidity
}

/// Total water at which low cloud covers half the sky.
fn half_cover_total_water_g_kg(forced: bool) -> f32 {
    cover_total_water_g_kg(forced, 0.5)
}

/// Total water at which low cloud covers `share` of the sky, searched from
/// air at half the surface air's saturation: much drier air, whose
/// condensation level nears 700 hPa, takes the capped boundary layer's
/// stratus.
fn cover_total_water_g_kg(forced: bool, share: f32) -> f32 {
    let cover = |total_water_g_kg| low_cloud_weather(forced, total_water_g_kg).cloudiness;
    let (mut low, mut high) = (0.5 * surface_saturation_g_kg(), 100.0);
    assert!(
        cover(low) < share && cover(high) > share,
        "cover never crosses {share}"
    );
    for _ in 0..60 {
        let middle = 0.5 * (low + high);
        if cover(middle) < share {
            low = middle;
        } else {
            high = middle;
        }
    }
    0.5 * (low + high)
}

/// Unresolved total water spreads less about saturation near the surface than
/// at the cloud level, so surface air goes from clear to covered over a
/// narrower range of water than air lifted to the clouds.
#[test]
fn unresolved_total_water_spreads_less_near_the_surface_than_at_the_cloud_level() {
    let relative_spread = |forced: bool| {
        (cover_total_water_g_kg(forced, 0.9) - cover_total_water_g_kg(forced, 0.1))
            / half_cover_total_water_g_kg(forced)
    };
    let surface = relative_spread(false);
    let lifted = relative_spread(true);

    assert!(
        surface < 0.5 * lifted,
        "relative spread {surface} at the surface, {lifted} lifted"
    );
}

#[test]
fn low_cloud_cover_spreads_triangularly_about_the_lifted_air_saturation() {
    for forced in [false, true] {
        let half_g_kg = half_cover_total_water_g_kg(forced);
        let cover = |ratio: f32| low_cloud_weather(forced, ratio * half_g_kg).cloudiness;

        assert_eq!(cover(0.79), 0.0, "forced {forced}");
        assert_eq!(cover(1.21), 1.0, "forced {forced}");
        for excess in [0.05, 0.1, 0.15] {
            assert!(
                (cover(1.0 - excess) + cover(1.0 + excess) - 1.0).abs() < 1.0e-3,
                "forced {forced}: cover {} below and {} above",
                cover(1.0 - excess),
                cover(1.0 + excess),
            );
        }
        let mut previous = 0.0;
        for step in 0..=50 {
            let next = cover(0.75 + 0.01 * step as f32);
            assert!(next >= previous, "cover fell to {next} from {previous}");
            previous = next;
        }
    }
}

/// Convergence lifts surface air by the boundary layer's depth, while
/// divergence lowers the air above the layer and leaves surface air where it
/// is; the world's mean displacement is near zero.
#[test]
fn convergence_lifts_cloud_and_divergence_leaves_surface_air_cloud() {
    let surface_g_kg = surface_saturation_g_kg();
    let subsiding_g_kg = half_cover_total_water_g_kg(false);
    let ascending_g_kg = half_cover_total_water_g_kg(true);

    assert!(
        (subsiding_g_kg / surface_g_kg - 1.0).abs() < 0.01,
        "subsiding air half covered at {subsiding_g_kg} g/kg, surface air at {surface_g_kg}",
    );
    assert!(ascending_g_kg < surface_g_kg / 1.2, "{ascending_g_kg}");
    assert_eq!(
        low_cloud_weather(true, 10.0).relative_humidity,
        low_cloud_weather(false, 10.0).relative_humidity,
    );

    let geometry = WorldGeometry::default();
    let (mut ascent_m, mut samples) = (0.0, 0.0);
    for case in 0..64_u64 {
        let seed = 0x5eed_cafe_dead_beef_u64.wrapping_add(case * 0x9e37_79b9);
        for y in 0..16 {
            for x in 0..16 {
                ascent_m += procedural_weather_in_world(
                    geometry,
                    seed,
                    case * 9_876_543,
                    Vector::new(
                        (x as f32 / 16.0 - 0.5) * (geometry.width_m() as f32),
                        (y as f32 / 16.0 - 0.5) * (geometry.height_m() as f32),
                    ),
                )
                .ascent_m;
                samples += 1.0;
            }
        }
    }
    assert!(
        (ascent_m / samples).abs() < 200.0,
        "mean ascent {} m",
        ascent_m / samples
    );
}

/// Sinking air keeps the stratus of a boundary layer capped by an inversion:
/// none where warm surface air leaves the lower troposphere uncapped, more as
/// colder surface air under the same 700 hPa air strengthens the cap,
/// saturating smoothly where it is strong. The stratus joins the canopy too.
#[test]
fn capped_boundary_layer_stratus_grows_with_the_inversion_and_vanishes_without_one() {
    // Sinking air at 0.85 of its saturation, too dry for its own low cloud.
    let weather = |surface_air_temperature_c: f32| {
        let saturation_g_kg =
            10.0 / low_cloud_weather_at(false, 10.0, surface_air_temperature_c).relative_humidity;
        low_cloud_weather_at(false, 0.85 * saturation_g_kg, surface_air_temperature_c)
    };
    let covers: Vec<f32> = (0..=40)
        .map(|step| weather(25.0 - step as f32).cloudiness)
        .collect();

    assert_eq!(covers[0], 0.0, "uncapped air at 25 °C");
    for (step, pair) in covers.windows(2).enumerate() {
        assert!(
            pair[1] >= pair[0],
            "cover fell from {} to {} cooling below {} °C",
            pair[0],
            pair[1],
            25 - step as i32,
        );
    }
    assert!(covers[40] > 0.3, "cover {} at −15 °C", covers[40]);
    assert!(
        covers[40] - covers[30] < 0.01,
        "cover {} at −5 °C, {} at −15 °C",
        covers[30],
        covers[40],
    );
    let capped = weather(-15.0);
    assert!(
        capped.upper_cloudiness >= capped.cloudiness,
        "canopy {} under stratus {}",
        capped.upper_cloudiness,
        capped.cloudiness,
    );
}

/// The regional deck is the cloud of the surface air that the climate
/// pressure band lifts: humid air it lifts past its condensation level is
/// decked over even where the finer bands' air sinks, and cold, humid air it
/// does not lift has no deck beside its stratus.
#[test]
fn the_deck_forms_where_the_climate_band_lifts_air_past_its_condensation_level() {
    let deck_cover = |surface_air_temperature_c: f32, climate_convergence_per_s: f32| {
        let saturation_g_kg =
            10.0 / low_cloud_weather_at(false, 10.0, surface_air_temperature_c).relative_humidity;
        let weather = derive_weather_at_surface_temperature(
            AtmospherePrimary {
                pressure_hpa: 1020.0,
                pressure_potential_gradient_hpa_per_m: Vector::ZERO,
                synoptic_pressure_potential_gradient_hpa_per_m: Vector::ZERO,
                surface_gust_signal: 0.0,
                surface_air_temperature_anomaly_c: 0.0,
                air_temperature_500_hpa_c: surface_air_temperature_c - 30.0,
                local_temperature_gradient_c_per_m: Vector::ZERO,
                water_vapor_g_kg: 0.9 * saturation_g_kg,
                surface_wind_convergence_per_s: -1.0,
                surface_wind_strain_per_s: 0.0,
                climate_air_temperature_gradient_c_per_m: Vector::ZERO,
                climate_band: ClimatePressureBand {
                    pressure_potential_gradient_hpa_per_m: Vector::ZERO,
                    surface_wind_convergence_per_s: climate_convergence_per_s,
                    surface_wind_strain_per_s: 0.0,
                },
            },
            surface_air_temperature_c,
        );
        // The sinking air's own low cover is the stratus alone, which the
        // canopy joins to the deck at random overlap.
        1.0 - (1.0 - weather.upper_cloudiness) / (1.0 - weather.cloudiness)
    };
    let lifted = deck_cover(10.0, 1.0);
    let cold = deck_cover(-5.0, -1.0);

    assert!(
        lifted > 0.9 && cold < 0.01,
        "deck {lifted} over air the climate band lifts, {cold} over cold air it does not",
    );
}

/// Air advancing from warmer toward colder air glides up the sloping
/// isentropes and air advancing toward warmer air glides down them, whether
/// the gradient is the weather's or the climate's.
#[test]
fn warm_advection_lifts_surface_air_and_cold_advection_lowers_it() {
    // A gradient toward higher x drives the 45° N wind mostly northward.
    let ascent_m = |anomaly_gradient_c_per_m: Vector, climate_gradient_c_per_m: Vector| {
        derive_weather_at_surface_temperature(
            AtmospherePrimary {
                pressure_hpa: 1010.0,
                pressure_potential_gradient_hpa_per_m: Vector::new(0.001, 0.0),
                synoptic_pressure_potential_gradient_hpa_per_m: Vector::new(0.001, 0.0),
                surface_gust_signal: 0.0,
                surface_air_temperature_anomaly_c: 0.0,
                air_temperature_500_hpa_c: -15.0,
                local_temperature_gradient_c_per_m: anomaly_gradient_c_per_m,
                water_vapor_g_kg: 8.0,
                surface_wind_convergence_per_s: 0.0,
                surface_wind_strain_per_s: 0.0,
                climate_air_temperature_gradient_c_per_m: climate_gradient_c_per_m,
                climate_band: Default::default(),
            },
            20.0,
        )
        .ascent_m
    };
    let colder_north = Vector::new(0.0, -0.001);

    for (label, warm, cold) in [
        (
            "weather",
            ascent_m(colder_north, Vector::ZERO),
            ascent_m(-colder_north, Vector::ZERO),
        ),
        (
            "climate",
            ascent_m(Vector::ZERO, colder_north),
            ascent_m(Vector::ZERO, -colder_north),
        ),
    ] {
        assert!(warm > 0.0, "{label} warm advection moved air {warm} m");
        assert!(cold < 0.0, "{label} cold advection moved air {cold} m");
    }
}

/// Saturated surface air advancing toward colder air glides on along the moist
/// isentropes above the boundary layer, so its cloud rains more than the same
/// air lifted through the layer's depth. Its lift changes continuously as the
/// column's lapse rate passes the moist adiabat's.
#[test]
fn saturated_air_advancing_toward_colder_air_rises_past_the_boundary_layer() {
    let saturated_g_kg = surface_saturation_g_kg();
    let primary = AtmospherePrimary {
        pressure_hpa: 1010.0,
        pressure_potential_gradient_hpa_per_m: Vector::new(0.001, 0.0),
        synoptic_pressure_potential_gradient_hpa_per_m: Vector::new(0.001, 0.0),
        surface_gust_signal: 0.0,
        surface_air_temperature_anomaly_c: 0.0,
        air_temperature_500_hpa_c: -15.0,
        // Colder to the north, which the 45° N wind mostly blows toward.
        local_temperature_gradient_c_per_m: Vector::new(0.0, -0.001),
        water_vapor_g_kg: saturated_g_kg,
        surface_wind_convergence_per_s: 0.0,
        surface_wind_strain_per_s: 0.0,
        climate_air_temperature_gradient_c_per_m: Vector::ZERO,
        climate_band: Default::default(),
    };
    let rain = |air_temperature_500_hpa_c| {
        derive_weather_at_surface_temperature(
            AtmospherePrimary {
                air_temperature_500_hpa_c,
                ..primary
            },
            20.0,
        )
        .rain_intensity
    };
    // Strong, lasting convergence lifts the air by the layer's depth.
    let through_layer = derive_weather_at_surface_temperature(
        AtmospherePrimary {
            local_temperature_gradient_c_per_m: Vector::ZERO,
            surface_wind_convergence_per_s: 1.0,
            ..primary
        },
        20.0,
    )
    .rain_intensity;
    assert!(
        rain(-15.0) > through_layer,
        "rain {} gliding, {through_layer} lifted through the boundary layer",
        rain(-15.0),
    );

    // Lapse rates of about 4.3 to 8.1 K/km to 500 hPa, across the moist
    // adiabat's and short of the dry one's.
    let sweep: Vec<f32> = (0..=200)
        .map(|step| rain(-5.0 - 0.1 * step as f32))
        .collect();
    let steps: Vec<f32> = sweep
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .collect();
    for (index, around) in steps.windows(3).enumerate() {
        assert!(
            around[1] <= 2.0 * around[0].max(around[2]),
            "rain changed by {around:?} over successive 0.1 K steps from {} °C",
            -5.0 - 0.1 * index as f32,
        );
    }
}

/// Converging air rises until the converging pattern dissolves, so weak
/// convergence lifts it less than strong convergence of the same shape.
#[test]
fn weak_convergence_lifts_surface_air_less_than_strong_convergence() {
    let ascent_m = |convergence_per_s: f32| {
        derive_weather_at_surface_temperature(
            AtmospherePrimary {
                pressure_hpa: 1010.0,
                pressure_potential_gradient_hpa_per_m: Vector::ZERO,
                synoptic_pressure_potential_gradient_hpa_per_m: Vector::ZERO,
                surface_gust_signal: 0.0,
                surface_air_temperature_anomaly_c: 0.0,
                air_temperature_500_hpa_c: -15.0,
                local_temperature_gradient_c_per_m: Vector::ZERO,
                water_vapor_g_kg: 8.0,
                surface_wind_convergence_per_s: convergence_per_s,
                surface_wind_strain_per_s: 0.5 * convergence_per_s,
                climate_air_temperature_gradient_c_per_m: Vector::ZERO,
                climate_band: Default::default(),
            },
            20.0,
        )
        .ascent_m
    };

    let weak_m = ascent_m(1.0e-4);
    let strong_m = ascent_m(1.0e-2);
    assert!(
        weak_m < 0.5 * strong_m,
        "weak convergence lifted air {weak_m} m, strong {strong_m} m"
    );
    assert!(
        strong_m <= 1_000.0,
        "strong convergence lifted air {strong_m} m"
    );
}

/// Ekman pumping lifts a cyclone's centre most: its rotation keeps converging
/// air there instead of carrying it out, so most of the centre's boundary
/// layer rises through its top.
#[test]
fn low_pressure_centres_lift_most_of_the_boundary_layer_and_more_than_their_surroundings() {
    let (mut lows, mut centre_ascent, mut ring_ascent) = (0, 0.0, 0.0);
    let (mut centre_cover, mut ring_cover) = (0.0, 0.0);
    for seed in 0..48_u64 {
        let tick = 1_000 + seed * 7_654_321;
        for start in 0..16 {
            let mut position_m = Vector::new(
                (start % 4) as f32 * 8_000.0 - 12_000.0,
                (start / 4) as f32 * 8_000.0 - 12_000.0,
            );
            for _ in 0..200 {
                let gradient = procedural_atmosphere_primary(seed, tick, position_m)
                    .pressure_potential_gradient_hpa_per_m;
                position_m -= 2.0e5 * gradient;
            }
            let centre = procedural_weather(seed, tick, position_m);
            let ring: Vec<_> = (0..8)
                .map(|step| {
                    let angle = step as f32 * std::f32::consts::FRAC_PI_4;
                    procedural_weather(
                        seed,
                        tick,
                        position_m + 250.0 * Vector::new(angle.cos(), angle.sin()),
                    )
                })
                .collect();
            if ring
                .iter()
                .any(|weather| weather.primary.pressure_hpa <= centre.primary.pressure_hpa)
            {
                continue;
            }
            lows += 1;
            centre_ascent += centre.ascent_m;
            centre_cover += centre.cloudiness;
            ring_ascent += ring.iter().map(|weather| weather.ascent_m).sum::<f32>() / 8.0;
            ring_cover += ring.iter().map(|weather| weather.cloudiness).sum::<f32>() / 8.0;
        }
    }

    assert!(lows >= 100, "only {lows} low-pressure centres found");
    assert!(
        centre_ascent / lows as f32 > 500.0,
        "mean ascent {} m at centres, not most of the 1 km boundary layer",
        centre_ascent / lows as f32,
    );
    assert!(
        centre_ascent >= ring_ascent,
        "mean ascent {} m at centres, {} m around them",
        centre_ascent / lows as f32,
        ring_ascent / lows as f32,
    );
    assert!(
        centre_cover >= ring_cover,
        "mean cover {} at centres, {} around them",
        centre_cover / lows as f32,
        ring_cover / lows as f32,
    );
}

/// Net inflow of the resolved surface wind per unit area, the convergence, from
/// its flux through an eight-point circle of `radius_m`.
fn resolved_wind_net_inflow_per_s(
    match_seed: u64,
    tick: u64,
    position_m: Vector,
    radius_m: f32,
) -> f32 {
    let flux_m2_s: f32 = (0..8)
        .map(|step| {
            let normal = Vector::from_angle(step as f32 * std::f32::consts::FRAC_PI_4);
            let weather = procedural_weather(match_seed, tick, position_m + radius_m * normal);
            (weather.wind_velocity_m_s - weather.surface_gust_velocity_m_s).dot(normal)
        })
        .sum::<f32>()
        * (2.0 * std::f32::consts::PI * radius_m / 8.0);
    -flux_m2_s / (std::f32::consts::PI * radius_m * radius_m)
}

#[test]
fn surface_air_rises_where_the_resolved_wind_converges_within_the_boundary_layer() {
    let mut samples = Vec::new();
    for seed in 0..256_u64 {
        let tick = 1_000 + seed * 7_654_321;
        for start in 0..16 {
            let position_m = Vector::new(
                (start % 4) as f32 * 8_000.0 - 12_000.0,
                (start / 4) as f32 * 8_000.0 - 12_000.0,
            );
            let weather = procedural_weather(seed, tick, position_m);
            assert!(
                weather.ascent_m.abs() <= 1_000.0,
                "ascent {} m",
                weather.ascent_m
            );
            // Where the wind runs along the isotherms, no air glides across them.
            let wind = weather.wind_velocity_m_s - weather.surface_gust_velocity_m_s;
            let temperature_gradient = weather.primary.local_temperature_gradient_c_per_m
                + weather.primary.climate_air_temperature_gradient_c_per_m;
            if wind.normalize().dot(temperature_gradient.normalize()).abs() >= 0.05 {
                continue;
            }
            let inflow_per_s = resolved_wind_net_inflow_per_s(seed, tick, position_m, 20.0);
            samples.push((inflow_per_s, weather.ascent_m));
        }
    }
    let mut inflows: Vec<f32> = samples.iter().map(|sample| sample.0.abs()).collect();
    inflows.sort_by(f32::total_cmp);
    let median_inflow_per_s = inflows[inflows.len() / 2];

    // Where inflow is strong, its sign cannot hinge on how it is measured.
    let strong: Vec<_> = samples
        .iter()
        .filter(|sample| sample.0.abs() > median_inflow_per_s)
        .collect();
    let disagreeing = strong
        .iter()
        .filter(|sample| (sample.0 > 0.0) != (sample.1 > 0.0))
        .count();
    assert_eq!(
        disagreeing,
        0,
        "{disagreeing} of {} strongly converging or diverging samples along the isotherms moved air against the flow",
        strong.len(),
    );
}

#[test]
fn rain_needs_cloud_water_beyond_a_threshold_and_stays_under_the_cloud() {
    let surface_g_kg = surface_saturation_g_kg();
    let half_g_kg = half_cover_total_water_g_kg(true);
    let mut previous_rain = 0.0;
    let mut first_rain_g_kg = None;
    for step in 0..=150 {
        let total_water_g_kg = (0.5 + 0.01 * step as f32) * surface_g_kg;
        let weather = low_cloud_weather(true, total_water_g_kg);
        assert!(
            weather.rain_intensity <= weather.cloudiness,
            "rain {} under cover {}",
            weather.rain_intensity,
            weather.cloudiness,
        );
        assert!(weather.rain_intensity >= previous_rain);
        if weather.rain_intensity > 0.0 && first_rain_g_kg.is_none() {
            first_rain_g_kg = Some(total_water_g_kg);
        }
        previous_rain = weather.rain_intensity;
    }
    let first_rain_g_kg = first_rain_g_kg.expect("lifted moist air never rained");
    assert!(
        first_rain_g_kg > half_g_kg,
        "rain began at {first_rain_g_kg} g/kg, below half cover at {half_g_kg}"
    );
    assert!(previous_rain > 0.5, "{previous_rain}");
}

/// Cloud just below freezing is mostly supercooled water, which ice replaces
/// increasingly with cooling, so rain from air lifted across 0 °C changes no
/// faster there than on either side.
#[test]
fn rain_from_air_lifted_across_freezing_changes_continuously() {
    // Lifted 1000 ± 1 m at g/c_p = 9.8 K/km, surface air at 9.79–9.81 °C
    // reaches freezing.
    let rain = |surface_air_temperature_c| {
        low_cloud_weather_at(true, 6.5, surface_air_temperature_c).rain_intensity
    };
    let [colder, below, above, warmer] = [9.65, 9.75, 9.85, 9.95].map(rain);
    assert!(below > 0.0, "{below}");
    let across = (above - below).abs();
    let beside = (below - colder).abs().max((warmer - above).abs());

    assert!(
        across <= beside,
        "rain {colder}, {below}, {above}, {warmer} changes by {across} across freezing"
    );
}

#[test]
fn total_water_above_saturation_is_not_capped() {
    let surface_g_kg = surface_saturation_g_kg();
    let weather = low_cloud_weather(true, 2.0 * surface_g_kg);

    assert!(
        (weather.relative_humidity - 2.0).abs() < 1.0e-3,
        "{}",
        weather.relative_humidity
    );
    assert_eq!(weather.cloudiness, 1.0);
    assert!(weather.rain_intensity > low_cloud_weather(true, 1.5 * surface_g_kg).rain_intensity);
    assert!(weather.rain_intensity < 1.0);
}

/// Surface relative humidity is total water over the saturation specific
/// humidity at standard sea-level pressure, over water at and above freezing
/// and over ice below. References are 622 e / (p − 0.378 e) g/kg for Murphy
/// and Koop's (2005, Q. J. R. Meteorol. Soc. 131) vapour pressures.
#[test]
fn surface_relative_humidity_takes_published_saturation_over_water_and_ice() {
    for (temperature_c, saturation_g_kg) in [
        (30.0, 26.489),
        (15.0, 10.539),
        (0.0, 3.7606),
        (-20.0, 0.6341),
        (-40.0, 0.0789),
    ] {
        let primary = AtmospherePrimary {
            pressure_hpa: 1013.25,
            pressure_potential_gradient_hpa_per_m: Vector::ZERO,
            synoptic_pressure_potential_gradient_hpa_per_m: Vector::ZERO,
            surface_gust_signal: 0.0,
            surface_air_temperature_anomaly_c: 0.0,
            air_temperature_500_hpa_c: temperature_c - 30.0,
            local_temperature_gradient_c_per_m: Vector::ZERO,
            water_vapor_g_kg: 0.05,
            surface_wind_convergence_per_s: 0.0,
            surface_wind_strain_per_s: 0.0,
            climate_air_temperature_gradient_c_per_m: Vector::ZERO,
            climate_band: Default::default(),
        };
        let weather = derive_weather_at_surface_temperature(primary, temperature_c);
        let model_g_kg = primary.water_vapor_g_kg / weather.relative_humidity;

        assert!(
            (model_g_kg / saturation_g_kg - 1.0).abs() < 0.01,
            "saturation at {temperature_c} °C: {model_g_kg} g/kg, published {saturation_g_kg} g/kg",
        );
    }
}

/// At 2011–2020 NASA POWER/MERRA-2 open-ocean points, eight per 10° band, the
/// ratio of each day's mean water vapour to saturation at the day's mean
/// temperature, averaged over the two bands that meet at each latitude, has
/// these means and standard deviations. Over open water, the weather's
/// surface air keeps them in a population of worlds and times.
#[test]
fn open_water_surface_humidity_has_the_observed_mean_and_spread() {
    let geometry = WorldGeometry::default();
    for (latitude, observed_mean, observed_deviation) in [
        (0.0_f32, 0.803, 0.037),
        (10.0, 0.797, 0.041),
        (20.0, 0.783, 0.052),
        (30.0, 0.790, 0.068),
        (40.0, 0.826, 0.077),
        (50.0, 0.854, 0.074),
        (60.0, 0.873, 0.074),
        (70.0, 0.902, 0.074),
    ] {
        let mut humidities = Vec::new();
        for case in 0..4_096_u64 {
            let random = |key: u64| {
                let mut x = (case ^ key.wrapping_mul(0x9e37_79b9_7f4a_7c15))
                    .wrapping_mul(0xbf58_476d_1ce4_e5b9);
                x ^= x >> 31;
                (x >> 11) as f32 / (1_u64 << 53) as f32
            };
            let seed = 0x5eed_u64.wrapping_add(case % 64 * 0x9e37_79b9);
            let sampled_latitude = (latitude + 5.0 * random(1) - 2.5).abs();
            let hemisphere = if random(2) < 0.5 { -1.0 } else { 1.0 };
            let position_m = Vector::new(
                (random(3) - 0.5) * geometry.width_m() as f32,
                hemisphere * sampled_latitude / 180.0 * geometry.height_m() as f32,
            );
            let elevation_m = procedural_terrain_elevation_m_in_world(geometry, seed, position_m);
            let world_time_seconds = f64::from(random(4)) * 365.0 * 86_400.0;
            let conditions =
                world_celestial_conditions_in_world(geometry, world_time_seconds, position_m);
            let ice = climate_surface(
                world_climate_conditions(conditions.geographic_latitude_degrees),
                conditions,
                0.0,
                0.0,
                0.0,
                elevation_m,
            )
            .polar_ice_closure;
            if elevation_m >= 0.0 || ice >= 0.5 {
                continue;
            }
            let tick = (world_time_seconds * simulation::TICKS_PER_SECOND as f64) as u64;
            humidities.push(
                procedural_weather_in_world(geometry, seed, tick, position_m).relative_humidity,
            );
        }
        let count = humidities.len() as f32;
        let mean = humidities.iter().sum::<f32>() / count;
        let deviation = (humidities
            .iter()
            .map(|h| (h - mean) * (h - mean))
            .sum::<f32>()
            / count)
            .sqrt();
        assert!(
            (mean - observed_mean).abs() < 0.01,
            "{latitude}°: mean {mean} of {count} samples"
        );
        assert!(
            (deviation - observed_deviation).abs() < 0.01,
            "{latitude}°: standard deviation {deviation} of {count} samples"
        );
    }
}

#[test]
fn procedural_primary_atmosphere_is_seeded_and_locally_continuous() {
    let seed = 0x5eed;
    let tick = 12_345;
    let position_m = Vector::new(12.0, -7.0);
    let primary = procedural_atmosphere_primary(seed, tick, position_m);

    assert_eq!(
        primary,
        procedural_atmosphere_primary(seed, tick, position_m)
    );
    assert!(primary.pressure_hpa.is_finite());
    assert!((-15.0..=15.0).contains(&primary.surface_air_temperature_anomaly_c));
    assert!((-80.0..=10.0).contains(&primary.air_temperature_500_hpa_c));
    assert!((0.0..=25.0).contains(&primary.water_vapor_g_kg));

    let nearby = procedural_atmosphere_primary(seed, tick + 1, position_m + Vector::new(1.0, 0.0));
    assert!((nearby.pressure_hpa - primary.pressure_hpa).abs() < 0.1);
    assert!(
        (nearby.surface_air_temperature_anomaly_c - primary.surface_air_temperature_anomaly_c)
            .abs()
            < 0.1
    );
    assert!((nearby.water_vapor_g_kg - primary.water_vapor_g_kg).abs() < 0.1);
}

/// Days of the world's year at which the land air's seasonal phase peaks in
/// northern winter and summer: season phases 0.09 and 0.59.
const NORTHERN_WINTER_DAY: f64 = (0.09 - 0.0021) * 365.0;
const NORTHERN_SUMMER_DAY: f64 = (0.59 - 0.0021) * 365.0;

fn tick_at_day(day: f64) -> u64 {
    (day * 86_400.0 * simulation::TICKS_PER_SECOND as f64) as u64
}

/// At 2011–2020 NASA POWER/MERRA-2 hourly land sites, the 1–99% half-width
/// of 15 h local solar temperatures about each month's mean, pooling the
/// sites of the two 10° bands that meet at a knot, is 8.9 and 8.8 K at 10° in
/// January and July, 14.2 and 14.0 K at 30°, 22.5 and 13.9 K at 50°, and 25.5
/// and 13.7 K at 60°, northern months with the southern shifted by six.
#[test]
fn temperature_anomaly_probabilities_follow_observed_latitude_bands() {
    let world = WorldGeometry::default();
    let percentile = |latitude: f32, tick: u64, probability: f32| {
        let position_m = Vector::new(0.0, latitude / 180.0 * (world.height_m() as f32));
        let mut samples = (0..2_048)
            .map(|seed| {
                procedural_atmosphere_primary_in_world(world, seed, tick, position_m)
                    .surface_air_temperature_anomaly_c
            })
            .collect::<Vec<_>>();
        samples.sort_by(f32::total_cmp);
        samples[((samples.len() - 1) as f32 * probability).round() as usize]
    };

    for (latitude, winter_tail_c, summer_tail_c) in [
        (10.0, 8.9, 8.8),
        (30.0, 14.2, 14.0),
        (50.0, 22.5, 13.9),
        (60.0, 25.5, 13.7),
    ] {
        for (day, expected_tail_c) in [
            (NORTHERN_WINTER_DAY, winter_tail_c),
            (NORTHERN_SUMMER_DAY, summer_tail_c),
        ] {
            let cold = percentile(latitude, tick_at_day(day), 0.01);
            let hot = percentile(latitude, tick_at_day(day), 0.99);
            assert!(
                (cold + expected_tail_c).abs() < 1.5,
                "{latitude}, day {day}: {cold}"
            );
            assert!(
                (hot - expected_tail_c).abs() < 1.5,
                "{latitude}, day {day}: {hot}"
            );
        }
    }
}

/// At 2011–2020 NASA POWER/MERRA-2 hourly land sites at 40–60°, 15 h local
/// solar temperatures are below freezing on 0.60 of January days.
#[test]
fn temperate_temperature_extremes_have_observed_probabilities() {
    let world = WorldGeometry::default();
    let latitude = 50.0;
    let position_m = Vector::new(0.0, latitude / 180.0 * (world.height_m() as f32));
    let climate = world_climate_conditions(latitude);
    // The 40 °C tail holds about 0.2% of summer days, so it needs enough seeds
    // to be measured well inside its band. Each season takes the air mass's
    // anomaly at a time in that season, whose spread follows the season.
    let temperature_samples = |season_phase, day_phase, day| {
        (0..65_536)
            .map(|seed| {
                let anomaly = procedural_atmosphere_primary_in_world(
                    world,
                    seed,
                    tick_at_day(day),
                    position_m,
                )
                .surface_air_temperature_anomaly_c;
                current_air_temperature_c(
                    climate,
                    CelestialConditions {
                        geographic_latitude_degrees: latitude,
                        celestial_latitude_degrees: latitude,
                        season_phase,
                        day_phase,
                        lunar_longitude_phase: 0.0,
                    },
                ) + anomaly
            })
            .collect::<Vec<_>>()
    };
    let winter_highs = temperature_samples(0.09, 0.625, NORTHERN_WINTER_DAY);
    let summer_highs = temperature_samples(0.59, 0.625, NORTHERN_SUMMER_DAY);
    let frozen_winter_days = winter_highs
        .iter()
        .filter(|temperature| **temperature < 0.0)
        .count();
    let hot_summer_days = summer_highs
        .iter()
        .filter(|temperature| **temperature >= 35.0)
        .count();
    let very_hot_summer_days = summer_highs
        .iter()
        .filter(|temperature| **temperature >= 40.0)
        .count();

    assert!((0.50..=0.70).contains(&(frozen_winter_days as f32 / winter_highs.len() as f32)));
    assert!((0.02..=0.08).contains(&(hot_summer_days as f32 / summer_highs.len() as f32)));
    assert!(
        (1.0 / 4_096.0..=20.0 / 4_096.0)
            .contains(&(very_hot_summer_days as f32 / summer_highs.len() as f32))
    );
}

#[test]
fn procedural_local_temperature_gradient_matches_the_equatorial_anomaly_derivative() {
    const SAMPLE_DISTANCE_M: f32 = 16.0;
    const SAMPLE_COUNT: u64 = 128;
    let mut error_sum = 0.0;

    for seed in 0..SAMPLE_COUNT {
        let position_m = Vector::new(371.0 * seed as f32 + 12.0, 0.0);
        let primary = procedural_atmosphere_primary(seed, 12_345, position_m);
        let numerical_gradient = Vector::new(
            procedural_atmosphere_primary(
                seed,
                12_345,
                position_m + Vector::new(SAMPLE_DISTANCE_M, 0.0),
            )
            .surface_air_temperature_anomaly_c
                - procedural_atmosphere_primary(
                    seed,
                    12_345,
                    position_m - Vector::new(SAMPLE_DISTANCE_M, 0.0),
                )
                .surface_air_temperature_anomaly_c,
            procedural_atmosphere_primary(
                seed,
                12_345,
                position_m + Vector::new(0.0, SAMPLE_DISTANCE_M),
            )
            .surface_air_temperature_anomaly_c
                - procedural_atmosphere_primary(
                    seed,
                    12_345,
                    position_m - Vector::new(0.0, SAMPLE_DISTANCE_M),
                )
                .surface_air_temperature_anomaly_c,
        ) / (2.0 * SAMPLE_DISTANCE_M);
        error_sum += (primary.local_temperature_gradient_c_per_m - numerical_gradient).length();
    }

    let mean_error = error_sum / SAMPLE_COUNT as f32;
    assert!(mean_error < 2.5e-7, "mean gradient error was {mean_error}");
}

#[test]
fn spatiotemporal_local_temperature_gradient_preserves_metre_scale_variation_after_years() {
    const SAMPLE_COUNT: u64 = 128;
    let tick = 1_u64 << 32;
    let position_m = Vector::new(12.0, 0.0);
    let displacement_m = Vector::new(1.0, 0.0);
    let mut derivative_error = 0.0;

    for seed in 0..SAMPLE_COUNT {
        let primary = procedural_atmosphere_primary(seed, tick, position_m);
        let nearby_temperature =
            procedural_atmosphere_primary(seed, tick, position_m + displacement_m)
                .surface_air_temperature_anomaly_c;
        let predicted_change = primary
            .local_temperature_gradient_c_per_m
            .dot(displacement_m);
        derivative_error +=
            (nearby_temperature - primary.surface_air_temperature_anomaly_c - predicted_change)
                .abs();
    }

    let mean_error = derivative_error / SAMPLE_COUNT as f32;
    assert!(
        mean_error < 1.0e-6,
        "mean nearby derivative error was {mean_error}"
    );
}

#[test]
fn surface_and_upper_air_share_an_air_mass_anomaly_without_becoming_identical() {
    const SAMPLE_COUNT: u64 = 512;
    let tick = 12_345;
    let conditions = world_celestial_conditions(tick as f64 / 60.0);
    let climatology = current_500_hpa_air_temperature_c(
        world_climate_conditions(conditions.geographic_latitude_degrees),
        conditions,
    );
    let mut surface_sum = 0.0;
    let mut upper_sum = 0.0;
    let mut surface_square_sum = 0.0;
    let mut upper_square_sum = 0.0;
    let mut product_sum = 0.0;

    for seed in 0..SAMPLE_COUNT {
        let primary = procedural_atmosphere_primary(seed, tick, Vector::new(12.0, -7.0));
        let surface = f64::from(primary.surface_air_temperature_anomaly_c);
        let upper = f64::from(primary.air_temperature_500_hpa_c - climatology);
        surface_sum += surface;
        upper_sum += upper;
        surface_square_sum += surface * surface;
        upper_square_sum += upper * upper;
        product_sum += surface * upper;
    }

    let count = SAMPLE_COUNT as f64;
    let covariance = product_sum - surface_sum * upper_sum / count;
    let surface_variance = surface_square_sum - surface_sum * surface_sum / count;
    let upper_variance = upper_square_sum - upper_sum * upper_sum / count;
    let correlation = covariance / libm::sqrt(surface_variance * upper_variance);

    assert!(
        (0.25..0.90).contains(&correlation),
        "correlation was {correlation}"
    );
}

#[test]
fn procedural_weather_applies_climate_and_celestial_temperature_to_the_weather_anomaly() {
    let seed = 0x5eed;
    let tick = 12_345;
    let position_m = Vector::new(12.0, -7.0);
    let primary = procedural_atmosphere_primary(seed, tick, position_m);
    let conditions = world_celestial_conditions(tick as f64 / 60.0);
    let climate = weather_climate_conditions(conditions.geographic_latitude_degrees);
    // Over sea ice the weather's air takes the land climate's, apart from its
    // daily cycle.
    let ice = ClimateConditions {
        diurnal_temperature_range_c: 0.0,
        annual_mean_water_temperature_c: -10.0,
        seasonal_water_temperature_range_c: 0.0,
        ..climate
    };

    assert_eq!(
        procedural_weather(seed, tick, position_m),
        derive_weather(primary, climate, conditions)
    );
    assert_eq!(
        derive_weather(primary, ice, conditions).surface_air_temperature_c,
        current_air_temperature_c(ice, conditions) + primary.surface_air_temperature_anomaly_c
    );
}

/// Air over open water stays slightly colder than the sea: in ERA5's
/// 1991–2020 monthly means, the ice-free ocean's surface averages 0.8 to
/// 1.45 K above the 2 m air in each latitude band. Sea ice insulates the air
/// from the water, so over it the weather's air is the land climate's.
#[test]
fn weather_air_sits_below_open_water_by_the_observed_gap_and_takes_the_land_climate_over_sea_ice() {
    let mut primary = procedural_atmosphere_primary(0x5eed, 12_345, Vector::new(12.0, -7.0));
    primary.surface_air_temperature_anomaly_c = 0.0;
    let conditions = CelestialConditions {
        geographic_latitude_degrees: 50.0,
        celestial_latitude_degrees: 50.0,
        season_phase: 0.0,
        day_phase: 0.0,
        lunar_longitude_phase: 0.0,
    };
    let climate = |water_temperature_c| ClimateConditions {
        annual_mean_air_temperature_c: 2.0,
        seasonal_temperature_range_c: 20.0,
        diurnal_temperature_range_c: 0.0,
        annual_mean_water_temperature_c: water_temperature_c,
        seasonal_water_temperature_range_c: 0.0,
    };
    for water_temperature_c in [4.0, 12.0, 20.0] {
        let air_c = derive_weather(primary, climate(water_temperature_c), conditions)
            .surface_air_temperature_c;
        assert!(
            (0.8..=1.45).contains(&(water_temperature_c - air_c)),
            "air {air_c} °C over open water at {water_temperature_c} °C"
        );
    }
    let ice = climate(-6.0);
    assert_eq!(
        derive_weather(primary, ice, conditions).surface_air_temperature_c,
        current_air_temperature_c(ice, conditions)
    );
}

/// Midlatitude seas keep their seasons in the air above them. In ERA5's
/// 1991–2020 monthly means, the ice-free sea surface at 40–55° stays 1.3 to
/// 1.8 K above the 2 m air in January to March and 0.0 to 0.9 K above it in
/// July to September, northern seasons with the southern shifted by half a
/// year. At 2011–2020 MERRA-2 open-ocean points between 40° and 60°, hourly
/// precipitation of at least 0.1 mm/h is 0.95 to 1.27 times as frequent in
/// January to March as in July to September, by band and hemisphere. Over a
/// population of worlds, each sampled across 40–60° at its own time of year,
/// the sea stays warmer than the air by less than 3 K in both seasons, and
/// winter rains 0.9 to 1.5 times as often as summer. Over eight disjoint
/// blocks of 512 such worlds, the sea's excess is 1.6 ± 0.1 K in winter and
/// 0.2 ± 0.07 K in summer, and the ratio 0.99 ± 0.03.
#[test]
fn midlatitude_seas_stay_slightly_warmer_than_their_air_and_rain_through_the_year() {
    let geometry = WorldGeometry::default();
    // Sum of the sea's excess over the air, raining count and sample count, in
    // January to March and in July to September.
    let mut seasons = [(0.0, 0, 0); 2];
    for case in 0..512_u64 {
        let seed = 0x5eed_cafe_dead_beef_u64.wrapping_add(case * 0x9e37_79b9);
        let world_time_seconds = (case as f64 / 512.0 * 365.0 + 0.37 * case as f64) * 86_400.0;
        let tick = (world_time_seconds * simulation::TICKS_PER_SECOND as f64) as u64;
        for y in 0..72 {
            let y_m = ((y as f32 + 0.5) / 72.0 - 0.5) * (geometry.height_m() as f32);
            if !(40.0..60.0).contains(&geometry.latitude_degrees(f64::from(y_m)).abs()) {
                continue;
            }
            for x in 0..16 {
                let position_m =
                    Vector::new((x as f32 / 16.0 - 0.5) * (geometry.width_m() as f32), y_m);
                let conditions =
                    world_celestial_conditions_in_world(geometry, world_time_seconds, position_m);
                // The northern season: phase 0.25 is the March equinox.
                let northern_phase = if conditions.geographic_latitude_degrees < 0.0 {
                    conditions.season_phase + 0.5
                } else {
                    conditions.season_phase
                };
                let season = match (northern_phase - 0.25 + 79.0 / 365.0).rem_euclid(1.0) {
                    phase if phase < 0.25 => 0,
                    phase if (0.5..0.75).contains(&phase) => 1,
                    _ => continue,
                };
                let water_temperature_c = climate_surface(
                    world_climate_conditions(conditions.geographic_latitude_degrees),
                    conditions,
                    0.0,
                    0.0,
                    0.0,
                    -100.0,
                )
                .water_temperature_c;
                let weather = procedural_weather_in_world(geometry, seed, tick, position_m);
                seasons[season].0 += water_temperature_c - weather.surface_air_temperature_c;
                seasons[season].1 += usize::from(weather.rain_intensity > 0.0);
                seasons[season].2 += 1;
            }
        }
    }
    let [winter, summer] = seasons.map(|(excess_c, raining, samples)| {
        (excess_c / samples as f32, raining as f32 / samples as f32)
    });
    for (excess_c, season) in [(winter.0, "winter"), (summer.0, "summer")] {
        assert!(
            (0.0..3.0).contains(&excess_c),
            "the sea {excess_c} K above the air in {season}"
        );
    }
    assert!(
        (0.9..=1.5).contains(&(winter.1 / summer.1)),
        "raining {} in winter and {} in summer",
        winter.1,
        summer.1
    );
}

#[test]
fn celestial_cycle_places_equinox_sun_overhead_at_equatorial_noon() {
    let noon = celestial_lighting(CelestialConditions {
        geographic_latitude_degrees: 0.0,
        celestial_latitude_degrees: 0.0,
        season_phase: 0.25,
        day_phase: 0.5,
        lunar_longitude_phase: 0.25,
    });
    let midnight = celestial_lighting(CelestialConditions {
        day_phase: 0.0,
        ..CelestialConditions {
            geographic_latitude_degrees: 0.0,
            celestial_latitude_degrees: 0.0,
            season_phase: 0.25,
            day_phase: 0.5,
            lunar_longitude_phase: 0.25,
        }
    });

    assert!(noon.sun_direction[2] > 0.99);
    assert!(noon.sun_intensity > 0.99);
    assert!(midnight.sun_direction[2] < -0.99);
    assert_eq!(midnight.sun_intensity, 0.0);
}

#[test]
fn full_moon_opposes_the_sun_while_new_moon_contributes_no_light() {
    let full_moon_midnight = celestial_lighting(CelestialConditions {
        geographic_latitude_degrees: 0.0,
        celestial_latitude_degrees: 0.0,
        season_phase: 0.5,
        day_phase: 0.0,
        lunar_longitude_phase: 0.75,
    });
    let new_moon_midnight = celestial_lighting(CelestialConditions {
        lunar_longitude_phase: 0.25,
        ..CelestialConditions {
            geographic_latitude_degrees: 0.0,
            celestial_latitude_degrees: 0.0,
            season_phase: 0.5,
            day_phase: 0.0,
            lunar_longitude_phase: 0.75,
        }
    });

    assert!(full_moon_midnight.moon_direction[2] > 0.85);
    assert!(full_moon_midnight.moon_intensity > 0.75 * game::FULL_MOON_SUNLIGHT_RATIO);
    assert_eq!(new_moon_midnight.moon_intensity, 0.0);
    assert!(full_moon_midnight.ambient_intensity > new_moon_midnight.ambient_intensity);
}

/// Sky light fades continuously from sunset into the night sky.
#[test]
fn twilight_fades_continuously_into_the_night_sky() {
    let light = |degrees: f32| equinox_equator_light(degrees, 0.0).ambient_intensity;
    let sunset = light(0.0);
    assert!((light(0.001) / sunset - 1.0).abs() < 1e-3);
    assert!((light(-0.001) / sunset - 1.0).abs() < 1e-3);
    let mut previous = sunset;
    for tenth in 1..=240 {
        let current = light(-0.1 * tenth as f32);
        assert!(
            current <= previous,
            "brighter at -{} degrees",
            0.1 * tenth as f32
        );
        previous = current;
    }
    assert!((light(-24.0) / game::NIGHT_SKY_LIGHT - 1.0).abs() < 1e-3);
}

/// Twilight falls from sunset as measured: 10^0.53 lux at the end of civil
/// twilight and 10^-2.09 lux at the end of nautical twilight, night sky
/// included (Hänel et al. 2018, J. Quant. Spectrosc. Radiat. Transf. 205,
/// Table 2), against 410 to 585 lux at sunset, the Sun's centre 0.833 degrees
/// down (AMS Glossary of Meteorology, "civil twilight"). The night sky is the
/// geometric mean of Hänel's natural night, 10^-3.22 to 10^-3.05 lux. The
/// sunset range sets the tolerance.
#[test]
fn twilight_falls_from_sunset_as_measured() {
    let night_lux = 10_f32.powf(-3.135);
    let sunset_lux = (410.0_f32 * 585.0).sqrt();
    let twilight = |degrees: f32| {
        equinox_equator_light(degrees, 0.0).ambient_intensity - game::NIGHT_SKY_LIGHT
    };
    for (degrees, measured_lux) in [(-6.0, 10_f32.powf(0.53)), (-12.0, 10_f32.powf(-2.09))] {
        let measured = (measured_lux - night_lux) / sunset_lux;
        let ratio = twilight(degrees) / twilight(-0.833);
        assert!(
            (ratio / measured - 1.0).abs() < 0.2,
            "{ratio} of sunset at {degrees} degrees, measured {measured}",
        );
    }
}

/// Twilight spans the same depression of the Sun on every world size.
#[test]
fn twilight_fades_over_the_same_solar_depression_on_every_world_size() {
    for degrees in [-1.0, -3.0, -6.0, -9.0, -12.0, -15.0] {
        let conditions = CelestialConditions {
            geographic_latitude_degrees: 0.0,
            celestial_latitude_degrees: 0.0,
            season_phase: 0.25,
            day_phase: 0.75 - degrees / 360.0,
            lunar_longitude_phase: 0.0,
        };
        let light = |width_m: f32| {
            celestial_lighting_at_height(
                WorldGeometry::new(f64::from(width_m), f64::from(width_m)).unwrap(),
                conditions,
                0.0,
            )
            .ambient_intensity
        };
        let reference = light(64_000.0);
        for width_m in [32_000.0, 128_000.0] {
            assert!(
                (light(width_m) / reference - 1.0).abs() < 1e-4,
                "{width_m} m world at {degrees} degrees",
            );
        }
    }
}

fn equinox_equator_light(
    sun_elevation_degrees: f32,
    lunar_longitude_phase: f32,
) -> game::CelestialLighting {
    celestial_lighting(CelestialConditions {
        geographic_latitude_degrees: 0.0,
        celestial_latitude_degrees: 0.0,
        season_phase: 0.25,
        day_phase: 0.75 - sun_elevation_degrees / 360.0,
        lunar_longitude_phase,
    })
}

/// Scene light's unit is the luminous solar constant, 133.3 klx (Darula,
/// Kittler and Gueymard 2005, Solar Energy 79), through a clear sky with the
/// Sun at the zenith.
#[test]
fn zenith_daylight_is_the_luminous_solar_constant_through_a_clear_sky() {
    let lux = 133.334e3 * game::zenith_clear_sky_light();
    let ratio = f64::from(game::ZENITH_DAYLIGHT_LUX) / lux;
    assert!((ratio - 1.0).abs() < 0.005, "{ratio}");
}

/// The Sun's beam dims toward the horizon by its luminous transmittance, which
/// a low Sun's near-infrared power does not raise. These are a 10 nm
/// integration of the beam's Rayleigh, aerosol (optical depth 0.103,
/// Ångström exponent 0.6) and Chappuis ozone extinction over the eye's
/// photopic sensitivity (CIE 1924) and a 5778 K solar spectrum, per unit of
/// the zenith beam's.
#[test]
fn direct_sunlight_dims_by_its_luminous_transmittance() {
    for (degrees, integrated) in [
        (10.0, 0.3563),
        (5.0, 0.1315),
        (3.0, 0.0509),
        (2.0, 0.0227),
        (1.0, 0.0063),
    ] {
        let beam = equinox_equator_light(degrees, 0.5).sun_intensity;
        assert!(
            (beam / integrated - 1.0).abs() < 0.12,
            "beam {beam} at {degrees} degrees, integrated {integrated}",
        );
    }
}

/// Clear-sky light on level ground follows the Sun's height through the
/// atmosphere: about 44% of the zenith Sun's at 30 degrees, and a few percent
/// close to the horizon.
#[test]
fn clear_sky_daylight_follows_the_suns_path_through_the_atmosphere() {
    let zenith = equinox_equator_light(90.0, 0.5).ambient_intensity;
    let ratio = |degrees: f32| equinox_equator_light(degrees, 0.5).ambient_intensity / zenith;

    assert!((0.35..0.55).contains(&ratio(30.0)), "{}", ratio(30.0));
    assert!(ratio(3.0) < 0.05, "{}", ratio(3.0));
}

/// A clear moonless sky lights the ground as a naturally starlit night is
/// measured, 10^-3.22 to 10^-3.05 lux (Hänel et al. 2018, J. Quant. Spectrosc.
/// Radiat. Transf. 205, Table 2), against `ZENITH_DAYLIGHT_LUX` from a zenith Sun.
#[test]
fn moonless_night_keeps_the_physical_ratio_of_starlight_to_daylight() {
    let zenith = equinox_equator_light(90.0, 0.5).ambient_intensity;
    let night_lux =
        game::ZENITH_DAYLIGHT_LUX * equinox_equator_light(-30.0, 0.0).ambient_intensity / zenith;

    assert!(
        (10_f32.powf(-3.22)..10_f32.powf(-3.05)).contains(&night_lux),
        "{night_lux} lux"
    );
}

/// The full Moon is 14 magnitudes fainter than the Sun.
#[test]
fn full_moonlight_keeps_its_physical_ratio_to_sunlight() {
    let zenith_sun = equinox_equator_light(90.0, 0.5).ambient_intensity;
    let full_moon_overhead = celestial_lighting(CelestialConditions {
        geographic_latitude_degrees: 0.0,
        celestial_latitude_degrees: 0.0,
        season_phase: 0.5,
        day_phase: 0.0,
        lunar_longitude_phase: 0.75,
    });
    let ratio = full_moon_overhead.moon_ambient_intensity / zenith_sun;

    assert!((1.5e-6..4e-6).contains(&ratio), "{ratio}");
}

/// Lunar soil scatters most light back toward the Sun, so a quarter Moon gives
/// about a tenth of the full Moon's light rather than half (Krisciunas and
/// Schaefer 1991, Publ. Astron. Soc. Pac. 103).
#[test]
fn lunar_phase_brightness_follows_the_moons_phase_curve() {
    assert!((game::lunar_phase_brightness(1.0) - 1.0).abs() < 1e-9);
    let quarter = game::lunar_phase_brightness(0.5);
    assert!((0.07..0.12).contains(&quarter), "{quarter}");
    assert!(game::lunar_phase_brightness(0.0) < 1e-3);
    assert!(game::lunar_phase_brightness(0.25) < quarter);
}

/// A disc crossing the horizon shows the circular segment above it: with its
/// centre a quarter of its radius up, 0.659 of the disc.
#[test]
fn disc_on_the_horizon_shows_its_circular_segment() {
    let radius_rad = 0.00465_f32;
    let centre: f64 = 0.25;
    let segment =
        0.5 + (centre * (1.0 - centre * centre).sqrt() + centre.asin()) / std::f64::consts::PI;
    let visible = game::celestial_disc_visibility_at_height(
        WorldGeometry::default(),
        0.0,
        centre as f32 * radius_rad.sin(),
        radius_rad,
    );
    assert!(
        (f64::from(visible) - segment).abs() < 0.002,
        "{visible} of the disc visible, segment {segment}",
    );
}

#[test]
fn direct_sun_uses_the_finite_disc_surface_horizon() {
    let angular_radius_rad = 0.00465_f32;
    let lighting = celestial_lighting(CelestialConditions {
        geographic_latitude_degrees: 0.0,
        celestial_latitude_degrees: 0.0,
        season_phase: 0.25,
        day_phase: 0.25 + 1.1 * angular_radius_rad / std::f32::consts::TAU,
        lunar_longitude_phase: 0.5,
    });

    assert!(lighting.sun_direction[2] > angular_radius_rad);
    let unoccluded = game::clear_sky_beam_transmittance(f64::from(lighting.sun_direction[2]), 1.0);
    assert!(
        lighting.sun_intensity > 0.999 * unoccluded,
        "{} of {unoccluded}",
        lighting.sun_intensity
    );
}

/// A raised receiver's direct light crosses the air below the horizon its
/// height has on Earth, 0.79 degrees down at 600 m, and ends where the Sun's
/// disc sets behind it, far above the small world's own horizon.
#[test]
fn raised_receivers_lose_the_sun_behind_their_earth_horizon() {
    let light = |degrees: f32| {
        celestial_lighting_at_height(
            WorldGeometry::default(),
            CelestialConditions {
                geographic_latitude_degrees: 0.0,
                celestial_latitude_degrees: 0.0,
                season_phase: 0.25,
                day_phase: 0.75 - degrees / 360.0,
                lunar_longitude_phase: 0.5,
            },
            600.0,
        )
        .sun_intensity
    };
    assert!(light(-0.4) > 0.0, "{}", light(-0.4));
    assert_eq!(light(-1.2), 0.0);
}

#[test]
fn receiver_height_changes_lunar_parallax_and_solar_overlap() {
    let world = WorldGeometry::default();
    let horizon_conditions = CelestialConditions {
        geographic_latitude_degrees: 0.0,
        celestial_latitude_degrees: 0.0,
        season_phase: 0.25,
        day_phase: 0.25,
        lunar_longitude_phase: 0.5,
    };
    let surface = celestial_lighting_at_height(world, horizon_conditions, 0.0);
    let canopy = celestial_lighting_at_height(world, horizon_conditions, 3_600.0);
    let below_datum = celestial_lighting_at_height(world, horizon_conditions, -900.0);
    assert!(
        surface
            .moon_direction
            .into_iter()
            .zip(below_datum.moon_direction)
            .any(|(surface, below)| (surface - below).abs() > 0.0001),
    );
    let direction_dot = surface
        .moon_direction
        .into_iter()
        .zip(canopy.moon_direction)
        .map(|(left, right)| left * right)
        .sum::<f32>()
        .clamp(-1.0, 1.0);
    let direction_change = direction_dot.acos();
    assert!(direction_change > 0.00452, "{direction_change}");

    let solar_node = 0.5104333;
    let eclipse_conditions = CelestialConditions {
        geographic_latitude_degrees: 0.0,
        celestial_latitude_degrees: 0.0,
        season_phase: (solar_node + 0.25) % 1.0,
        day_phase: 0.5 + 24.0 / 360.0,
        lunar_longitude_phase: solar_node,
    };
    let surface = celestial_lighting_at_height(world, eclipse_conditions, 0.0);
    let canopy = celestial_lighting_at_height(world, eclipse_conditions, 3_600.0);
    assert!(
        surface.solar_eclipse_fraction > 0.10,
        "{}",
        surface.solar_eclipse_fraction,
    );
    assert_eq!(canopy.solar_eclipse_fraction, 0.0);
}

#[test]
fn lunar_orbit_tilt_limits_eclipses_to_node_crossings() {
    let solar_node = 0.5104333;
    let off_node = (solar_node + 0.25) % 1.0;
    let new_moon_at_node = celestial_lighting(CelestialConditions {
        geographic_latitude_degrees: 0.0,
        celestial_latitude_degrees: 0.0,
        season_phase: (solar_node + 0.25) % 1.0,
        day_phase: 0.5,
        lunar_longitude_phase: solar_node,
    });
    let new_moon_off_node = celestial_lighting(CelestialConditions {
        geographic_latitude_degrees: 0.0,
        celestial_latitude_degrees: 0.0,
        season_phase: (off_node + 0.25) % 1.0,
        day_phase: 0.5,
        lunar_longitude_phase: off_node,
    });
    let full_moon_at_node = celestial_lighting(CelestialConditions {
        geographic_latitude_degrees: 0.0,
        celestial_latitude_degrees: 0.0,
        season_phase: (solar_node + 0.25) % 1.0,
        day_phase: 0.0,
        lunar_longitude_phase: (solar_node + 0.5) % 1.0,
    });
    let full_moon_off_node = celestial_lighting(CelestialConditions {
        geographic_latitude_degrees: 0.0,
        celestial_latitude_degrees: 0.0,
        season_phase: (off_node + 0.25) % 1.0,
        day_phase: 0.0,
        lunar_longitude_phase: (off_node + 0.5) % 1.0,
    });
    let direction_dot = |left: [f32; 3], right: [f32; 3]| {
        left.into_iter().zip(right).map(|(a, b)| a * b).sum::<f32>()
    };

    assert!(
        direction_dot(
            new_moon_off_node.sun_direction,
            new_moon_off_node.moon_direction
        ) < 0.999
    );
    assert!(new_moon_at_node.solar_eclipse_fraction > 0.9);
    assert_eq!(new_moon_off_node.solar_eclipse_fraction, 0.0);
    assert!(new_moon_at_node.sun_intensity < 0.25 * new_moon_off_node.sun_intensity);
    assert!(full_moon_at_node.lunar_umbra_fraction > 0.9);
    assert_eq!(full_moon_off_node.lunar_penumbra_fraction, 0.0);
    assert!(full_moon_at_node.moon_intensity < 0.25 * full_moon_off_node.moon_intensity);
    let redness = |color: [f32; 3]| color[0] / color[2];
    assert!(redness(full_moon_at_node.moon_color) > 2.0 * redness(full_moon_off_node.moon_color));
}

/// Moonlight is sunlight reflected by lunar soil, whose reflectance rises
/// toward the red, so outside eclipses it is a little redder than sunlight at
/// the same luminance.
#[test]
fn moonlight_is_sunlight_slightly_reddened_by_the_lunar_surface() {
    let solar_node = 0.5104333;
    let off_node = (solar_node + 0.25) % 1.0;
    let full_moon = celestial_lighting(CelestialConditions {
        geographic_latitude_degrees: 0.0,
        celestial_latitude_degrees: 0.0,
        season_phase: (off_node + 0.25) % 1.0,
        day_phase: 0.0,
        lunar_longitude_phase: (off_node + 0.5) % 1.0,
    });
    let [red, green, blue] = full_moon.moon_color;
    let [red_share, green_share, blue_share] = std::array::from_fn(|channel| {
        f64::from(full_moon.moon_color[channel]) / game::SUN_COLOR[channel]
    });

    assert_eq!(full_moon.lunar_penumbra_fraction, 0.0);
    assert!(
        red_share > green_share && green_share > blue_share,
        "{:?}",
        full_moon.moon_color
    );
    assert!(
        red_share < 1.25 && blue_share > 0.75,
        "{:?}",
        full_moon.moon_color
    );
    let luminance = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
    assert!((luminance - 1.0).abs() < 0.01, "{luminance}");
}

#[test]
fn world_year_has_two_paired_eclipse_seasons() {
    let world = WorldGeometry::default();
    let mut solar_eclipse_months = 0;
    let mut lunar_eclipse_months = 0;

    for month in 0..13 {
        let new_moon_seconds = (21.0 + 28.0 * f64::from(month)) * 86_400.0;
        let mut solar_eclipse_visible = false;
        for latitude_index in -45..=45 {
            for longitude_index in 0..48 {
                let position_m = Vector::new(
                    (world.width_m() as f32) * (longitude_index as f32 / 48.0 - 0.5),
                    (world.height_m() as f32) * latitude_index as f32 / 90.0,
                );
                let lighting = celestial_lighting(world_celestial_conditions_in_world(
                    world,
                    new_moon_seconds,
                    position_m,
                ));
                solar_eclipse_visible |=
                    lighting.sun_direction[2] > 0.0 && lighting.solar_eclipse_fraction > 0.01;
            }
        }
        solar_eclipse_months += usize::from(solar_eclipse_visible);

        let full_moon_seconds = (7.0 + 28.0 * f64::from(month)) * 86_400.0;
        let lighting = celestial_lighting(world_celestial_conditions_in_world(
            world,
            full_moon_seconds,
            Vector::ZERO,
        ));
        lunar_eclipse_months += usize::from(lighting.lunar_penumbra_fraction > 0.01);
    }

    assert_eq!(solar_eclipse_months, 2);
    assert_eq!(lunar_eclipse_months, 2);
}

/// A solar eclipse dims the clear sky's light with the uncovered share of the
/// Sun's disc, as it dims the beam.
#[test]
fn solar_eclipse_dims_sky_light_with_the_uncovered_sun() {
    let solar_node = 0.5104333;
    let light = celestial_lighting(CelestialConditions {
        geographic_latitude_degrees: 0.0,
        celestial_latitude_degrees: 0.0,
        season_phase: (solar_node + 0.25) % 1.0,
        day_phase: 0.5,
        lunar_longitude_phase: solar_node,
    });
    assert!(light.solar_eclipse_fraction > 0.9);
    let sky = light.ambient_intensity - game::NIGHT_SKY_LIGHT - light.moon_ambient_intensity;
    let uncovered = (1.0 - light.solar_eclipse_fraction) * light.sun_ambient_intensity;
    assert!(
        (sky / uncovered - 1.0).abs() < 0.01,
        "sky light {sky}, uncovered Sun's {uncovered}",
    );
}

/// At totality the ground keeps the light measured under the 21 August 2017
/// totality, 1/11,460 of daylight's in visible light (Bernhard and Petkov
/// 2019, Atmos. Chem. Phys. 19), not a sizeable share of daylight.
#[test]
fn total_solar_eclipse_keeps_the_measured_share_of_daylight() {
    let share = game::solar_eclipse_sky_share(1.0) * 11_460.0;
    assert!(
        (1.0 / 1.5..1.5).contains(&share),
        "{share} of the measured share"
    );
}

/// In Earth's umbra the Moon reflects sunlight refracted through Earth's limb,
/// deeply reddened along about twice the horizontal path, at the luminance of
/// its own colour.
#[test]
fn eclipsed_moon_takes_sunlight_reddened_through_earths_limb() {
    let light = celestial_lighting(world_celestial_conditions_in_world(
        WorldGeometry::default(),
        90.997_222_222_222_22 * 86_400.0,
        Vector::ZERO,
    ));
    assert!(light.lunar_umbra_fraction > 0.999);
    let [red, green, blue] = light.moon_color;
    let luminance = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
    assert!((luminance - 1.0).abs() < 0.01, "{luminance}");
    assert!(
        green < 0.1 * red && blue < 0.01 * red,
        "{:?}",
        light.moon_color
    );
}

#[test]
fn celestial_lighting_uses_the_connected_hemisphere_after_a_pole() {
    let world = WorldGeometry::default();
    let world_time_seconds = (0.25 - 0.0021) * 365.0 * 86_400.0;
    let ascending_y_m = 0.25 * (world.height_m() as f32);
    let descending_y_m = 0.75 * (world.height_m() as f32);
    let longitude_m = (0..360)
        .map(|index| (world.width_m() as f32) * (index as f32 / 360.0 - 0.5))
        .max_by(|left, right| {
            let sun_z = |longitude_m| {
                celestial_lighting(world_celestial_conditions_in_world(
                    world,
                    world_time_seconds,
                    Vector::new(longitude_m, ascending_y_m),
                ))
                .sun_direction[2]
            };
            sun_z(*left).total_cmp(&sun_z(*right))
        })
        .unwrap();
    let ascending = celestial_lighting(world_celestial_conditions_in_world(
        world,
        world_time_seconds,
        Vector::new(longitude_m, ascending_y_m),
    ));
    let descending = celestial_lighting(world_celestial_conditions_in_world(
        world,
        world_time_seconds,
        Vector::new(longitude_m, descending_y_m),
    ));

    assert!(ascending.sun_direction[2] > 0.6);
    assert!(
        descending.sun_direction[2] < -0.6,
        "connected hemisphere Sun direction: {:?}",
        descending.sun_direction,
    );
}

#[test]
fn solar_year_and_lunar_month_advance_independently() {
    let start = world_celestial_conditions_in_world(WorldGeometry::default(), 0.0, Vector::ZERO);
    let one_month_later = world_celestial_conditions_in_world(
        WorldGeometry::default(),
        28.0 * 86_400.0,
        Vector::ZERO,
    );
    let one_year_later = world_celestial_conditions_in_world(
        WorldGeometry::default(),
        365.0 * 86_400.0,
        Vector::ZERO,
    );

    assert!((one_month_later.season_phase - start.season_phase - 28.0 / 365.0).abs() < 0.0001);
    assert!((moon_phase(one_month_later) - moon_phase(start)).abs() < 0.0001);
    assert!((one_year_later.season_phase - start.season_phase).abs() < 0.0001);
    let annual_lunar_advance = (moon_phase(one_year_later) - moon_phase(start)).rem_euclid(1.0);
    assert!((annual_lunar_advance - 1.0 / 28.0).abs() < 0.0001);
}

#[test]
fn celestial_geometry_repeats_after_twenty_eight_years() {
    let world = WorldGeometry::default();
    let position_m = Vector::new(0.0, 10_000.0);
    let time_seconds = 11.75 * 86_400.0;
    let conditions_at = |offset_days| {
        world_celestial_conditions_in_world(
            world,
            time_seconds + offset_days * 86_400.0,
            position_m,
        )
    };
    let direction_difference = |left: [f32; 3], right: [f32; 3]| {
        left.into_iter()
            .zip(right)
            .map(|(left, right)| (left - right).abs())
            .sum::<f32>()
    };
    let start_conditions = conditions_at(0.0);
    let next_month_conditions = conditions_at(28.0);
    let start = celestial_lighting(start_conditions);
    let next_month = celestial_lighting(next_month_conditions);
    let next_year = celestial_lighting(conditions_at(365.0));
    let next_full_cycle = celestial_lighting(conditions_at(28.0 * 365.0));

    assert!((moon_phase(start_conditions) - moon_phase(next_month_conditions)).abs() < 0.0001);
    assert!(direction_difference(start.sun_direction, next_month.sun_direction) > 0.1);
    assert!(direction_difference(start.moon_direction, next_month.moon_direction) > 0.1);
    assert!(direction_difference(start.sun_direction, next_year.sun_direction) < 0.0001);
    assert!(direction_difference(start.moon_direction, next_year.moon_direction) > 0.01);
    assert!(direction_difference(start.sun_direction, next_full_cycle.sun_direction) < 0.0001);
    assert!(direction_difference(start.moon_direction, next_full_cycle.moon_direction) < 0.0001);
}

#[test]
fn moonlight_strength_follows_moon_elevation() {
    let overhead_conditions = CelestialConditions {
        geographic_latitude_degrees: 0.0,
        celestial_latitude_degrees: 0.0,
        season_phase: 0.5,
        day_phase: 0.0,
        lunar_longitude_phase: 0.75,
    };
    let overhead = celestial_lighting(overhead_conditions);
    let low = celestial_lighting(CelestialConditions {
        day_phase: 0.20,
        ..overhead_conditions
    });

    assert!(overhead.moon_direction[2] > low.moon_direction[2]);
    assert!(overhead.moon_intensity > 1.3 * low.moon_intensity);
}

#[test]
fn diffuse_moonlight_crosses_the_horizon_more_gradually_than_direct_moonlight() {
    let base = CelestialConditions {
        geographic_latitude_degrees: 0.0,
        celestial_latitude_degrees: 0.0,
        season_phase: 0.5,
        day_phase: 0.0,
        lunar_longitude_phase: 0.75,
    };
    let lighting_at_elevation = |elevation_degrees: f32| {
        let target_z = elevation_degrees.to_radians().sin();
        (0..=20_000)
            .map(|step| {
                celestial_lighting(CelestialConditions {
                    day_phase: step as f32 / 20_000.0,
                    ..base
                })
            })
            .min_by(|left, right| {
                (left.moon_direction[2] - target_z)
                    .abs()
                    .total_cmp(&(right.moon_direction[2] - target_z).abs())
            })
            .unwrap()
    };
    let below = lighting_at_elevation(-1.0);
    let above = lighting_at_elevation(1.0);
    let high = lighting_at_elevation(8.0);

    assert_eq!(below.moon_intensity, 0.0);
    assert!(below.moon_ambient_intensity > 0.0);
    assert!(below.moon_ambient_intensity < above.moon_ambient_intensity);
    assert!(above.moon_ambient_intensity < high.moon_ambient_intensity);
    assert!(
        above.moon_ambient_intensity - below.moon_ambient_intensity
            < 0.5 * (high.moon_ambient_intensity - below.moon_ambient_intensity),
    );
}

#[test]
fn seasonal_solar_declination_changes_high_latitude_noon_elevation() {
    let summer = celestial_lighting(CelestialConditions {
        geographic_latitude_degrees: 55.0,
        celestial_latitude_degrees: 55.0,
        season_phase: 0.5,
        day_phase: 0.5,
        lunar_longitude_phase: 0.25,
    });
    let winter = celestial_lighting(CelestialConditions {
        season_phase: 0.0,
        ..CelestialConditions {
            geographic_latitude_degrees: 55.0,
            celestial_latitude_degrees: 55.0,
            season_phase: 0.5,
            day_phase: 0.5,
            lunar_longitude_phase: 0.25,
        }
    });

    assert!(summer.sun_direction[2] > winter.sun_direction[2] + 0.5);
    assert!(summer.ambient_intensity > winter.ambient_intensity);
}

#[test]
fn climate_cycle_has_opposite_seasons_and_a_lagged_daily_temperature_peak() {
    let climate = ClimateConditions {
        annual_mean_air_temperature_c: 15.0,
        seasonal_temperature_range_c: 20.0,
        diurnal_temperature_range_c: 8.0,
        annual_mean_water_temperature_c: 15.0,
        seasonal_water_temperature_range_c: 20.0,
    };
    let northern_summer = current_air_temperature_c(
        climate,
        CelestialConditions {
            geographic_latitude_degrees: 55.0,
            celestial_latitude_degrees: 55.0,
            season_phase: 0.59,
            day_phase: 0.625,
            lunar_longitude_phase: 0.0,
        },
    );
    let northern_winter = current_air_temperature_c(
        climate,
        CelestialConditions {
            geographic_latitude_degrees: 55.0,
            celestial_latitude_degrees: 55.0,
            season_phase: 0.09,
            day_phase: 0.625,
            lunar_longitude_phase: 0.0,
        },
    );
    let southern_summer = current_air_temperature_c(
        climate,
        CelestialConditions {
            geographic_latitude_degrees: -55.0,
            celestial_latitude_degrees: -55.0,
            season_phase: 0.09,
            day_phase: 0.625,
            lunar_longitude_phase: 0.0,
        },
    );
    // Afternoon less predawn, which spans the daily cycle's peak and trough.
    let daily_range = |latitude: f32, season_phase: f32| {
        let at = |day_phase| {
            current_air_temperature_c(
                climate,
                CelestialConditions {
                    geographic_latitude_degrees: latitude,
                    celestial_latitude_degrees: latitude,
                    season_phase,
                    day_phase,
                    lunar_longitude_phase: 0.0,
                },
            )
        };
        at(0.625) - at(0.125)
    };

    assert!(northern_summer > northern_winter + 19.0);
    assert!((northern_summer - southern_summer).abs() < 0.01);
    // The daily range is its table value per unit of the day's first harmonic
    // of sunlight on level ground, which is one half at the equator at an
    // equinox, where the Sun passes overhead.
    assert!(
        (daily_range(0.0, 0.25) - 0.5 * 8.0).abs() < 0.05,
        "{}",
        daily_range(0.0, 0.25)
    );
    assert!(daily_range(55.0, 0.59) > 3.0 * daily_range(55.0, 0.09));
    assert!(daily_range(80.0, 0.0).abs() < f32::EPSILON);
}

#[test]
fn upper_air_climatology_has_muted_seasons_and_no_diurnal_cycle() {
    let climate = ClimateConditions {
        annual_mean_air_temperature_c: 15.0,
        seasonal_temperature_range_c: 20.0,
        diurnal_temperature_range_c: 8.0,
        annual_mean_water_temperature_c: 15.0,
        seasonal_water_temperature_range_c: 20.0,
    };
    let conditions = |season_phase, day_phase| CelestialConditions {
        geographic_latitude_degrees: 55.0,
        celestial_latitude_degrees: 55.0,
        season_phase,
        day_phase,
        lunar_longitude_phase: 0.0,
    };
    let summer = current_500_hpa_air_temperature_c(climate, conditions(0.59, 0.625));
    let summer_night = current_500_hpa_air_temperature_c(climate, conditions(0.59, 0.125));
    let winter = current_500_hpa_air_temperature_c(climate, conditions(0.09, 0.625));
    let surface_summer = current_air_temperature_c(climate, conditions(0.59, 0.625));
    let surface_winter = current_air_temperature_c(climate, conditions(0.09, 0.625));

    assert!((summer - summer_night).abs() < f32::EPSILON);
    assert!(summer > winter);
    assert!(summer - winter < 0.6 * (surface_summer - surface_winter));
    assert!(summer - winter > 0.4 * (surface_summer - surface_winter));
}

#[test]
fn geographic_latitude_suppresses_equatorial_temperature_seasons() {
    let climate = ClimateConditions {
        annual_mean_air_temperature_c: 15.0,
        seasonal_temperature_range_c: 20.0,
        diurnal_temperature_range_c: 0.0,
        annual_mean_water_temperature_c: 15.0,
        seasonal_water_temperature_range_c: 20.0,
    };
    let temperature = |geographic_latitude_degrees, season_phase| {
        current_air_temperature_c(
            climate,
            CelestialConditions {
                geographic_latitude_degrees,
                celestial_latitude_degrees: geographic_latitude_degrees,
                season_phase,
                day_phase: 0.5,
                lunar_longitude_phase: 0.0,
            },
        )
    };
    let equatorial_range = (temperature(0.0, 0.59) - temperature(0.0, 0.09)).abs();
    let high_latitude_range = (temperature(70.0, 0.59) - temperature(70.0, 0.09)).abs();

    assert!(equatorial_range < 0.25 * high_latitude_range);
}

#[test]
fn seasonal_temperature_is_continuous_across_the_equator() {
    let climate = ClimateConditions {
        annual_mean_air_temperature_c: 15.0,
        seasonal_temperature_range_c: 20.0,
        diurnal_temperature_range_c: 0.0,
        annual_mean_water_temperature_c: 15.0,
        seasonal_water_temperature_range_c: 20.0,
    };
    let temperature = |geographic_latitude_degrees| {
        current_air_temperature_c(
            climate,
            CelestialConditions {
                geographic_latitude_degrees,
                celestial_latitude_degrees: geographic_latitude_degrees,
                season_phase: 0.59,
                day_phase: 0.5,
                lunar_longitude_phase: 0.0,
            },
        )
    };

    assert!((temperature(1.0) - temperature(-1.0)).abs() < 0.05);
}

#[test]
fn aligned_sun_and_moon_produce_a_larger_tidal_range_than_quarter_phase() {
    let conditions = |day_phase, moon_phase| CelestialConditions {
        geographic_latitude_degrees: 45.0,
        celestial_latitude_degrees: 45.0,
        season_phase: 0.25,
        day_phase,
        lunar_longitude_phase: moon_phase,
    };
    let tide = TidalConditions {
        reference_range_m: 2.0,
        phase_offset: 0.0,
    };
    let range = |moon_phase| {
        tide_height_m(tide, conditions(0.5, moon_phase))
            - tide_height_m(tide, conditions(0.75, moon_phase))
    };

    assert!(range(0.0) > 1.9);
    assert!(range(0.0) > 2.5 * range(0.25).abs());
    assert!((range(0.0) - range(0.5)).abs() < 0.01);
}

#[test]
fn stateless_surface_climate_distinguishes_snow_polar_and_high_elevation_ice() {
    let cold = climate_surface(
        ClimateConditions {
            annual_mean_air_temperature_c: -30.0,
            seasonal_temperature_range_c: 18.0,
            diurnal_temperature_range_c: 4.0,
            annual_mean_water_temperature_c: -30.0,
            seasonal_water_temperature_range_c: 18.0,
        },
        CelestialConditions {
            geographic_latitude_degrees: 75.0,
            celestial_latitude_degrees: 75.0,
            season_phase: 0.09,
            day_phase: 0.5,
            lunar_longitude_phase: 0.0,
        },
        8.0,
        0.0,
        0.0,
        600.0,
    );
    let warm = climate_surface(
        ClimateConditions {
            annual_mean_air_temperature_c: 22.0,
            seasonal_temperature_range_c: 8.0,
            diurnal_temperature_range_c: 4.0,
            annual_mean_water_temperature_c: 22.0,
            seasonal_water_temperature_range_c: 8.0,
        },
        CelestialConditions {
            geographic_latitude_degrees: 15.0,
            celestial_latitude_degrees: 15.0,
            season_phase: 0.59,
            day_phase: 0.5,
            lunar_longitude_phase: 0.0,
        },
        8.0,
        0.0,
        0.0,
        600.0,
    );
    let ordinary_polar_cold = climate_surface(
        ClimateConditions {
            annual_mean_air_temperature_c: -8.0,
            seasonal_temperature_range_c: 18.0,
            diurnal_temperature_range_c: 4.0,
            annual_mean_water_temperature_c: -8.0,
            seasonal_water_temperature_range_c: 18.0,
        },
        CelestialConditions {
            geographic_latitude_degrees: 75.0,
            celestial_latitude_degrees: 75.0,
            season_phase: 0.09,
            day_phase: 0.5,
            lunar_longitude_phase: 0.0,
        },
        8.0,
        0.0,
        0.0,
        600.0,
    );
    let normal_pole = climate_surface(
        world_climate_conditions(90.0),
        CelestialConditions {
            geographic_latitude_degrees: 90.0,
            celestial_latitude_degrees: 90.0,
            season_phase: 0.09,
            day_phase: 0.5,
            lunar_longitude_phase: 0.0,
        },
        4.0,
        0.0,
        0.0,
        -3_000.0,
    );

    assert!(cold.seasonal_snow_cover > 0.8);
    assert!(cold.polar_ice_closure < 0.05);
    assert!(cold.solid_ice_cover > 0.8);
    assert!(ordinary_polar_cold.polar_ice_closure < 0.05);
    assert!(ordinary_polar_cold.solid_ice_cover > 0.8);
    assert!(normal_pole.polar_ice_closure > 0.99);
    assert!(normal_pole.solid_ice_cover > 0.99);
    assert!(warm.seasonal_snow_cover < 0.05);
    assert!(warm.polar_ice_closure < 0.05);
    assert!(warm.solid_ice_cover < 0.05);
}

#[test]
fn perennial_ice_does_not_follow_instantaneous_water_vapor() {
    let climate = ClimateConditions {
        annual_mean_air_temperature_c: -8.0,
        seasonal_temperature_range_c: 18.0,
        diurnal_temperature_range_c: 4.0,
        annual_mean_water_temperature_c: -8.0,
        seasonal_water_temperature_range_c: 18.0,
    };
    let conditions = CelestialConditions {
        geographic_latitude_degrees: 75.0,
        celestial_latitude_degrees: 75.0,
        season_phase: 0.09,
        day_phase: 0.5,
        lunar_longitude_phase: 0.0,
    };
    let dry = climate_surface(climate, conditions, 0.0, 0.0, 0.0, 600.0);
    let humid = climate_surface(climate, conditions, 25.0, 0.0, 0.0, 600.0);

    assert_eq!(dry.solid_ice_cover, humid.solid_ice_cover);
}

#[test]
fn sea_ice_responds_to_seasonal_water_temperature() {
    let climate = world_climate_conditions(75.0);
    let conditions = |season_phase| CelestialConditions {
        geographic_latitude_degrees: 75.0,
        celestial_latitude_degrees: 75.0,
        season_phase,
        day_phase: 0.5,
        lunar_longitude_phase: 0.0,
    };
    let summer = climate_surface(climate, conditions(0.675), 8.0, 0.0, 0.0, -1_000.0);
    let winter = climate_surface(climate, conditions(0.175), 8.0, 0.0, 0.0, -1_000.0);

    assert!(winter.polar_ice_closure > summer.polar_ice_closure + 0.5);
}

#[test]
fn snow_cover_and_sea_ice_can_occur_independently() {
    let conditions = CelestialConditions {
        geographic_latitude_degrees: 90.0,
        celestial_latitude_degrees: 90.0,
        season_phase: 0.0,
        day_phase: 0.625,
        lunar_longitude_phase: 0.0,
    };
    let frozen_water_climate = ClimateConditions {
        annual_mean_air_temperature_c: 4.0,
        seasonal_temperature_range_c: 0.0,
        diurnal_temperature_range_c: 0.0,
        annual_mean_water_temperature_c: -4.0,
        seasonal_water_temperature_range_c: 0.0,
    };
    let bare_warm_land = climate_surface(frozen_water_climate, conditions, 0.0, 24.0, 0.0, 0.0);
    let frozen_sea = climate_surface(frozen_water_climate, conditions, 0.0, 24.0, 0.0, -1_000.0);
    assert!(frozen_sea.polar_ice_closure > 0.95);
    assert!(
        bare_warm_land.seasonal_snow_cover < 0.05,
        "warm land snow {}",
        bare_warm_land.seasonal_snow_cover
    );

    let open_water_climate = ClimateConditions {
        annual_mean_air_temperature_c: 4.0,
        seasonal_temperature_range_c: 0.0,
        diurnal_temperature_range_c: 0.0,
        annual_mean_water_temperature_c: 4.0,
        seasonal_water_temperature_range_c: 0.0,
    };
    let snowy_cold_land = climate_surface(open_water_climate, conditions, 8.0, -12.0, 1.0, 0.0);
    let open_sea = climate_surface(open_water_climate, conditions, 8.0, -12.0, 1.0, -1_000.0);
    assert!(snowy_cold_land.seasonal_snow_cover > 0.8);
    assert!(open_sea.polar_ice_closure < 0.05);
}

#[test]
fn sea_ice_is_not_a_direct_function_of_ocean_depth() {
    let climate = ClimateConditions {
        annual_mean_air_temperature_c: -8.0,
        seasonal_temperature_range_c: 0.0,
        diurnal_temperature_range_c: 0.0,
        annual_mean_water_temperature_c: -8.0,
        seasonal_water_temperature_range_c: 0.0,
    };
    let conditions = CelestialConditions {
        geographic_latitude_degrees: 75.0,
        celestial_latitude_degrees: 75.0,
        season_phase: 0.0,
        day_phase: 0.5,
        lunar_longitude_phase: 0.0,
    };
    let shallow = climate_surface(climate, conditions, 8.0, 0.0, 0.0, -10.0);
    let deep = climate_surface(climate, conditions, 8.0, 0.0, 0.0, -3_000.0);

    assert_eq!(shallow.polar_ice_closure, deep.polar_ice_closure);
}

#[test]
fn acute_air_temperature_modulates_snow_without_becoming_ground_temperature() {
    let climate = ClimateConditions {
        annual_mean_air_temperature_c: -1.0,
        seasonal_temperature_range_c: 0.0,
        diurnal_temperature_range_c: 0.0,
        annual_mean_water_temperature_c: -1.0,
        seasonal_water_temperature_range_c: 0.0,
    };
    let conditions = CelestialConditions {
        geographic_latitude_degrees: 60.0,
        celestial_latitude_degrees: 60.0,
        season_phase: 0.0,
        day_phase: 0.5,
        lunar_longitude_phase: 0.0,
    };
    let cold = climate_surface(climate, conditions, 8.0, -12.0, 0.0, 0.0);
    let mild = climate_surface(climate, conditions, 8.0, 0.0, 0.0, 0.0);
    let warm = climate_surface(climate, conditions, 8.0, 12.0, 0.0, 0.0);

    assert!(cold.seasonal_snow_cover > mild.seasonal_snow_cover);
    assert!(mild.seasonal_snow_cover > warm.seasonal_snow_cover);
    assert!(cold.ground_temperature_c - warm.ground_temperature_c > -12.0);
    assert!(cold.ground_temperature_c - warm.ground_temperature_c < 0.0);
}

#[test]
fn winter_snow_cover_continues_increasing_toward_the_pole() {
    let snow_cover = |latitude| {
        let conditions = CelestialConditions {
            geographic_latitude_degrees: latitude,
            celestial_latitude_degrees: latitude,
            season_phase: 0.13,
            day_phase: 0.125,
            lunar_longitude_phase: 0.0,
        };
        climate_surface(
            world_climate_conditions(latitude),
            conditions,
            8.0,
            0.0,
            0.0,
            0.0,
        )
        .seasonal_snow_cover
    };
    let temperate = snow_cover(45.0);
    let subpolar = snow_cover(60.0);
    let polar = snow_cover(75.0);

    assert!(
        subpolar > temperate + 0.25,
        "temperate {temperate}, subpolar {subpolar}, polar {polar}"
    );
    assert!(polar >= subpolar);
}

#[test]
fn snow_moisture_is_relative_to_local_air_temperature() {
    let conditions = CelestialConditions {
        geographic_latitude_degrees: 0.0,
        celestial_latitude_degrees: 0.0,
        season_phase: 0.0,
        day_phase: 0.625,
        lunar_longitude_phase: 0.0,
    };
    let cold_air = climate_surface(
        ClimateConditions {
            annual_mean_air_temperature_c: -8.333,
            seasonal_temperature_range_c: 0.0,
            diurnal_temperature_range_c: 0.0,
            annual_mean_water_temperature_c: -8.333,
            seasonal_water_temperature_range_c: 0.0,
        },
        conditions,
        2.0,
        -6.667,
        0.0,
        0.0,
    );
    let warm_air = climate_surface(
        ClimateConditions {
            annual_mean_air_temperature_c: -13.333,
            seasonal_temperature_range_c: 0.0,
            diurnal_temperature_range_c: 0.0,
            annual_mean_water_temperature_c: -13.333,
            seasonal_water_temperature_range_c: 0.0,
        },
        conditions,
        2.0,
        13.333,
        0.0,
        0.0,
    );

    assert!((cold_air.ground_temperature_c - warm_air.ground_temperature_c).abs() < 0.001);
    assert!(cold_air.air_temperature_c < warm_air.air_temperature_c - 10.0);
    assert!(cold_air.seasonal_snow_cover > warm_air.seasonal_snow_cover + 0.30);
}

#[test]
fn temperate_january_snow_can_coexist_with_open_water() {
    let climate = world_climate_conditions(45.0);
    let conditions = CelestialConditions {
        geographic_latitude_degrees: 45.0,
        celestial_latitude_degrees: 45.0,
        season_phase: 0.09,
        day_phase: 0.125,
        lunar_longitude_phase: 0.0,
    };
    let land = climate_surface(climate, conditions, 7.0, -6.0, 1.0, 0.0);
    let sea = climate_surface(climate, conditions, 7.0, -6.0, 1.0, -100.0);

    assert!(land.seasonal_snow_cover > 0.5);
    assert!(sea.polar_ice_closure < 0.05);
}

#[test]
fn temperate_winter_climate_retains_snow_beyond_sea_ice() {
    let latitude = 49.0;
    let conditions = CelestialConditions {
        geographic_latitude_degrees: latitude,
        celestial_latitude_degrees: latitude,
        season_phase: 0.09,
        day_phase: 0.125,
        lunar_longitude_phase: 0.0,
    };
    let climate = world_climate_conditions(latitude);
    let land = climate_surface(climate, conditions, 7.0, 0.0, 0.0, 0.0);
    let sea = climate_surface(climate, conditions, 7.0, 0.0, 0.0, -100.0);
    let farther_temperate_snow = climate_surface(
        world_climate_conditions(45.0),
        CelestialConditions {
            geographic_latitude_degrees: 45.0,
            celestial_latitude_degrees: 45.0,
            ..conditions
        },
        7.0,
        0.0,
        0.0,
        0.0,
    );

    assert!(land.seasonal_snow_cover > 0.60);
    assert!(farther_temperate_snow.seasonal_snow_cover > 0.35);
    assert!(sea.polar_ice_closure < 0.05);
}

#[test]
fn polar_sea_ice_covers_the_observed_share_of_the_sea_in_late_winter_and_summer() {
    // NOAA OISST v2 1991–2020 ice concentration, the zonal ocean mean averaged
    // over the hemispheres with ocean at that latitude, the southern calendar
    // shifted by six months: latitude, late winter (February–March) and late
    // summer (August–September).
    let observed = [
        (60.0, 0.30, 0.00),
        (65.0, 0.58, 0.05),
        (70.0, 0.77, 0.19),
        (75.0, 0.84, 0.39),
        (80.0, 0.90, 0.57),
        (85.0, 0.99, 0.90),
    ];
    let world = WorldGeometry::default();
    let epoch_phase = world_celestial_conditions(0.0).season_phase;
    let world_time_seconds = |season_phase: f32| {
        f64::from((season_phase - epoch_phase).rem_euclid(1.0)) * 365.0 * 86_400.0
    };
    for (latitude, late_winter, late_summer) in observed {
        let mut sea = 0;
        let mut frozen = [0, 0];
        for seed in terrain_population_seeds(16) {
            for hemisphere in [-1.0, 1.0] {
                for longitude_index in 0..64 {
                    let position = Vector::new(
                        (world.width_m() as f32) * (longitude_index as f32 / 64.0 - 0.5),
                        hemisphere * (world.height_m() as f32) * latitude / 180.0,
                    );
                    if procedural_terrain_elevation_m_in_world(world, seed, position) >= 0.0 {
                        continue;
                    }
                    sea += 1;
                    // The southern seasons lag the northern by half a year.
                    let southern_lag = if hemisphere < 0.0 { 0.5 } else { 0.0 };
                    for (season, season_phase) in [0.195, 0.695].into_iter().enumerate() {
                        let time_seconds = world_time_seconds(season_phase + southern_lag);
                        if procedural_ground_elevation_m(world, seed, time_seconds, position) >= 0.0
                        {
                            frozen[season] += 1;
                        }
                    }
                }
            }
        }
        for (frozen, observed_share) in frozen.into_iter().zip([late_winter, late_summer]) {
            let share = frozen as f32 / sea as f32;
            assert!(
                (share - observed_share).abs() <= 0.15,
                "{latitude}°: {share:.2} of {sea} sea points frozen, observed {observed_share}",
            );
        }
    }
}

#[test]
fn cold_precipitation_adds_fresh_snow() {
    let climate = world_climate_conditions(45.0);
    let conditions = CelestialConditions {
        geographic_latitude_degrees: 45.0,
        celestial_latitude_degrees: 45.0,
        season_phase: 0.09,
        day_phase: 0.125,
        lunar_longitude_phase: 0.0,
    };
    let dry = climate_surface(climate, conditions, 7.0, -4.0, 0.0, 0.0);
    let snowing = climate_surface(climate, conditions, 7.0, -4.0, 1.0, 0.0);

    assert!(snowing.seasonal_snow_cover > dry.seasonal_snow_cover + 0.25);
}

#[test]
fn temperate_winter_snow_retreats_during_the_warm_part_of_the_day() {
    let climate = world_climate_conditions(45.0);
    let conditions = |day_phase| CelestialConditions {
        geographic_latitude_degrees: 45.0,
        celestial_latitude_degrees: 45.0,
        season_phase: 0.09,
        day_phase,
        lunar_longitude_phase: 0.0,
    };
    let cold_night = climate_surface(climate, conditions(0.125), 7.0, -2.0, 0.6, 0.0);
    let warm_afternoon = climate_surface(climate, conditions(0.625), 7.0, -2.0, 0.6, 0.0);

    assert!(cold_night.seasonal_snow_cover > warm_afternoon.seasonal_snow_cover + 0.15);
}

#[test]
fn day_night_temperature_changes_precipitation() {
    let climate = world_climate_conditions(45.0);
    let conditions = |day_phase| CelestialConditions {
        geographic_latitude_degrees: 45.0,
        celestial_latitude_degrees: 45.0,
        season_phase: 0.09,
        day_phase,
        lunar_longitude_phase: 0.0,
    };
    let primary = AtmospherePrimary {
        pressure_hpa: 990.0,
        pressure_potential_gradient_hpa_per_m: Vector::new(0.0015, 0.0),
        synoptic_pressure_potential_gradient_hpa_per_m: Vector::new(0.0005, 0.0),
        surface_gust_signal: 0.0,
        surface_air_temperature_anomaly_c: 0.0,
        air_temperature_500_hpa_c: -30.0,
        local_temperature_gradient_c_per_m: Vector::new(0.0005, 0.0),
        water_vapor_g_kg: 4.0,
        surface_wind_convergence_per_s: 0.01,
        surface_wind_strain_per_s: 0.0,
        climate_air_temperature_gradient_c_per_m: Vector::ZERO,
        climate_band: Default::default(),
    };
    let night = derive_weather(primary, climate, conditions(0.125));
    let afternoon = derive_weather(primary, climate, conditions(0.625));

    assert!(afternoon.surface_air_temperature_c > night.surface_air_temperature_c + 4.0);
    assert!(night.rain_intensity > afternoon.rain_intensity + 0.5);
}

#[test]
fn evolving_moisture_does_not_breathe_with_the_daily_temperature_cycle() {
    let position_m = Vector::new(0.0, 16_000.0);
    let half_day_ticks = 12 * 60 * 60 * 60;
    // Northern summer, whose sunlight drives the land's widest daily range.
    let summer_day = 182;
    let mut afternoon_temperature_c = 0.0;
    let mut night_temperature_c = 0.0;
    let mut afternoon_water_vapor_g_kg = 0.0;
    let mut night_water_vapor_g_kg = 0.0;
    // Enough summers that the means' sampling error stays well below the bound.
    let sample_count = 1024;

    for sample in 0..sample_count {
        let seed = sample % 4;
        let summer_tick = (summer_day + sample / 4 * 365) * 2 * half_day_ticks;
        let afternoon =
            procedural_world_environment(WorldGeometry::default(), seed, summer_tick, position_m);
        let night = procedural_world_environment(
            WorldGeometry::default(),
            seed,
            summer_tick + half_day_ticks,
            position_m,
        );
        afternoon_temperature_c += afternoon.surface_climate.air_temperature_c;
        night_temperature_c += night.surface_climate.air_temperature_c;
        afternoon_water_vapor_g_kg += afternoon.weather.primary.water_vapor_g_kg;
        night_water_vapor_g_kg += night.weather.primary.water_vapor_g_kg;
    }

    let samples = sample_count as f32;
    afternoon_temperature_c /= samples;
    night_temperature_c /= samples;
    afternoon_water_vapor_g_kg /= samples;
    night_water_vapor_g_kg /= samples;

    assert!(
        afternoon_temperature_c > night_temperature_c + 3.0,
        "afternoon {afternoon_temperature_c}, night {night_temperature_c}"
    );
    assert!(
        (afternoon_water_vapor_g_kg - night_water_vapor_g_kg).abs()
            < 0.10 * afternoon_water_vapor_g_kg
    );
}

#[test]
fn astronomical_tide_changes_authoritative_water_depth() {
    let seed = 0x5eed;
    let position_m = (-32..=32)
        .flat_map(|x| (-32..=32).map(move |y| Vector::new(x as f32 * 128.0, y as f32 * 128.0)))
        .find(|position_m| procedural_terrain_elevation_m(seed, *position_m) < -3.0)
        .expect("representative region should contain deep water");
    let still_depth_m = |tick| {
        game::procedural_world_environment(WorldGeometry::default(), seed, tick, position_m)
            .environment
            .water_depth_m
    };
    let high_tide_depth = still_depth_m(0);
    let six_hours_in_ticks = 6 * 60 * 60 * 60;
    let low_tide_depth = still_depth_m(six_hours_in_ticks);

    assert!((high_tide_depth - low_tide_depth).abs() > 0.1);
}

#[test]
fn normal_polar_climate_closes_water_across_the_pole() {
    let world = WorldGeometry::default();
    let seed = 0x5eed;
    let latitude = -90.0;
    let annual_mean = world_climate_conditions(latitude).annual_mean_air_temperature_c;
    let mut water_samples = 0;

    for longitude_index in 0..512 {
        let position = Vector::new(
            (world.width_m() as f32) * (longitude_index as f32 / 512.0 - 0.5),
            -0.5 * (world.height_m() as f32),
        );
        if procedural_terrain_elevation_m_in_world(world, seed, position) >= 0.0 {
            continue;
        }
        water_samples += 1;
        assert!(
            procedural_solid_surface_elevation_m_in_world(
                world,
                seed,
                position,
                annual_mean,
                annual_mean,
            ) > 0.0,
            "open water at polar longitude index {longitude_index}",
        );
    }

    assert!(water_samples > 128);
}

/// Along the last degree of latitude before both poles no water is left to sail
/// on at any longitude, season or tide, for a range of seeds. That band is
/// 356 m wide, far more than a boat slides over ice.
#[test]
fn ice_closes_the_way_past_both_poles_all_year() {
    let world = WorldGeometry::default();
    let mut sea_samples = 0;
    for (seed_index, seed) in terrain_population_seeds(8).enumerate() {
        for month in 0..12 {
            // The odd hours step through the tide.
            let world_time_seconds = f64::from(month) * (30.4 + 5.0 / 24.0) * 86_400.0;
            for latitude in [-90.0, -89.5, -89.0, 89.0, 89.5, 90.0] {
                for longitude_index in 0..32 {
                    // Seeds and months sample between each other's longitudes.
                    let longitude =
                        longitude_index as f32 + (seed_index as f32 + month as f32 / 12.0) / 8.0;
                    let position = Vector::new(
                        (world.width_m() as f32) * (longitude / 32.0 - 0.5),
                        (world.height_m() as f32) * latitude / 180.0,
                    );
                    if procedural_terrain_elevation_m_in_world(world, seed, position) < 0.0 {
                        sea_samples += 1;
                    }
                    assert_eq!(
                        procedural_water_depth_m_in_world(
                            world,
                            seed,
                            world_time_seconds,
                            position
                        ),
                        0.0,
                        "seed {seed}, month {month}, {latitude}° at {position:?}",
                    );
                }
            }
        }
    }
    assert!(sea_samples > 9_000, "only {sea_samples} sea samples");
}

/// At 74–76° the ice on the shore, as high as the tide reaches, comes and goes
/// with the sea's, and ground just above it carries none, while at 80° glaciers
/// stay on ground 300 m high, in both hemispheres.
#[test]
fn polar_shores_gain_and_lose_ice_while_glaciers_stay() {
    let world = WorldGeometry::default();
    let epoch_phase = world_celestial_conditions(0.0).season_phase;
    let world_time_seconds = |season_phase: f32| {
        f64::from((season_phase - epoch_phase).rem_euclid(1.0)) * 365.0 * 86_400.0
    };
    let mut shores = 0;
    let mut frozen_shores = [0, 0];
    let mut low_ground = 0;
    let mut high_ground = 0;
    for seed in terrain_population_seeds(16) {
        for hemisphere in [-1.0, 1.0] {
            let southern_lag = if hemisphere < 0.0 { 0.5 } else { 0.0 };
            let [winter, summer] =
                [0.175, 0.675].map(|phase| world_time_seconds(phase + southern_lag));
            for column in 0..512 {
                for latitude in [74.0, 75.0, 76.0, 80.0] {
                    let position = Vector::new(
                        (world.width_m() as f32) * (column as f32 / 512.0 - 0.5),
                        hemisphere * (world.height_m() as f32) * latitude / 180.0,
                    );
                    let bedrock_m = procedural_terrain_elevation_m_in_world(world, seed, position);
                    let ground_m =
                        |time| procedural_ground_elevation_m(world, seed, time, position);
                    if latitude < 80.0 && (0.0..1.0).contains(&bedrock_m) {
                        shores += 1;
                        frozen_shores[0] += u32::from(ground_m(winter) > bedrock_m);
                        frozen_shores[1] += u32::from(ground_m(summer) > bedrock_m);
                    } else if latitude < 80.0 && (2.0..60.0).contains(&bedrock_m) {
                        low_ground += 1;
                        assert_eq!(ground_m(winter), bedrock_m, "winter at {position:?}");
                        assert_eq!(ground_m(summer), bedrock_m, "summer at {position:?}");
                    } else if latitude >= 80.0 && bedrock_m > 300.0 {
                        high_ground += 1;
                        assert!(ground_m(winter) > bedrock_m + 3.0, "winter at {position:?}");
                        assert_eq!(ground_m(winter), ground_m(summer), "at {position:?}");
                    }
                }
            }
        }
    }
    assert!(
        shores >= 20 && low_ground >= 100 && high_ground >= 20,
        "only {shores} shores, {low_ground} low and {high_ground} high places",
    );
    assert!(
        frozen_shores[0] > frozen_shores[1] + shores / 4,
        "{frozen_shores:?} of {shores} shores frozen in winter and summer",
    );
}

/// Deep water between polar islands, with land within 800 m on opposite sides,
/// freezes in late winter as the open sea does.
#[test]
fn deep_water_between_polar_islands_freezes_in_winter() {
    let world = WorldGeometry::default();
    let epoch_phase = world_celestial_conditions(0.0).season_phase;
    let winter_seconds = f64::from((0.175 - epoch_phase).rem_euclid(1.0)) * 365.0 * 86_400.0;
    let mut sounds = 0;
    let mut frozen = 0;
    for seed in terrain_population_seeds(16) {
        let bedrock_m = |position| procedural_terrain_elevation_m_in_world(world, seed, position);
        for column in 0..512 {
            for latitude in [72.0, 73.0, 74.0, 75.0, 76.0] {
                let position = Vector::new(
                    (world.width_m() as f32) * (column as f32 / 512.0 - 0.5),
                    (world.height_m() as f32) * latitude / 180.0,
                );
                let land_towards = |direction: Vector| {
                    (1..=4).any(|step| bedrock_m(position + 200.0 * step as f32 * direction) > 0.0)
                };
                let enclosed = |axis| land_towards(axis) && land_towards(-axis);
                if bedrock_m(position) > -40.0 || !(enclosed(Vector::X) || enclosed(Vector::Y)) {
                    continue;
                }
                sounds += 1;
                let ground_m = procedural_ground_elevation_m(world, seed, winter_seconds, position);
                frozen += u32::from(ground_m > 0.0);
            }
        }
    }
    assert!(
        sounds >= 20 && frozen > sounds * 3 / 4,
        "{frozen} of {sounds} deep sounds frozen",
    );
}

#[test]
fn cold_surface_water_freezes_over_shallow_and_deep_ocean() {
    let seed = 0x5eed;
    let shallow_position_m = (-128..=128)
        .flat_map(|x| (-128..=128).map(move |y| Vector::new(x as f32 * 32.0, y as f32 * 32.0)))
        .find(|position_m| {
            (-12.0..=-8.0).contains(&procedural_terrain_elevation_m(seed, *position_m))
        })
        .expect("representative region should contain shallow water");
    let deep_position_m = (-32..=32)
        .flat_map(|x| (-32..=32).map(move |y| Vector::new(x as f32 * 128.0, y as f32 * 128.0)))
        .find(|position_m| procedural_terrain_elevation_m(seed, *position_m) < -1_000.0)
        .expect("representative region should contain deep ocean");

    for temperature_c in [-20.0, -30.0] {
        for position_m in [shallow_position_m, deep_position_m] {
            let ice_elevation_m = procedural_solid_surface_elevation_m(
                seed,
                position_m,
                temperature_c,
                temperature_c,
            );
            assert!(
                ice_elevation_m > 0.0,
                "{temperature_c} °C at {position_m:?}"
            );
        }
    }
}

#[test]
fn polar_ice_front_has_frozen_and_open_deep_water_at_one_latitude() {
    let world = WorldGeometry::default();
    let seed = 0x5eed;
    let epoch_phase = world_celestial_conditions(0.0).season_phase;
    let winter_seconds = f64::from((0.09 - epoch_phase).rem_euclid(1.0)) * 365.0 * 86_400.0;
    let mixed_latitude = (65..90).find(|latitude| {
        let latitude = *latitude as f32;
        let mut frozen_deep_water = 0;
        let mut open_deep_water = 0;

        for longitude_index in 0..512 {
            let position = Vector::new(
                (world.width_m() as f32) * (longitude_index as f32 / 512.0 - 0.5),
                (world.height_m() as f32) * latitude / 180.0,
            );
            let bedrock = procedural_terrain_elevation_m_in_world(world, seed, position);
            if bedrock > -200.0 {
                continue;
            }
            let solid = procedural_ground_elevation_m(world, seed, winter_seconds, position);
            if solid >= 0.0 {
                frozen_deep_water += 1;
            } else {
                open_deep_water += 1;
            }
        }

        frozen_deep_water >= 8 && open_deep_water >= 8
    });

    assert!(
        mixed_latitude.is_some(),
        "no spatially varied polar edge found"
    );
}

#[test]
fn warm_surface_water_does_not_close_the_deep_ocean() {
    let seed = 0x5eed;
    let position_m = (-32..=32)
        .flat_map(|x| (-32..=32).map(move |y| Vector::new(x as f32 * 128.0, y as f32 * 128.0)))
        .find(|position_m| procedural_terrain_elevation_m(seed, *position_m) < -1_000.0)
        .expect("representative region should contain deep ocean");
    let ice_elevation_m = procedural_solid_surface_elevation_m(seed, position_m, -5.0, 8.0);

    assert!(ice_elevation_m < 0.0);
}

#[test]
fn procedural_weather_composes_shared_wind_clouds_and_rain() {
    let position_m = Vector::new(12.0, -7.0);
    let mut clear_samples = 0;
    let mut rainy_samples = 0;
    let mut instability_range = (1.0_f32, 0.0_f32);
    let mut high_cloud_samples = 0;
    let mut full_wind_change = 0.0;
    let mut upper_cloud_wind_change = 0.0;

    for seed in 0..1_024 {
        let weather = procedural_weather(seed, 12_345, position_m);
        assert_eq!(weather, procedural_weather(seed, 12_345, position_m));
        assert_eq!(
            weather.wind_velocity_m_s,
            procedural_unsheltered_wind_velocity_m_s(seed, 12_345, position_m)
        );
        let later_weather = procedural_weather(seed, 12_405, position_m);
        full_wind_change += (later_weather.wind_velocity_m_s - weather.wind_velocity_m_s).length();
        upper_cloud_wind_change +=
            (later_weather.upper_wind_velocity_m_s - weather.upper_wind_velocity_m_s).length();
        assert_eq!(
            weather.cloudiness,
            procedural_cloud_cover(seed, 12_345, position_m)
        );
        assert!(weather.relative_humidity >= 0.0);
        assert!((0.0..=1.0).contains(&weather.lift));
        assert!((0.0..=1.0).contains(&weather.instability));
        assert!((0.0..=1.0).contains(&weather.upper_cloudiness));
        assert!((0.0..=1.0).contains(&weather.rain_intensity));
        if weather.rain_intensity > 0.0 {
            assert!(weather.cloudiness > 0.7);
        }
        clear_samples += usize::from(weather.rain_intensity == 0.0);
        rainy_samples += usize::from(weather.rain_intensity > 0.0);
        instability_range.0 = instability_range.0.min(weather.instability);
        instability_range.1 = instability_range.1.max(weather.instability);
        high_cloud_samples += usize::from(weather.upper_cloudiness > 0.0);
    }

    assert!(clear_samples > rainy_samples);
    assert!(rainy_samples > 0);
    assert!(instability_range.0 < 0.25, "{instability_range:?}");
    assert!(instability_range.1 > 0.75, "{instability_range:?}");
    assert!(high_cloud_samples > 0);
    assert!(high_cloud_samples < 1_024);
    assert!(
        upper_cloud_wind_change < full_wind_change,
        "upper/full wind change ratio was {}",
        upper_cloud_wind_change / full_wind_change,
    );
}

#[test]
fn aggregate_cloud_cover_is_locally_coherent_and_regionally_varied() {
    let origin_m = Vector::new(12.0, -7.0);
    let nearby_m = origin_m + Vector::new(256.0, 0.0);
    let regional_m = origin_m + Vector::new(8_192.0, 0.0);
    let mut nearby_difference = 0.0;
    let mut regional_difference = 0.0;

    for seed in 0..512 {
        let origin = procedural_weather(seed, 12_345, origin_m).upper_cloudiness;
        nearby_difference +=
            (procedural_weather(seed, 12_345, nearby_m).upper_cloudiness - origin).abs();
        regional_difference +=
            (procedural_weather(seed, 12_345, regional_m).upper_cloudiness - origin).abs();
    }

    let nearby_mean_difference = nearby_difference / 512.0;
    let regional_mean_difference = regional_difference / 512.0;
    assert!(
        regional_mean_difference > 0.05,
        "{regional_mean_difference}",
    );
    assert!(
        nearby_mean_difference < 0.25 * regional_mean_difference,
        "nearby {nearby_mean_difference}, regional {regional_mean_difference}",
    );
}

#[test]
fn procedural_weather_upper_wind_is_seeded_coherent_and_faster_aloft() {
    let position_m = Vector::new(12.0, -7.0);
    let mut sea_speed_sum = 0.0;
    let mut upper_speed_sum = 0.0;
    let mut alignment_sum = 0.0;
    let mut samples = 0;
    let mut sheared_samples = 0;

    for seed in 0..1_024 {
        let weather = procedural_weather(seed, 12_345, position_m);
        assert_eq!(weather, procedural_weather(seed, 12_345, position_m));

        let sea = weather.wind_velocity_m_s;
        let upper = weather.upper_wind_velocity_m_s;
        if sea.length() < 1.0 || upper.length() < 1.0 {
            continue;
        }

        sea_speed_sum += sea.length();
        upper_speed_sum += upper.length();
        alignment_sum += sea.normalize().dot(upper.normalize());
        sheared_samples += usize::from((sea - upper).length() > 0.01);
        samples += 1;
    }

    assert!(samples > 900);
    assert!(
        upper_speed_sum > sea_speed_sum,
        "upper/sea speed ratio was {}",
        upper_speed_sum / sea_speed_sum,
    );
    let average_alignment = alignment_sum / samples as f32;
    assert!(average_alignment > 0.85, "{average_alignment}");
    assert!(sheared_samples > samples * 9 / 10);
}

#[test]
fn procedural_terrain_is_seeded_and_continuous() {
    let seed = 0x5eed_u64;
    let position_m = (-16..=16)
        .flat_map(|x| (-16..=16).map(move |y| Vector::new(x as f32 * 256.0, y as f32 * 256.0)))
        .find(|position_m| procedural_terrain_elevation_m(seed, *position_m).abs() < 100.0)
        .unwrap();
    let elevation_m = procedural_terrain_elevation_m(seed, position_m);

    assert_eq!(
        elevation_m,
        procedural_terrain_elevation_m(seed, position_m)
    );
    assert!(elevation_m.is_finite());
    let nearby_delta_m = (procedural_terrain_elevation_m(seed, position_m + Vector::new(0.1, 0.1))
        - elevation_m)
        .abs();
    assert!(
        nearby_delta_m < 0.2,
        "10 cm sample delta was {nearby_delta_m} m"
    );
    assert!(
        (procedural_terrain_elevation_m(seed, position_m + Vector::new(64.0, 0.0)) - elevation_m)
            .abs()
            > 0.01
    );
    assert!((procedural_terrain_elevation_m(seed + 1, position_m) - elevation_m).abs() > 0.01);
    assert_eq!(
        game::procedural_world_environment(WorldGeometry::default(), seed, 600, position_m)
            .environment
            .water_depth_m,
        f64::from(procedural_water_depth_m(seed, 10.0, position_m))
    );
}

#[test]
fn procedural_terrain_forms_sparse_clusters_of_large_islands() {
    // The calibrated terrain covers this share of the population's samples with land.
    const CALIBRATED_LAND_OCCUPANCY: f32 = 0.0342;
    let mut minimum_elevation_m = f32::MAX;
    let mut maximum_elevation_m = f32::MIN;
    let mut land_samples = 0;
    let mut samples = 0;
    let mut land_samples_with_distant_land = 0;

    for seed in terrain_population_seeds(16) {
        let land_samples_before_seed = land_samples;
        let samples_before_seed = samples;
        for x in -64..=64 {
            for y in -64..=64 {
                let position_m = Vector::new(x as f32 * 256.0, y as f32 * 256.0);
                let elevation_m = procedural_terrain_elevation_m(seed, position_m);
                minimum_elevation_m = minimum_elevation_m.min(elevation_m);
                maximum_elevation_m = maximum_elevation_m.max(elevation_m);
                if elevation_m >= 0.0 {
                    land_samples += 1;
                    land_samples_with_distant_land += usize::from(
                        procedural_terrain_elevation_m(seed, position_m + Vector::new(512.0, 0.0))
                            >= 0.0,
                    );
                }
                samples += 1;
            }
        }
        let seed_land_samples = land_samples - land_samples_before_seed;
        let seed_samples = samples - samples_before_seed;
        assert!(
            seed_land_samples < seed_samples / 5,
            "seed {seed} had {seed_land_samples} land samples in a {seed_samples}-sample sea region"
        );
    }

    assert!(minimum_elevation_m < -4.0);
    assert!(maximum_elevation_m > 2.0);
    let land_occupancy = land_samples as f32 / samples as f32;
    assert!(
        (0.5 * CALIBRATED_LAND_OCCUPANCY..=2.0 * CALIBRATED_LAND_OCCUPANCY)
            .contains(&land_occupancy),
        "land occupied {land_occupancy} of the population's samples"
    );
    assert!(
        land_samples_with_distant_land * 2 > land_samples,
        "only {land_samples_with_distant_land} of {land_samples} land samples remained land 512 m away"
    );
}

#[test]
fn procedural_terrain_water_is_overwhelmingly_connected_to_open_sea() {
    const SIDE: usize = 129;
    let mut total_water_samples = 0;
    let mut enclosed_water_samples = 0;

    for seed in [0, 1, 0x5eed, 0xdead_beef] {
        let mut water = vec![false; SIDE * SIDE];
        for x in 0..SIDE {
            for y in 0..SIDE {
                let position_m = Vector::new(
                    (x as f32 - (SIDE / 2) as f32) * 256.0,
                    (y as f32 - (SIDE / 2) as f32) * 256.0,
                );
                water[y * SIDE + x] = procedural_terrain_elevation_m(seed, position_m) < 0.0;
            }
        }

        let mut open_sea = vec![false; SIDE * SIDE];
        let mut frontier = VecDeque::new();
        for coordinate in 0..SIDE {
            for index in [coordinate, (SIDE - 1) * SIDE + coordinate] {
                if water[index] && !open_sea[index] {
                    open_sea[index] = true;
                    frontier.push_back(index);
                }
            }
            for index in [coordinate * SIDE, coordinate * SIDE + SIDE - 1] {
                if water[index] && !open_sea[index] {
                    open_sea[index] = true;
                    frontier.push_back(index);
                }
            }
        }

        while let Some(index) = frontier.pop_front() {
            let x = index % SIDE;
            let y = index / SIDE;
            if x > 0 {
                let neighbor = index - 1;
                if water[neighbor] && !open_sea[neighbor] {
                    open_sea[neighbor] = true;
                    frontier.push_back(neighbor);
                }
            }
            if x + 1 < SIDE {
                let neighbor = index + 1;
                if water[neighbor] && !open_sea[neighbor] {
                    open_sea[neighbor] = true;
                    frontier.push_back(neighbor);
                }
            }
            if y > 0 {
                let neighbor = index - SIDE;
                if water[neighbor] && !open_sea[neighbor] {
                    open_sea[neighbor] = true;
                    frontier.push_back(neighbor);
                }
            }
            if y + 1 < SIDE {
                let neighbor = index + SIDE;
                if water[neighbor] && !open_sea[neighbor] {
                    open_sea[neighbor] = true;
                    frontier.push_back(neighbor);
                }
            }
        }

        total_water_samples += water.iter().filter(|sample| **sample).count();
        enclosed_water_samples += water
            .iter()
            .zip(open_sea.iter())
            .filter(|(is_water, is_open_sea)| **is_water && !**is_open_sea)
            .count();
    }

    assert!(total_water_samples > 0);
    assert!(
        enclosed_water_samples * 200 < total_water_samples,
        "{enclosed_water_samples} of {total_water_samples} water samples were enclosed"
    );
}

#[test]
fn procedural_coasts_naturally_mix_sharp_outcrops_and_navigable_water() {
    // Relief ceilings are 90th percentiles from NOAA BlueTopo 4 m grids
    // BH5475HC (rocky Maine, 2026-06-01) and BH4TB55V (Florida Keys, 2026-05-20),
    // sampled in the same -4..1 m band. They bound roughness, not shoreline shape.
    // Source: https://www.nauticalcharts.noaa.gov/data/bluetopo.html
    // Intertidal and beach relief may fall by up to a quarter from the
    // calibrated terrain's 90th percentiles.
    const CALIBRATED_INTERTIDAL_RELIEF_16_M_P90: f32 = 0.44;
    const CALIBRATED_BEACH_RELIEF_16_M_P90: f32 = 0.57;
    let mut mixed_coastal_patches = 0;
    let mut deep_access_patches = 0;
    let mut maximum_slope: f32 = 0.0;
    let mut relief_32_m = Vec::new();
    let mut relief_128_m = Vec::new();
    let mut underwater_relief_16_m = Vec::new();
    let mut intertidal_relief_16_m = Vec::new();
    let mut beach_relief_16_m = Vec::new();
    let mut shallow_patch_relief_16_m_p90 = Vec::new();

    for seed in terrain_population_seeds(16) {
        for patch_x in (-24..=24).step_by(2) {
            for patch_y in (-24..=24).step_by(2) {
                let mut has_outcrop = false;
                let mut has_navigable_water = false;
                let mut deep_water = [[false; 8]; 8];
                let mut shallow_water_samples = 0;
                let mut shallow_patch_relief_16_m = Vec::new();
                for (sample_x, deep_water_column) in deep_water.iter_mut().enumerate() {
                    for (sample_y, is_deep_water) in deep_water_column.iter_mut().enumerate() {
                        let position_m = Vector::new(
                            patch_x as f32 * 256.0 + (sample_x as f32 - 3.5) * 32.0,
                            patch_y as f32 * 256.0 + (sample_y as f32 - 3.5) * 32.0,
                        );
                        let elevation_m = procedural_terrain_elevation_m(seed, position_m);
                        let relief_within = |band: RangeInclusive<f32>, distance_m: f32| {
                            if !band.contains(&elevation_m) {
                                return None;
                            }
                            let nearby_elevation_m = procedural_terrain_elevation_m(
                                seed,
                                position_m + Vector::new(distance_m, 0.0),
                            );
                            band.contains(&nearby_elevation_m)
                                .then(|| (nearby_elevation_m - elevation_m).abs())
                        };
                        let underwater_relief_m = relief_within(-4.0..=-1.4, 16.0);
                        underwater_relief_16_m.extend(underwater_relief_m);
                        shallow_patch_relief_16_m.extend(underwater_relief_m);
                        intertidal_relief_16_m.extend(relief_within(-1.3..=0.0, 16.0));
                        beach_relief_16_m.extend(relief_within(0.0..=1.5, 16.0));
                        relief_32_m.extend(relief_within(-4.0..=1.0, 32.0));
                        relief_128_m.extend(relief_within(-4.0..=1.0, 128.0));
                        has_outcrop |= elevation_m >= 0.25;
                        has_navigable_water |= elevation_m <= -1.5;
                        *is_deep_water = elevation_m <= -4.0;
                        shallow_water_samples += usize::from((-2.0..=-0.2).contains(&elevation_m));
                        if elevation_m >= 0.0 {
                            let gradient = Vector::new(
                                procedural_terrain_elevation_m(
                                    seed,
                                    position_m + Vector::new(2.0, 0.0),
                                ) - procedural_terrain_elevation_m(
                                    seed,
                                    position_m - Vector::new(2.0, 0.0),
                                ),
                                procedural_terrain_elevation_m(
                                    seed,
                                    position_m + Vector::new(0.0, 2.0),
                                ) - procedural_terrain_elevation_m(
                                    seed,
                                    position_m - Vector::new(0.0, 2.0),
                                ),
                            ) / 4.0;
                            maximum_slope = maximum_slope.max(gradient.length());
                        }
                    }
                }
                if shallow_patch_relief_16_m.len() >= 8 {
                    shallow_patch_relief_16_m.sort_by(f32::total_cmp);
                    shallow_patch_relief_16_m_p90
                        .push(shallow_patch_relief_16_m[shallow_patch_relief_16_m.len() * 9 / 10]);
                }
                if has_outcrop && has_navigable_water && shallow_water_samples >= 8 {
                    mixed_coastal_patches += 1;
                    let has_deep_access = (0..8).any(|across| {
                        (0..8).all(|along| deep_water[across][along])
                            || (0..8).all(|along| deep_water[along][across])
                    });
                    deep_access_patches += usize::from(has_deep_access);
                }
            }
        }
    }

    assert!(
        mixed_coastal_patches >= 48,
        "only {mixed_coastal_patches} mixed coastal patches"
    );
    assert!(maximum_slope > 0.15, "maximum slope was {maximum_slope}");
    relief_32_m.sort_by(f32::total_cmp);
    relief_128_m.sort_by(f32::total_cmp);
    underwater_relief_16_m.sort_by(f32::total_cmp);
    intertidal_relief_16_m.sort_by(f32::total_cmp);
    beach_relief_16_m.sort_by(f32::total_cmp);
    shallow_patch_relief_16_m_p90.sort_by(f32::total_cmp);
    let relief_32_m_p90 = relief_32_m[relief_32_m.len() * 9 / 10];
    let relief_128_m_p90 = relief_128_m[relief_128_m.len() * 9 / 10];
    assert!(
        relief_32_m_p90 <= 1.94,
        "32 m relief p90 was {relief_32_m_p90} m"
    );
    let underwater_relief_16_m_p90 = underwater_relief_16_m[underwater_relief_16_m.len() * 9 / 10];
    assert!(
        underwater_relief_16_m_p90 >= 0.5,
        "16 m underwater relief p90 lost detail at {underwater_relief_16_m_p90} m"
    );
    let intertidal_relief_16_m_p90 = intertidal_relief_16_m[intertidal_relief_16_m.len() * 9 / 10];
    assert!(
        intertidal_relief_16_m_p90 >= 0.75 * CALIBRATED_INTERTIDAL_RELIEF_16_M_P90,
        "16 m intertidal relief p90 lost detail at {intertidal_relief_16_m_p90} m"
    );
    let beach_relief_16_m_p90 = beach_relief_16_m[beach_relief_16_m.len() * 9 / 10];
    assert!(
        beach_relief_16_m_p90 >= 0.75 * CALIBRATED_BEACH_RELIEF_16_M_P90,
        "16 m beach relief p90 lost detail at {beach_relief_16_m_p90} m"
    );
    let calm_shallow_patch_relief_m =
        shallow_patch_relief_16_m_p90[shallow_patch_relief_16_m_p90.len() / 10];
    let rugged_shallow_patch_relief_m =
        shallow_patch_relief_16_m_p90[shallow_patch_relief_16_m_p90.len() * 9 / 10];
    assert!(
        rugged_shallow_patch_relief_m >= 3.2 * calm_shallow_patch_relief_m,
        "shallow relief only varied from {calm_shallow_patch_relief_m} to {rugged_shallow_patch_relief_m} m"
    );
    assert!(
        relief_128_m_p90 <= 2.92,
        "128 m relief p90 was {relief_128_m_p90} m"
    );
    assert!(deep_access_patches > 0);
    assert!(
        deep_access_patches * 2 < mixed_coastal_patches,
        "{deep_access_patches} of {mixed_coastal_patches} reef patches had deep access"
    );
}

#[test]
fn procedural_coasts_mix_gradual_shelves_and_steep_basin_drops() {
    let mut mid_depth_pairs = 0;
    let mut gradual_pairs = 0;
    let mut steep_pairs = 0;

    for seed in [0, 1, 0x5eed, 0xdead_beef] {
        for sample_x in -32..=32 {
            for sample_y in -32..=32 {
                let position_m = Vector::new(sample_x as f32 * 64.0, sample_y as f32 * 64.0);
                let elevation_m = procedural_terrain_elevation_m(seed, position_m);
                let nearby_elevation_m =
                    procedural_terrain_elevation_m(seed, position_m + Vector::new(64.0, 0.0));
                if (-200.0..=-8.0).contains(&elevation_m)
                    && (-200.0..=-8.0).contains(&nearby_elevation_m)
                {
                    let relief_m = (nearby_elevation_m - elevation_m).abs();
                    mid_depth_pairs += 1;
                    gradual_pairs += usize::from(relief_m <= 8.0);
                    steep_pairs += usize::from(relief_m >= 32.0);
                }
            }
        }
    }

    assert!(
        mid_depth_pairs >= 100,
        "only {mid_depth_pairs} mid-depth pairs"
    );
    assert!(
        gradual_pairs * 4 >= mid_depth_pairs,
        "only {gradual_pairs} of {mid_depth_pairs} mid-depth pairs were gradual"
    );
    assert!(steep_pairs > 0, "no steep basin drops remained");
}

#[test]
fn mid_depth_shelves_rarely_form_abrupt_local_kinks() {
    let mut mid_depth_triples = 0;
    let mut abrupt_kinks = 0;

    for seed in [0, 1, 0x5eed, 0xdead_beef] {
        for sample_x in -96..=96 {
            for sample_y in -96..=96 {
                let position_m = Vector::new(sample_x as f32 * 32.0, sample_y as f32 * 32.0);
                let elevation_m = procedural_terrain_elevation_m(seed, position_m);
                if !(-200.0..=-8.0).contains(&elevation_m) {
                    continue;
                }
                for direction in [Vector::new(32.0, 0.0), Vector::new(0.0, 32.0)] {
                    let before_m = procedural_terrain_elevation_m(seed, position_m - direction);
                    let after_m = procedural_terrain_elevation_m(seed, position_m + direction);
                    if !(-200.0..=-8.0).contains(&before_m) || !(-200.0..=-8.0).contains(&after_m) {
                        continue;
                    }
                    let local_curvature_m = (before_m - 2.0 * elevation_m + after_m).abs();
                    mid_depth_triples += 1;
                    abrupt_kinks += usize::from(local_curvature_m >= 24.0);
                }
            }
        }
    }

    assert!(
        mid_depth_triples >= 100,
        "only {mid_depth_triples} mid-depth triples"
    );
    assert!(
        abrupt_kinks * 20 < mid_depth_triples,
        "{abrupt_kinks} of {mid_depth_triples} mid-depth triples formed abrupt kinks"
    );
}

#[test]
fn visible_outer_shelves_retain_local_bottom_relief() {
    let mut shelf_samples = 0;
    let mut structured_samples = 0;

    for seed in [0, 1, 0x5eed, 0xdead_beef] {
        for sample_x in -96..=96 {
            for sample_y in -96..=96 {
                let position_m = Vector::new(sample_x as f32 * 32.0, sample_y as f32 * 32.0);
                let elevation_m = procedural_terrain_elevation_m(seed, position_m);
                if !(-20.0..=-8.0).contains(&elevation_m) {
                    continue;
                }
                let before_m =
                    procedural_terrain_elevation_m(seed, position_m - Vector::new(8.0, 0.0));
                let after_m =
                    procedural_terrain_elevation_m(seed, position_m + Vector::new(8.0, 0.0));
                if !(-20.0..=-8.0).contains(&before_m) || !(-20.0..=-8.0).contains(&after_m) {
                    continue;
                }
                let local_curvature_m = (before_m - 2.0 * elevation_m + after_m).abs();
                shelf_samples += 1;
                structured_samples += usize::from(local_curvature_m >= 0.10);
            }
        }
    }

    assert!(
        shelf_samples >= 100,
        "only {shelf_samples} outer-shelf samples"
    );
    assert!(
        structured_samples * 6 >= shelf_samples,
        "only {structured_samples} of {shelf_samples} outer-shelf samples retained local relief"
    );
}

#[test]
fn procedural_shorelines_do_not_fragment_at_reef_scale() {
    let mut coastal_transects = 0;
    let mut shoreline_crossings = 0;

    for seed in [0, 1, 0x5eed, 0xdead_beef] {
        for patch_x in -24..=24 {
            for patch_y in -24..=24 {
                let start_m = Vector::new(patch_x as f32 * 256.0 - 128.0, patch_y as f32 * 256.0);
                let mut previous_is_land = procedural_terrain_elevation_m(seed, start_m) >= 0.0;
                let mut crossings = 0;
                for sample in 1..=64 {
                    let is_land = procedural_terrain_elevation_m(
                        seed,
                        start_m + Vector::new(sample as f32 * 4.0, 0.0),
                    ) >= 0.0;
                    crossings += usize::from(is_land != previous_is_land);
                    previous_is_land = is_land;
                }
                if crossings > 0 {
                    coastal_transects += 1;
                    shoreline_crossings += crossings;
                }
            }
        }
    }

    assert!(coastal_transects > 0);
    assert!(
        shoreline_crossings <= coastal_transects * 2,
        "{shoreline_crossings} crossings fragmented {coastal_transects} coastal transects"
    );
}

#[test]
fn procedural_gentle_land_retains_zoomed_surface_relief() {
    // The calibrated terrain's 90th-percentile 8 m relief on gentle land. It
    // varies from 0.39 to 0.80 m between four-seed groups, so it is measured
    // over 128 seeds.
    const CALIBRATED_RELIEF_8_M_P90: f32 = 0.427;
    let mut relief_8_m = Vec::new();

    for seed in terrain_population_seeds(128) {
        for x in -32..=32 {
            for y in -32..=32 {
                let position_m = Vector::new(x as f32 * 256.0, y as f32 * 256.0);
                let left_32_m =
                    procedural_terrain_elevation_m(seed, position_m - Vector::new(32.0, 0.0));
                if !(2.0..=100.0).contains(&left_32_m) {
                    continue;
                }
                let right_32_m =
                    procedural_terrain_elevation_m(seed, position_m + Vector::new(32.0, 0.0));
                if (2.0..=100.0).contains(&right_32_m) && (right_32_m - left_32_m).abs() <= 1.0 {
                    let left_4_m =
                        procedural_terrain_elevation_m(seed, position_m - Vector::new(4.0, 0.0));
                    let right_4_m =
                        procedural_terrain_elevation_m(seed, position_m + Vector::new(4.0, 0.0));
                    relief_8_m.push((right_4_m - left_4_m).abs());
                }
            }
        }
    }

    assert!(relief_8_m.len() >= 100);
    relief_8_m.sort_by(f32::total_cmp);
    let relief_8_m_p90 = relief_8_m[relief_8_m.len() * 9 / 10];
    assert!(
        relief_8_m_p90 >= 0.75 * CALIBRATED_RELIEF_8_M_P90,
        "8 m gentle-land relief p90 lost detail at {relief_8_m_p90} m"
    );
}

#[test]
fn procedural_rough_terrain_retains_metre_scale_relief() {
    let mut metre_scale_residuals_m = Vec::new();

    for seed in [0, 1, 0x5eed, 0xdead_beef] {
        for x in -64..=64 {
            for y in -64..=64 {
                let position_m = Vector::new(x as f32 * 128.0 + 0.37, y as f32 * 128.0 + 0.19);
                let elevation_m = procedural_terrain_elevation_m(seed, position_m);
                if !(-8.0..=200.0).contains(&elevation_m) {
                    continue;
                }
                let left_4_m =
                    procedural_terrain_elevation_m(seed, position_m - Vector::new(4.0, 0.0));
                let right_4_m =
                    procedural_terrain_elevation_m(seed, position_m + Vector::new(4.0, 0.0));
                if (right_4_m - left_4_m).abs() < 0.5 {
                    continue;
                }
                let left_1_m =
                    procedural_terrain_elevation_m(seed, position_m - Vector::new(0.5, 0.0));
                let right_1_m =
                    procedural_terrain_elevation_m(seed, position_m + Vector::new(0.5, 0.0));
                metre_scale_residuals_m.push((elevation_m - 0.5 * (left_1_m + right_1_m)).abs());
            }
        }
    }

    assert!(metre_scale_residuals_m.len() >= 100);
    metre_scale_residuals_m.sort_by(f32::total_cmp);
    let residual_p90_m = metre_scale_residuals_m[metre_scale_residuals_m.len() * 9 / 10];
    assert!(
        residual_p90_m >= 0.06,
        "1 m rough-terrain relief residual p90 was {residual_p90_m} m"
    );
}

#[test]
fn procedural_islands_mix_gentle_beaches_with_steep_cliff_coasts() {
    // Shares of coastal 2 km regions on the calibrated terrain; mixed and
    // beach-dominant regions stay at least half as common. Cliff-dominant
    // regions are few, so the population only has to contain them.
    const CALIBRATED_MIXED_SHARE: f32 = 0.59;
    const CALIBRATED_BEACH_SHARE: f32 = 0.22;
    let mut gentle_coast_points = 0;
    let mut cliff_coast_points = 0;
    let mut regional_coast_points = HashMap::<(u64, i32, i32), [usize; 2]>::new();

    for seed in terrain_population_seeds(16) {
        for x in -192_i32..=192 {
            for y in -192_i32..=192 {
                let position_m = Vector::new(x as f32 * 32.0, y as f32 * 32.0);
                let elevation_m = procedural_terrain_elevation_m(seed, position_m);
                if !(0.0..=1.0).contains(&elevation_m) {
                    continue;
                }
                let cardinal_directions = [
                    Vector::new(1.0, 0.0),
                    Vector::new(0.0, 1.0),
                    Vector::new(-1.0, 0.0),
                    Vector::new(0.0, -1.0),
                ];
                let touches_water = cardinal_directions.iter().any(|direction| {
                    procedural_terrain_elevation_m(seed, position_m + direction * 16.0) < 0.0
                });
                let belongs_to_island = cardinal_directions.iter().any(|direction| {
                    procedural_terrain_elevation_m(seed, position_m + direction * 64.0) >= 0.0
                });
                if !touches_water || !belongs_to_island {
                    continue;
                }
                let gradient = Vector::new(
                    procedural_terrain_elevation_m(seed, position_m + Vector::new(2.0, 0.0))
                        - procedural_terrain_elevation_m(seed, position_m - Vector::new(2.0, 0.0)),
                    procedural_terrain_elevation_m(seed, position_m + Vector::new(0.0, 2.0))
                        - procedural_terrain_elevation_m(seed, position_m - Vector::new(0.0, 2.0)),
                ) / 4.0;
                let regional_counts = regional_coast_points
                    .entry((seed, x.div_euclid(64), y.div_euclid(64)))
                    .or_default();
                if gradient.length() >= 0.08 {
                    cliff_coast_points += 1;
                    regional_counts[1] += 1;
                } else {
                    gentle_coast_points += 1;
                    regional_counts[0] += 1;
                }
            }
        }
    }

    let coast_points = gentle_coast_points + cliff_coast_points;
    assert!(coast_points > 0);
    assert!(
        cliff_coast_points * 10 >= coast_points,
        "only {cliff_coast_points} of {coast_points} coast points were cliffs"
    );
    assert!(
        gentle_coast_points * 2 > coast_points,
        "only {gentle_coast_points} of {coast_points} coast points were beaches"
    );
    let cliff_dominant_regions = regional_coast_points
        .values()
        .filter(|counts| {
            let total = counts[0] + counts[1];
            counts[1] >= 8 && counts[1] * 4 >= total * 3
        })
        .count();
    let mixed_regions = regional_coast_points
        .values()
        .filter(|counts| {
            let total = counts[0] + counts[1];
            total >= 8 && counts[0] * 4 >= total && counts[1] * 4 >= total
        })
        .count();
    let beach_regions = regional_coast_points
        .values()
        .filter(|counts| counts[0] >= 8 && counts[1] * 10 < counts[0] + counts[1])
        .count();
    let coastal_regions = regional_coast_points
        .values()
        .filter(|counts| counts[0] + counts[1] >= 8)
        .count() as f32;
    assert!(
        cliff_dominant_regions > 0,
        "no coastal region was cliff-dominant"
    );
    for (label, regions, calibrated_share) in [
        ("mixed", mixed_regions, CALIBRATED_MIXED_SHARE),
        ("beach-dominant", beach_regions, CALIBRATED_BEACH_SHARE),
    ] {
        let share = regions as f32 / coastal_regions;
        assert!(
            share >= 0.5 * calibrated_share,
            "{label} regions were {share} of {coastal_regions} coastal regions"
        );
    }
}

#[test]
fn procedural_cliffs_continue_below_the_waterline() {
    let mut cliff_crossings = 0;
    let mut submerged_cliff_crossings = 0;
    let cardinal_directions = [
        Vector::new(1.0, 0.0),
        Vector::new(0.0, 1.0),
        Vector::new(-1.0, 0.0),
        Vector::new(0.0, -1.0),
    ];

    for seed in [0, 1, 0x5eed, 0xdead_beef] {
        for x in -128..=128 {
            for y in -128..=128 {
                let shore_m = Vector::new(x as f32 * 64.0, y as f32 * 64.0);
                let shore_elevation_m = procedural_terrain_elevation_m(seed, shore_m);
                if !(0.0..=2.0).contains(&shore_elevation_m) {
                    continue;
                }

                for direction in cardinal_directions {
                    let water_elevation_m =
                        procedural_terrain_elevation_m(seed, shore_m + direction * 32.0);
                    if water_elevation_m >= 0.0 {
                        continue;
                    }
                    let inland_elevation_m =
                        procedural_terrain_elevation_m(seed, shore_m - direction * 32.0);
                    let offshore_elevation_m =
                        procedural_terrain_elevation_m(seed, shore_m + direction * 64.0);
                    let land_slope = (inland_elevation_m - shore_elevation_m) / 32.0;
                    if land_slope < 0.08 {
                        continue;
                    }

                    cliff_crossings += 1;
                    let submerged_slope = -offshore_elevation_m / 64.0;
                    submerged_cliff_crossings += usize::from(submerged_slope >= 0.08);
                }
            }
        }
    }

    assert!(cliff_crossings > 0, "no sampled shoreline crossed a cliff");
    assert!(
        submerged_cliff_crossings * 2 >= cliff_crossings,
        "only {submerged_cliff_crossings} of {cliff_crossings} cliffs continued underwater"
    );
}

#[test]
fn procedural_coasts_often_reach_navigable_depth_within_256_metres() {
    let mut sea_facing_shores = 0;
    let mut nearby_navigable_water = 0;
    let cardinal_directions = [
        Vector::new(1.0, 0.0),
        Vector::new(0.0, 1.0),
        Vector::new(-1.0, 0.0),
        Vector::new(0.0, -1.0),
    ];

    for seed in [0, 1, 0x5eed, 0xdead_beef] {
        for x in -128..=128 {
            for y in -128..=128 {
                let shore_m = Vector::new(x as f32 * 64.0, y as f32 * 64.0);
                let shore_elevation_m = procedural_terrain_elevation_m(seed, shore_m);
                if !(0.0..=2.0).contains(&shore_elevation_m) {
                    continue;
                }

                for direction in cardinal_directions {
                    if procedural_terrain_elevation_m(seed, shore_m + direction * 32.0) >= 0.0 {
                        continue;
                    }
                    sea_facing_shores += 1;
                    nearby_navigable_water += usize::from(
                        procedural_terrain_elevation_m(seed, shore_m + direction * 256.0) <= -4.0,
                    );
                }
            }
        }
    }

    assert!(sea_facing_shores > 0);
    assert!(
        nearby_navigable_water * 2 >= sea_facing_shores,
        "only {nearby_navigable_water} of {sea_facing_shores} shoreline transects reached 4 m depth within 256 m"
    );
}

#[test]
fn procedural_seafloor_has_ocean_scale_basins_and_rare_abyssal_trenches() {
    let mut water_samples = 0;
    let mut basin_samples = 0;
    let mut trench_samples = 0;

    for seed in [0, 1, 0x5eed, 0xdead_beef] {
        for x in -128..=128 {
            for y in -128..=128 {
                let elevation_m = procedural_terrain_elevation_m(
                    seed,
                    Vector::new(x as f32 * 128.0, y as f32 * 128.0),
                );
                if elevation_m < 0.0 {
                    water_samples += 1;
                    basin_samples += usize::from(elevation_m <= -500.0);
                    trench_samples += usize::from(elevation_m <= -4_500.0);
                }
            }
        }
    }

    assert!(
        basin_samples * 2 > water_samples,
        "only {basin_samples} of {water_samples} water samples reached ocean-basin depth"
    );
    assert!(
        trench_samples > 0,
        "no sampled seafloor reached abyssal-trench depth"
    );
    assert!(
        trench_samples * 20 < water_samples,
        "{trench_samples} of {water_samples} water samples were trench depth"
    );
}
