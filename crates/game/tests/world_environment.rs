use game::{
    CelestialConditions, ClimateConditions, TidalConditions, celestial_lighting, celestial_orbit,
    climate_surface, cloud_field_time_coordinates, current_air_temperature_c, derive_weather,
    dinghy_parameters, procedural_atmosphere_primary, procedural_match_environment,
    procedural_world_environment, scalar_field_time_coordinates,
    scalar_field_time_coordinates_interpolated, tide_height_m, vector_field_time_coordinates,
    vector_field_time_coordinates_interpolated, world_celestial_conditions,
    world_climate_conditions,
};
use physics::glamx::Vec2 as Vector;
use simulation::{TICKS_PER_SECOND, WorldGeometry};

const SEED: u64 = 0x5eed;
const TICK: u64 = 12_345;
const WORLD_DAY_SECONDS: f64 = 86_400.0;

fn geometry() -> WorldGeometry {
    WorldGeometry::new(80_000.0, 40_000.0).unwrap()
}

#[test]
fn field_time_coordinates_interpolate_between_simulation_ticks() {
    let world = geometry();
    let scalar_before = scalar_field_time_coordinates(TICK);
    let scalar_halfway = scalar_field_time_coordinates_interpolated(TICK, 0.5);
    let scalar_after = scalar_field_time_coordinates(TICK + 1);
    assert!(
        (scalar_halfway.air_temperature
            - (scalar_before.air_temperature + scalar_after.air_temperature) * 0.5)
            .abs()
            < 1.0e-6
    );

    let vector_before = vector_field_time_coordinates(world, TICK);
    let vector_halfway = vector_field_time_coordinates_interpolated(world, TICK, 0.5);
    let vector_after = vector_field_time_coordinates(world, TICK + 1);
    assert!(
        (vector_halfway.ocean_current
            - (vector_before.ocean_current + vector_after.ocean_current) * 0.5)
            .abs()
            < 1.0e-6
    );
}

#[test]
fn cloud_field_time_coordinates_use_each_visual_fields_wavelength() {
    let after_one_second = cloud_field_time_coordinates(60);

    assert!((after_one_second.upper - 1.0 / 4_000.0).abs() < 1.0e-7);
}

#[test]
fn cumulus_evolution_stays_continuous_for_a_hundred_days() {
    let ticks_per_hour = 3_600 * TICKS_PER_SECOND;
    let hourly_step = cloud_field_time_coordinates(ticks_per_hour).cumulus;
    assert!(hourly_step > 0.0);
    for hour in 0..100 * 24 {
        let step = cloud_field_time_coordinates((hour + 1) * ticks_per_hour).cumulus
            - cloud_field_time_coordinates(hour * ticks_per_hour).cumulus;
        assert!(
            (step - hourly_step).abs() < 0.01 * hourly_step,
            "hour {hour}: the cumulus coordinate moved by {step}",
        );
    }
}

#[test]
fn longitude_sets_local_solar_time_without_changing_global_cycles() {
    let world = geometry();
    let time_seconds = 12_345.0;
    let reference = world_celestial_conditions(world, time_seconds, Vector::new(0.0, 4_000.0));
    let east = world_celestial_conditions(world, time_seconds, Vector::new(20_000.0, 4_000.0));
    let repeated = world_celestial_conditions(world, time_seconds, Vector::new(100_000.0, 4_000.0));

    assert_eq!(east.day_phase, (reference.day_phase + 0.25).rem_euclid(1.0));
    assert_eq!(east.day_phase, repeated.day_phase);
    assert_eq!(reference.season_phase, east.season_phase);
    assert_eq!(reference.lunar_longitude_phase, east.lunar_longitude_phase,);
}

/// Where the tide has no basin lag, the sea stands highest within an hour of
/// the Moon crossing the meridian, overhead or underfoot: the Sun's tide pulls
/// high water at most 14 degrees away from it.
#[test]
fn high_water_follows_the_moon_through_its_month() {
    let world = geometry();
    let tide = TidalConditions {
        reference_range_m: 2.0,
        phase_offset: 0.0,
    };
    for day in 0..28 {
        let around_the_equator = (0..360).map(|degree| {
            world_celestial_conditions(
                world,
                f64::from(day) * WORLD_DAY_SECONDS,
                Vector::new(world.width_m() as f32 * degree as f32 / 360.0, 0.0),
            )
        });
        let high_water = around_the_equator
            .max_by(|a, b| tide_height_m(tide, *a).total_cmp(&tide_height_m(tide, *b)))
            .unwrap();
        let [east, _, up] = celestial_lighting(high_water).moon_direction;
        let from_meridian = east.abs().atan2(up.abs()).to_degrees();
        assert!(
            from_meridian < 16.0,
            "day {day}: high water {from_meridian} degrees from the Moon's meridian",
        );
    }
}

#[test]
fn northern_midyear_is_summer_and_year_boundary_is_winter() {
    let world = geometry();
    let northern_position_m = Vector::new(0.0, (world.height_m() as f32) / 3.0);
    let summer = world_celestial_conditions(world, 182.5 * WORLD_DAY_SECONDS, northern_position_m);
    let winter = world_celestial_conditions(world, 0.0, northern_position_m);

    assert!(celestial_orbit(summer).solar_declination_rad > 0.0);
    assert!(celestial_orbit(winter).solar_declination_rad < 0.0);
    let climate = world_climate_conditions(summer.geographic_latitude_degrees);
    assert!(
        current_air_temperature_c(climate, summer) > current_air_temperature_c(climate, winter)
    );
}

#[test]
fn latitude_calibrates_equatorial_temperate_and_polar_climate() {
    let equator = world_climate_conditions(0.0);
    let subtropical = world_climate_conditions(30.0);
    let temperate = world_climate_conditions(50.0);
    let subpolar = world_climate_conditions(70.0);
    let pole = world_climate_conditions(90.0);

    assert!((equator.annual_mean_air_temperature_c - 27.4).abs() < 0.2);
    assert!((subtropical.annual_mean_air_temperature_c - 21.9).abs() < 0.2);
    assert!((temperate.annual_mean_air_temperature_c - 8.0).abs() < 0.2);
    assert!((subpolar.annual_mean_air_temperature_c + 7.9).abs() < 0.2);
    assert!((pole.annual_mean_air_temperature_c + 15.0).abs() < 0.01);
    assert!((equator.seasonal_temperature_range_c - 2.0).abs() < 0.2);
    assert!((subtropical.seasonal_temperature_range_c - 15.3).abs() < 0.2);
    assert!((temperate.seasonal_temperature_range_c - 21.3).abs() < 0.2);
    assert!((subpolar.seasonal_temperature_range_c - 31.6).abs() < 0.2);
    assert!((pole.seasonal_temperature_range_c - 20.0).abs() < 0.2);
    // At 2011–2020 NASA POWER/MERRA-2 hourly land sites, twice the first
    // harmonic's amplitude of the mean temperature by local solar hour is 6.1
    // and 4.8 K in January and July at 0–10°, and averaged over the two bands
    // that meet there, 3.3 and 9.0 K at 50° and 0.4 and 4.5 K at 70°, northern
    // months with the southern shifted by six. Afternoon less predawn spans the
    // daily cycle's peak and trough.
    for (latitude, january_c, july_c) in [(0.0, 6.1, 4.8), (50.0, 3.3, 9.0), (70.0, 0.4, 4.5)] {
        for (season_phase, observed_c) in [(0.069, january_c), (0.569, july_c)] {
            let at = |day_phase| {
                current_air_temperature_c(
                    world_climate_conditions(latitude),
                    CelestialConditions {
                        geographic_latitude_degrees: latitude,
                        celestial_latitude_degrees: latitude,
                        season_phase,
                        day_phase,
                        lunar_longitude_phase: 0.0,
                    },
                )
            };
            let daily_range_c = at(0.625) - at(0.125);
            assert!(
                (daily_range_c - observed_c).abs() < 1.5,
                "{latitude}° at season {season_phase}: daily range {daily_range_c} K"
            );
        }
    }

    let water_temperature_c = |latitude: f32, season_phase: f32| {
        climate_surface(
            world_climate_conditions(latitude),
            CelestialConditions {
                geographic_latitude_degrees: latitude,
                celestial_latitude_degrees: latitude,
                season_phase,
                day_phase: 0.5,
                lunar_longitude_phase: 0.0,
            },
            8.0,
            0.0,
            0.0,
            -100.0,
        )
        .water_temperature_c
    };
    // NOAA OISST v2 1991–2020 zonal ocean means, both hemispheres averaged
    // with the southern calendar shifted by six months: late winter
    // (February–March, season phase 0.195) and late summer (August–September).
    for (latitude, late_winter_c, late_summer_c) in [
        (20.0, 23.7, 27.3),
        (40.0, 12.1, 19.7),
        (50.0, 5.3, 10.7),
        (60.0, 1.4, 6.5),
    ] {
        let winter_c = water_temperature_c(latitude, 0.195);
        let summer_c = water_temperature_c(latitude, 0.695);
        assert!(
            (winter_c - late_winter_c).abs() < 1.0,
            "{latitude}°: late-winter water {winter_c} °C",
        );
        assert!(
            (summer_c - late_summer_c).abs() < 1.0,
            "{latitude}°: late-summer water {summer_c} °C",
        );
    }
    // The sea surface stays at seawater's freezing point under sea ice.
    for latitude in 0..=90 {
        for season in 0..100 {
            let water_c = water_temperature_c(latitude as f32, season as f32 / 100.0);
            assert!(
                water_c >= -1.8,
                "{latitude}° at season {season}%: water {water_c} °C"
            );
        }
    }
}

#[test]
fn hemispheres_have_opposite_seasons_while_global_phases_match() {
    let world = geometry();
    let north = procedural_world_environment(world, SEED, TICK, Vector::new(0.0, 15_000.0));
    let south = procedural_world_environment(world, SEED, TICK, Vector::new(0.0, -15_000.0));

    assert_eq!(north.celestial.season_phase, south.celestial.season_phase);
    assert_eq!(
        north.celestial.lunar_longitude_phase,
        south.celestial.lunar_longitude_phase,
    );
    let north_temperature = current_air_temperature_c(north.climate, north.celestial);
    let south_temperature = current_air_temperature_c(south.climate, south.celestial);
    let southern_opposite_season = current_air_temperature_c(
        south.climate,
        game::CelestialConditions {
            season_phase: (south.celestial.season_phase + 0.5).rem_euclid(1.0),
            ..south.celestial
        },
    );
    assert!((north_temperature - southern_opposite_season).abs() < 0.01);
    assert!((north_temperature - south_temperature).abs() > 10.0);
}

#[test]
fn latitude_mirror_repeats_between_successive_poles() {
    let world = geometry();
    let half_height = (world.height_m() as f32) / 2.0;
    for (y_m, expected_latitude, expected_celestial_latitude) in [
        (-2.0 * half_height, 0.0, -180.0),
        (-half_height, -90.0, -90.0),
        (0.0, 0.0, 0.0),
        (half_height, 90.0, 90.0),
        (2.0 * half_height, 0.0, -180.0),
        (3.0 * half_height, -90.0, -90.0),
        (4.0 * half_height, 0.0, 0.0),
    ] {
        let conditions = world_celestial_conditions(world, 0.0, Vector::new(0.0, y_m));
        assert_eq!(conditions.geographic_latitude_degrees, expected_latitude);
        assert_eq!(
            conditions.celestial_latitude_degrees,
            expected_celestial_latitude,
        );
    }
}

#[test]
fn repeated_latitude_mirrors_climate_without_repeating_seeded_fields() {
    let world = geometry();
    let sixty_degrees = procedural_world_environment(
        world,
        SEED,
        TICK,
        Vector::new(0.0, (world.height_m() as f32) / 3.0),
    );
    let mirrored_120_degrees = procedural_world_environment(
        world,
        SEED,
        TICK,
        Vector::new(0.0, 2.0 * (world.height_m() as f32) / 3.0),
    );

    assert_eq!(sixty_degrees.climate, mirrored_120_degrees.climate);
    assert_eq!(sixty_degrees.celestial.geographic_latitude_degrees, 60.0);
    assert_eq!(sixty_degrees.celestial.celestial_latitude_degrees, 60.0);
    assert_eq!(
        mirrored_120_degrees.celestial.geographic_latitude_degrees,
        60.0
    );
    assert_eq!(
        mirrored_120_degrees.celestial.celestial_latitude_degrees,
        120.0,
    );
    assert_ne!(sixty_degrees.weather, mirrored_120_degrees.weather);
}

#[test]
fn mirrored_northern_bands_share_a_season_but_have_opposite_solar_days() {
    let world = geometry();
    let world_time_seconds = (0.25 - 0.0021) * 365.0 * WORLD_DAY_SECONDS;
    let reference = world_celestial_conditions(world, world_time_seconds, Vector::new(0.0, 0.0));
    let peak_x_m = (0.625 - reference.day_phase).rem_euclid(1.0) * (world.width_m() as f32);
    let ascending = world_celestial_conditions(
        world,
        world_time_seconds,
        Vector::new(peak_x_m, (world.height_m() as f32) / 3.0),
    );
    let descending = world_celestial_conditions(
        world,
        world_time_seconds,
        Vector::new(peak_x_m, 2.0 * (world.height_m() as f32) / 3.0),
    );
    let climate = world_climate_conditions(ascending.geographic_latitude_degrees);

    assert_eq!(ascending.geographic_latitude_degrees, 60.0);
    assert_eq!(descending.geographic_latitude_degrees, 60.0);
    assert_eq!(ascending.season_phase, descending.season_phase);
    assert!(
        (current_air_temperature_c(climate, ascending)
            - current_air_temperature_c(climate, descending))
            > 0.0
    );
}

#[test]
fn pole_has_no_deterministic_diurnal_temperature_cycle() {
    let world = geometry();
    let pole_y_m = 0.5 * (world.height_m() as f32);
    let reference = world_celestial_conditions(world, 0.0, Vector::new(0.0, pole_y_m));
    let opposite = world_celestial_conditions(
        world,
        0.0,
        Vector::new(0.5 * (world.width_m() as f32), pole_y_m),
    );
    let climate = world_climate_conditions(reference.geographic_latitude_degrees);

    assert!(
        (current_air_temperature_c(climate, reference)
            - current_air_temperature_c(climate, opposite))
        .abs()
            < 0.01
    );
}

#[test]
fn diurnal_temperature_is_continuous_across_a_pole() {
    let world = geometry();
    let pole_y_m = 0.5 * (world.height_m() as f32);
    let before = world_celestial_conditions(
        world,
        0.0,
        Vector::new(0.0, pole_y_m - 0.000001 * (world.height_m() as f32)),
    );
    let after = world_celestial_conditions(
        world,
        0.0,
        Vector::new(0.0, pole_y_m + 0.000001 * (world.height_m() as f32)),
    );
    let before_temperature = current_air_temperature_c(
        world_climate_conditions(before.geographic_latitude_degrees),
        before,
    );
    let after_temperature = current_air_temperature_c(
        world_climate_conditions(after.geographic_latitude_degrees),
        after,
    );

    assert!((before_temperature - after_temperature).abs() < 0.01);
}

/// The climate's temperature without its daily cycle at `tick` and `y_m`.
fn daily_mean_climate_temperature_c(world: WorldGeometry, tick: u64, y_m: f32) -> f32 {
    let celestial = world_celestial_conditions(
        world,
        tick as f64 / TICKS_PER_SECOND as f64,
        Vector::new(0.0, y_m),
    );
    current_air_temperature_c(
        ClimateConditions {
            diurnal_temperature_range_c: 0.0,
            ..world_climate_conditions(celestial.geographic_latitude_degrees)
        },
        celestial,
    )
}

/// The weather's surface air without its daily cycle or anomaly at `tick` and
/// `y_m`.
fn daily_mean_weather_air_temperature_c(world: WorldGeometry, tick: u64, y_m: f32) -> f32 {
    let position_m = Vector::new(0.0, y_m);
    let celestial =
        world_celestial_conditions(world, tick as f64 / TICKS_PER_SECOND as f64, position_m);
    let mut primary = procedural_atmosphere_primary(world, SEED, tick, position_m);
    primary.surface_air_temperature_anomaly_c = 0.0;
    derive_weather(
        primary,
        ClimateConditions {
            diurnal_temperature_range_c: 0.0,
            ..world_climate_conditions(celestial.geographic_latitude_degrees)
        },
        celestial,
    )
    .surface_air_temperature_c
}

/// Across every latitude knot, the equator, and the poles, where latitude
/// folds back, through the seasons.
#[test]
fn climate_temperature_gradient_matches_central_differences() {
    let world = WorldGeometry::default();
    let step_m = 5.0;
    for day in [0, 91, 182, 273] {
        let tick = day * 86_400 * TICKS_PER_SECOND;
        for knot in 0..=9 {
            for offset_degrees in [-0.4, 0.0, 0.4] {
                for hemisphere in [1.0, -1.0] {
                    let latitude_degrees = hemisphere * (10.0 * knot as f32 + offset_degrees);
                    let y_m = latitude_degrees / 180.0 * world.height_m() as f32;
                    let gradient =
                        procedural_atmosphere_primary(world, SEED, tick, Vector::new(0.0, y_m))
                            .climate_air_temperature_gradient_c_per_m
                            .y;
                    let differenced =
                        (daily_mean_weather_air_temperature_c(world, tick, y_m + step_m)
                            - daily_mean_weather_air_temperature_c(world, tick, y_m - step_m))
                            / (2.0 * step_m);
                    assert!(
                        (gradient - differenced).abs() < 0.01 * differenced.abs() + 1.0e-6,
                        "day {day}, {latitude_degrees}°: {gradient} °C/m, differences \
                         {differenced} °C/m",
                    );
                }
            }
        }
    }
}

/// Inside the weather's climatological air's monotone run from 10° to 90° at
/// an equinox, its gradient at each knot keeps at least half the gentler mean
/// slope of the two segments that meet there.
#[test]
fn climate_temperature_keeps_its_slope_at_the_latitude_knots() {
    let world = WorldGeometry::default();
    let degrees_per_m = 180.0 / world.height_m() as f32;
    // An equinox, where the seasonal departure vanishes.
    let tick = (0..365 * 24)
        .map(|hour| hour * 3_600 * TICKS_PER_SECOND)
        .min_by(|first, second| {
            let seasonal_departure_c = |tick| {
                (daily_mean_climate_temperature_c(world, tick, world.height_m() as f32 / 4.0)
                    - world_climate_conditions(45.0).annual_mean_air_temperature_c)
                    .abs()
            };
            seasonal_departure_c(*first).total_cmp(&seasonal_departure_c(*second))
        })
        .unwrap();
    for knot_degrees in [20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0] {
        for hemisphere in [1.0, -1.0] {
            let air_c = |latitude_degrees: f32| {
                daily_mean_weather_air_temperature_c(
                    world,
                    tick,
                    hemisphere * latitude_degrees / 180.0 * world.height_m() as f32,
                )
            };
            let gentler_slope_c_per_m = (air_c(knot_degrees) - air_c(knot_degrees - 10.0))
                .abs()
                .min((air_c(knot_degrees + 10.0) - air_c(knot_degrees)).abs())
                / 10.0
                * degrees_per_m;
            let y_m = hemisphere * knot_degrees / 180.0 * world.height_m() as f32;
            let gradient = procedural_atmosphere_primary(world, SEED, tick, Vector::new(0.0, y_m))
                .climate_air_temperature_gradient_c_per_m
                .y;
            assert!(
                gradient.abs() >= 0.5 * gentler_slope_c_per_m,
                "{}°: {gradient} °C/m against segments' gentler {gentler_slope_c_per_m} °C/m",
                hemisphere * knot_degrees,
            );
        }
    }
}

#[test]
fn world_environment_is_deterministic_and_locally_continuous() {
    let world = geometry();
    let position = Vector::new(12_345.0, 4_321.0);
    let sample = procedural_world_environment(world, SEED, TICK, position);
    assert_eq!(
        sample,
        procedural_world_environment(world, SEED, TICK, position)
    );

    let nearby =
        procedural_world_environment(world, SEED, TICK + 1, position + Vector::new(0.125, -0.125));
    assert!(
        (sample.weather.surface_air_temperature_c - nearby.weather.surface_air_temperature_c).abs()
            < 0.1
    );
    assert!((sample.weather.wind_velocity_m_s - nearby.weather.wind_velocity_m_s).length() < 0.1);
    assert!((sample.celestial.day_phase - nearby.celestial.day_phase).abs() < 0.001);
    let expected =
        world_celestial_conditions(world, TICK as f64 / TICKS_PER_SECOND as f64, position);
    assert_eq!(sample.celestial, expected);
}

/// The resolved surface wind's convergence, which lifts air into low cloud and
/// rain, changes smoothly at large noise time coordinates: between points a
/// metre apart it changes by little of its range over three hundred.
#[test]
fn surface_wind_convergence_changes_smoothly_along_a_line() {
    let world = WorldGeometry::default();
    for case in 0..24_u64 {
        let seed = 0x5eed_cafe_dead_beef_u64.wrapping_add(case * 0x9e37_79b9);
        let tick = case * 9_876_543;
        let start_m = Vector::new(
            -30_000.0 + 2_500.0 * case as f32,
            14_000.0 - 1_000.0 * case as f32,
        );
        let convergence_per_s: Vec<f32> = (0..=300)
            .map(|metre| {
                procedural_atmosphere_primary(
                    world,
                    seed,
                    tick,
                    start_m + Vector::new(metre as f32, 0.0),
                )
                .surface_wind_convergence_per_s
            })
            .collect();
        let range_per_s = convergence_per_s.iter().copied().fold(f32::MIN, f32::max)
            - convergence_per_s.iter().copied().fold(f32::MAX, f32::min);
        let largest_step_per_s = convergence_per_s
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0, f32::max);
        assert!(
            largest_step_per_s < 0.1 * range_per_s,
            "case {case}: a {largest_step_per_s}/s step within a {range_per_s}/s range"
        );
    }
}

/// Weather changes over one tick by about its usual amount however late the
/// clock, including at ticks where several fields' noise times have grown
/// past 2^13.
#[test]
fn weather_changes_by_its_usual_amount_over_each_late_tick() {
    let world = WorldGeometry::default();
    let positions: Vec<Vector> = (0..200)
        .map(|index| {
            Vector::new(
                (index % 20) as f32 * 3_100.0 - 30_000.0,
                (index / 20) as f32 * 4_300.0 - 20_000.0,
            )
        })
        .collect();
    for centre in [20_971_520_u64, 78_643_200, 671_088_640] {
        let primaries = |tick| {
            positions
                .iter()
                .map(|&position| procedural_atmosphere_primary(world, SEED, tick, position))
                .collect::<Vec<_>>()
        };
        // Mean changes over each tick of the gust signal, the pressure
        // gradient and water vapour.
        let mut changes = Vec::new();
        let mut previous = primaries(centre - 8);
        for tick in centre - 7..=centre + 8 {
            let current = primaries(tick);
            let mut change = [0.0_f32; 3];
            for (before, after) in previous.iter().zip(&current) {
                change[0] += (after.surface_gust_signal - before.surface_gust_signal).abs();
                change[1] += (after.pressure_potential_gradient_hpa_per_m
                    - before.pressure_potential_gradient_hpa_per_m)
                    .length();
                change[2] += (after.water_vapor_g_kg - before.water_vapor_g_kg).abs();
            }
            changes.push(change);
            previous = current;
        }
        for field in 0..3 {
            let mut field_changes: Vec<f32> = changes.iter().map(|change| change[field]).collect();
            field_changes.sort_by(f32::total_cmp);
            let median = field_changes[field_changes.len() / 2];
            let largest = field_changes[field_changes.len() - 1];
            // Over sixteen ticks a smooth field's rate of change barely varies.
            assert!(
                largest <= 2.0 * median,
                "field {field} near tick {centre}: a {largest} change against a median {median}",
            );
        }
    }
}

#[test]
fn evolving_weather_fields_advance_over_an_hour_at_huge_ticks_without_offsets() {
    let world = geometry();
    let scalar_before = scalar_field_time_coordinates(u64::MAX - 216_000);
    let scalar_after = scalar_field_time_coordinates(u64::MAX);
    let vector_before = vector_field_time_coordinates(world, u64::MAX - 216_000);
    let vector_after = vector_field_time_coordinates(world, u64::MAX);

    assert_ne!(scalar_before.air_temperature, scalar_after.air_temperature);
    assert_ne!(
        scalar_before.upper_air_temperature,
        scalar_after.upper_air_temperature
    );
    assert_ne!(scalar_before.water_vapor, scalar_after.water_vapor);
    assert_ne!(vector_before.pressure, vector_after.pressure);
    assert_ne!(vector_before.ocean_current, vector_after.ocean_current);
}

/// Over a bed shallower than a dinghy's draft plus half the sea's
/// significant height, the troughs of the waves fitted over its hull ground
/// it and their crests float it, within a minute.
#[test]
fn a_boat_grounds_in_the_troughs_over_a_shallow_bed() {
    let world = WorldGeometry::default();
    let draft_m = dinghy_parameters().draft_m;
    // Shallows off a beach of the default world.
    let position_m = (0..40_000)
        .map(|index| {
            Vector::new(-32_246.0, 9_660.0)
                + 5.0 * Vector::new((index % 200) as f32, (index / 200) as f32)
        })
        .find(|&position_m| {
            let sample = procedural_world_environment(world, SEED, TICK, position_m);
            let depth_m = sample.environment.water_depth_m;
            let height_m = f64::from(sample.ocean.significant_wave_height_m);
            depth_m > draft_m + 0.1 * height_m && depth_m < draft_m + 0.4 * height_m
        })
        .expect("shallows a little deeper than the draft");
    let depths_m: Vec<f64> = (0..TICKS_PER_SECOND * 60)
        .step_by(3)
        .map(|tick| {
            procedural_match_environment(world, SEED, TICK + tick, position_m.as_dvec2(), 0.0)
                .water_depth_m
        })
        .collect();
    assert!(
        depths_m.iter().any(|&depth_m| depth_m < draft_m)
            && depths_m.iter().any(|&depth_m| depth_m > draft_m),
        "at {position_m:?}, depths {:?} m against a {draft_m} m draft",
        (
            depths_m.iter().copied().fold(f64::INFINITY, f64::min),
            depths_m.iter().copied().fold(0.0, f64::max)
        ),
    );
}
