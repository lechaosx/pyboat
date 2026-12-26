use std::{
    collections::BTreeMap,
    fs,
    io::BufReader,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

use browser::{PlaceView, find_place};
use game::{
    OceanWaveForcing, Swell, Waterplane, background_swell, broad_landform_elevation_m,
    celestial_disc_visibility_at_height, celestial_lighting, celestial_lighting_at_height,
    hull_wave_fit, moon_phase, ocean_wave_state, procedural_ground_elevation_m,
    procedural_terrain_elevation_m, procedural_water_depth_m, procedural_water_height_m,
    procedural_weather, procedural_world_environment, procedural_world_environment_interpolated,
    rain_rate_mm_h, world_celestial_conditions,
};
use rapier2d_f64::glamx::Vec2 as Vector;
use simulation::{TICKS_PER_SECOND, WorldGeometry};

const SEED: u64 = 0x5eed;

#[test]
fn direct_sun_and_moon_light_extinguish_at_the_geometric_horizon() {
    let world = WorldGeometry::default();
    let position_m = (-16..=16)
        .map(|index| Vector::new(index as f32 * 500.0, 0.0))
        .find(|position| procedural_terrain_elevation_m(world, SEED, *position) < -20.0)
        .unwrap();
    for source in 0..2 {
        let light_at =
            |time| celestial_lighting(world_celestial_conditions(world, time, position_m));
        // The water surface receives the light; a tide above the datum lowers
        // its horizon.
        let height_above_horizon = |time: f64| {
            let light = light_at(time);
            let water_height_m = procedural_world_environment(
                world,
                SEED,
                (time * simulation::TICKS_PER_SECOND as f64) as u64,
                position_m,
            )
            .water_height_m
            .max(0.0);
            let world_radius_m = (world.width_m() as f32) / std::f32::consts::TAU;
            let horizon_z =
                -(1.0 - (world_radius_m / (world_radius_m + water_height_m)).powi(2)).sqrt();
            let z = if source == 0 {
                light.sun_direction[2]
            } else {
                light.moon_direction[2]
            };
            (z - horizon_z) / (1.0 - horizon_z)
        };
        let (mut below, mut above) = (0..28 * 24)
            .map(|hour| (hour as f64 * 3_600.0, (hour + 1) as f64 * 3_600.0))
            .find(|(start, end)| {
                let end_light = light_at(*end);
                height_above_horizon(*start) < 0.0
                    && height_above_horizon(*end) > 0.1
                    // Exposure for daylight or twilight can leave moonlight below
                    // one 8-bit level.
                    && (source == 0
                        || (end_light.moon_intensity > 0.17 * game::FULL_MOON_SUNLIGHT_RATIO
                            && end_light.sun_direction[2] < -0.3))
            })
            .unwrap();
        let visible_time = above;
        for _ in 0..40 {
            let midpoint = (below + above) / 2.0;
            if height_above_horizon(midpoint) < 0.0 {
                below = midpoint;
            } else {
                above = midpoint;
            }
        }
        let gates = if source == 0 { "1,0,0,0" } else { "0,1,0,0" };
        let controls = [
            ("--light-contributions", gates),
            ("--cloud-shadows", "0"),
            ("--landform-lighting", "0,0,320,0"),
        ];
        let visible = render_controlled_image_at(
            world,
            position_m,
            visible_time,
            1.0,
            "scene",
            1,
            1,
            &controls,
        );
        assert!(
            visible[..3].iter().any(|channel| *channel > 0),
            "source {source} did not illuminate the surface"
        );
        let grazing = render_controlled_image_at(
            world,
            position_m,
            (below + above) / 2.0,
            1.0,
            "scene",
            1,
            1,
            &controls,
        );
        assert_eq!(&grazing[..3], &[0, 0, 0], "source {source} at the horizon");
    }
}

#[test]
fn adapted_view_vision_reduces_chroma_everywhere() {
    let world = WorldGeometry::default();
    let mut images = Vec::new();
    for position in [
        Vector::ZERO,
        Vector::new(0.5 * (world.width_m() as f32), 0.0),
    ] {
        for diagnostic in [
            "lighting_night_vision_unadapted",
            "lighting_night_vision_adapted",
        ] {
            images.push(render_diagnostic_image_with_view_at(
                world, position, 0.0, 1.0, diagnostic, 1, 1,
            ));
        }
    }
    assert_eq!(images[0], images[2]);
    assert_eq!(images[1], images[3]);
    let chroma = |color: &[u8]| {
        let channels: Vec<_> = color[..3]
            .iter()
            .copied()
            .map(srgb_channel_to_linear)
            .collect();
        channels.iter().copied().fold(f32::NEG_INFINITY, f32::max)
            - channels.iter().copied().fold(f32::INFINITY, f32::min)
    };
    assert!(chroma(&images[3]) < chroma(&images[2]));
}

/// lighting_model_regressions.wgsl's VISION_REGRESSION_GREY: the linear level
/// at which vision regressions show their reference response.
const VISION_REGRESSION_GREY: f32 = 0.254_152_1;

#[test]
fn night_vision_transitions_from_color_to_rod_sensitivity() {
    let world = WorldGeometry::default();
    let render = |name: &str| {
        render_diagnostic_image_with_view_at(world, Vector::ZERO, 0.0, 1.0, name, 1, 1)
    };
    let gray = render("vision_gray_cones");
    for vision in ["mesopic", "rods"] {
        assert_eq!(gray, render(&format!("vision_gray_{vision}")));
    }
    let white = render("vision_white_cones");
    // Hunt's rods keep about 6% of their amplitude by day. That moves white's
    // contrast with grey by a step, and as rods hardly see red, a pure red
    // shows up to 15% darker by day than cones alone would show it. They also
    // leave a primary's other channels up to 8.07 steps above zero, which a
    // graphics driver may round to 9.
    assert!(white[0].abs_diff(render("vision_white_rods")[0]) <= 1);
    // At this mesopic level, bleached rods respond nearer saturation than the
    // daylight observer does at the matched response (Pattanaik et al. 2000,
    // Eq.2-6), so white shows less contrast with grey than in daylight.
    let white_mesopic = render("vision_white_mesopic");
    assert_eq!(white_mesopic[0], white_mesopic[1]);
    assert_eq!(white_mesopic[1], white_mesopic[2]);
    assert!(
        white_mesopic[0] < white[0],
        "{white_mesopic:?} against {white:?}"
    );
    assert!(
        white_mesopic[0] > gray[0],
        "{white_mesopic:?} against {gray:?}"
    );
    let red = render("vision_red_cones");
    assert!(red[1..3].iter().all(|channel| *channel <= 9), "{red:?}");
    assert!(
        (srgb_channel_to_linear(red[0]) - VISION_REGRESSION_GREY).abs()
            < 0.15 * VISION_REGRESSION_GREY
    );
    let blue = render("vision_blue_cones");
    assert!(blue[..2].iter().all(|channel| *channel <= 9), "{blue:?}");
    assert!(
        (srgb_channel_to_linear(blue[2]) - VISION_REGRESSION_GREY).abs()
            < 0.04 * VISION_REGRESSION_GREY
    );
    for material in ["red", "blue"] {
        let cones = render(&format!("vision_{material}_cones"));
        let mesopic = render(&format!("vision_{material}_mesopic"));
        let rods = render(&format!("vision_{material}_rods"));
        let spread =
            |pixel: &[u8]| pixel[..3].iter().max().unwrap() - pixel[..3].iter().min().unwrap();
        assert!(spread(&cones) > spread(&mesopic));
        assert!(spread(&mesopic) > spread(&rods));
        // Rod-dominated colours approach grey continuously, so a primary
        // keeps a trace of its cone colour.
        assert!(spread(&rods) <= 1, "{rods:?}");
    }
    assert!(
        linear_luminance(&render("vision_blue_rods"))
            > linear_luminance(&render("vision_red_rods"))
    );
    assert!(linear_luminance(&render("vision_red_rods")) < linear_luminance(&red));
}

#[test]
fn night_vision_noise_is_unbiased_bounded_and_continuous() {
    let world = WorldGeometry::default();
    let render = |name: &str| {
        render_diagnostic_image_with_view_at(world, Vector::ZERO, 0.0, 1.0, name, 128, 128)
    };
    let day = render("vision_noise_day");
    let dark = render("vision_noise_dark");
    let bright = render("vision_noise_bright");
    let later = render("vision_noise_later");
    assert!(
        day.as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel == &day[..4])
    );
    assert!(dark != day, "night signal has no variation");
    assert_eq!(dark, render("vision_noise_dark"));
    assert!(dark != later, "noise does not evolve");
    assert_eq!(dark, render("vision_noise_period"));
    for image in [&dark, &bright, &later] {
        let values: Vec<_> = image
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| {
                // The eye's CAT16 round trip, with matrices rounded to six
                // decimals, leaves neutral channels a few parts per million
                // apart, which can straddle an 8-bit step.
                let channels = &pixel[..3];
                assert!(
                    channels.iter().max().unwrap() - channels.iter().min().unwrap() <= 1,
                    "{pixel:?}",
                );
                let value = srgb_channel_to_linear(pixel[0]);
                assert!((value - VISION_REGRESSION_GREY).abs() <= 0.13 * VISION_REGRESSION_GREY);
                value
            })
            .collect();
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        assert!(
            (mean - VISION_REGRESSION_GREY).abs() < 0.01 * VISION_REGRESSION_GREY,
            "biased noise: {mean}",
        );
    }
    let variance = |image: &[u8]| {
        image
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| (srgb_channel_to_linear(pixel[0]) - VISION_REGRESSION_GREY).powi(2))
            .sum::<f32>()
            / (image.len() / 4) as f32
    };
    assert!(variance(&dark) > variance(&bright));
    let before_wrap = render("vision_noise_before_wrap");
    let after_wrap = render("vision_noise_after_wrap");
    assert!(
        before_wrap
            .iter()
            .zip(&after_wrap)
            .all(|(a, b)| a.abs_diff(*b) <= 1)
    );
    assert!(
        render("vision_noise_black")
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[..3] == [0, 0, 0])
    );
}

#[test]
fn rendered_terrain_matches_authoritative_rust_across_rectangles() {
    for (index, world) in [
        WorldGeometry::new(8_000.0, 256_000.0).unwrap(),
        WorldGeometry::new(80_000.0, 40_000.0).unwrap(),
        WorldGeometry::new(256_000.0, 8_000.0).unwrap(),
    ]
    .into_iter()
    .enumerate()
    {
        let position_m = representative_shore(world);
        let output = std::env::temp_dir().join(format!(
            "pyboat-terrain-parity-{}-{index}.png",
            std::process::id(),
        ));
        let capture = Command::new(env!("CARGO_BIN_EXE_playground-capture"))
            .args([
                "--width",
                "1",
                "--height",
                "1",
                "--world-width",
                &(world.width_m() as f32).to_string(),
                "--world-height",
                &(world.height_m() as f32).to_string(),
                "--camera-x",
                &position_m.x.to_string(),
                "--camera-y",
                &position_m.y.to_string(),
                "--view-height",
                "1",
                "--seed",
                &SEED.to_string(),
                "--diagnostic",
                "terrain_elevation",
                "--output",
                output.to_str().unwrap(),
            ])
            .output()
            .expect("headless terrain parity capture should start");
        assert!(
            capture.status.success(),
            "{}",
            String::from_utf8_lossy(&capture.stderr),
        );

        let actual = read_pixel(&output);
        let elevation_m = procedural_terrain_elevation_m(world, SEED, position_m);
        let expected = signed_debug_pixel(elevation_m / 12.0);
        for channel in 0..3 {
            assert!(
                actual[channel].abs_diff(expected[channel]) <= 3,
                "{world:?} at {position_m:?}: {actual:?} != {expected:?} for elevation {elevation_m}",
            );
        }

        fs::remove_file(&output).unwrap();
        fs::remove_file(output.with_extension("json")).unwrap();
    }
}

#[test]
fn rendered_valleys_and_reefs_match_authoritative_rust() {
    let world = WorldGeometry::default();
    for (place, position_m, elevations_m) in [
        ("valley wall", Vector::new(-10_310.0, 774.0), 4.0..8.0),
        ("valley floor", Vector::new(-9_942.0, 3_398.0), -11.5..-9.0),
        ("reef crest", Vector::new(-9_042.0, 3_398.0), -1.2..-0.2),
    ] {
        let expected_m = procedural_terrain_elevation_m(world, SEED, position_m);
        assert!(
            elevations_m.contains(&expected_m),
            "no {place} at {position_m:?} any more, where the ground lies at {expected_m} m",
        );
        let image =
            render_controlled_image_at(world, position_m, 0.0, 1.0, "terrain_elevation", 1, 1, &[]);
        let expected = signed_debug_pixel(expected_m / 12.0);
        for channel in 0..3 {
            assert!(
                image[channel].abs_diff(expected[channel]) <= 3,
                "{place}: {image:?} != {expected:?} for elevation {expected_m}",
            );
        }
    }
}

#[test]
fn rendered_surface_conditions_match_authoritative_rust_at_world_positions() {
    let world = WorldGeometry::new(80_000.0, 40_000.0).unwrap();
    let tick = 0;
    for position_m in [
        Vector::new(1_234.5, -6_789.25),
        Vector::new(1_234.5, 0.75 * (world.height_m() as f32)),
    ] {
        let sample = procedural_world_environment(world, SEED, tick, position_m);
        for (diagnostic, expected) in [
            (
                "surface_air_temperature",
                signed_debug_pixel(sample.weather.surface_air_temperature_c / 40.0),
            ),
            (
                "water_tide_height",
                signed_debug_pixel(sample.water_height_m / 2.0),
            ),
        ] {
            let actual = render_diagnostic_pixel(world, position_m, diagnostic);
            for channel in 0..3 {
                assert!(
                    actual[channel].abs_diff(expected[channel]) <= 8,
                    "{diagnostic} at {position_m:?}: {actual:?} != {expected:?}",
                );
            }
        }
    }
}

/// Three and a half days from a syzygy, where the Moon's lead or lag on the
/// Sun moves high water the most.
#[test]
fn rendered_tide_matches_authoritative_rust_at_an_octant_moon() {
    let world = WorldGeometry::default();
    let position_m = Vector::new(1_234.5, -6_789.25);
    let octant = (0..28 * 24)
        .map(|hour| f64::from(hour) * 3_600.0)
        .find(|&time| {
            let phase = moon_phase(world_celestial_conditions(world, time, position_m));
            (phase - 0.125).abs() < 0.002
        })
        .unwrap();
    for quarter_day in 0..4 {
        let time = octant + 21_600.0 * f64::from(quarter_day);
        let height_m = procedural_water_height_m(world, SEED, time, position_m);
        let actual = render_diagnostic_image_at(world, position_m, time, "water_tide_height", 1, 1);
        let expected = signed_debug_pixel(height_m / 2.0);
        for channel in 0..3 {
            assert!(
                actual[channel].abs_diff(expected[channel]) <= 8,
                "{time} s: {actual:?} != {expected:?} for {height_m} m",
            );
        }
    }
}

#[test]
fn rendered_broad_landform_matches_authoritative_rust() {
    let world = WorldGeometry::default();
    let mut compared = 0;
    for (position_m, actual) in render_world_positions(world, 0.0, "terrain_broad_landform") {
        let expected_m = broad_landform_elevation_m(world, SEED, position_m);
        // The diagnostic resolves about 4 cm within 8 m of sea level.
        if !(-7.0..=7.0).contains(&expected_m) {
            continue;
        }
        let expected = signed_debug_pixel(expected_m / 8.0);
        for channel in 0..3 {
            assert!(
                actual[channel].abs_diff(expected[channel]) <= 2,
                "broad landform at {position_m:?}: {actual:?} != {expected:?} ({expected_m} m)",
            );
        }
        compared += 1;
    }
    assert!(
        compared >= 4,
        "only {compared} positions were near sea level"
    );
}

#[test]
fn rendered_instability_matches_authoritative_rust_upper_air() {
    let world = WorldGeometry::default();
    let mut compared = 0;
    for (position_m, pixel) in render_world_positions(world, 0.0, "weather_instability") {
        let expected = procedural_world_environment(world, SEED, 0, position_m)
            .weather
            .instability;
        // Saturated instability hides the 500 hPa temperature it derives from.
        if !(0.1..=0.9).contains(&expected) {
            continue;
        }
        let actual = scalar_debug_amount(&pixel);
        assert!(
            (actual - expected).abs() < 0.05,
            "instability at {position_m:?}: rendered {actual}, Rust {expected}",
        );
        compared += 1;
    }
    assert!(
        compared >= 4,
        "only {compared} positions had unsaturated instability"
    );
}

/// Relative humidity divides total water, a ratio to saturation at the air
/// mass's temperature, by saturation at the current temperature, so the
/// curve's base coefficient cancels. It checks the curve's slope and phase
/// across the daily departure, on both sides of freezing.
#[test]
fn rendered_relative_humidity_matches_authoritative_rust() {
    let world = WorldGeometry::default();
    let (mut freezing, mut thawed) = (0, 0);
    for (position_m, pixel) in render_world_positions(world, 0.0, "weather_relative_humidity") {
        let weather = procedural_world_environment(world, SEED, 0, position_m).weather;
        let expected = weather.relative_humidity;
        // The diagnostic saturates at 1.5.
        if !(0.2..=1.4).contains(&expected) {
            continue;
        }
        let actual = 1.5 * scalar_debug_amount(&pixel);
        assert!(
            (actual - expected).abs() < 0.015,
            "relative humidity at {position_m:?}, {} °C: rendered {actual}, Rust {expected}",
            weather.surface_air_temperature_c,
        );
        if weather.surface_air_temperature_c < 0.0 {
            freezing += 1;
        } else {
            thawed += 1;
        }
    }
    assert!(
        freezing >= 4 && thawed >= 4,
        "only {freezing} freezing and {thawed} thawed positions compared"
    );
}

/// Also from a clock some 2400 years on, where the fastest weather field's
/// noise-time lattice indices have wrapped past the i32 range.
#[test]
fn rendered_low_cloud_and_rain_match_authoritative_rust() {
    let world = WorldGeometry::default();
    for start_seconds in [0.0, 7.5e10] {
        let (mut compared_cover, mut compared_rain) = (0, 0);
        for clock in 0..4 {
            if compared_cover >= 6 && compared_rain >= 6 {
                break;
            }
            let world_time_seconds = start_seconds + f64::from(clock) * 21_600.0;
            let tick = (world_time_seconds * TICKS_PER_SECOND as f64) as u64;
            let [cover, rain] = ["weather_low_coverage", "weather_rain"]
                .map(|diagnostic| render_world_positions(world, world_time_seconds, diagnostic));
            for ((position_m, cover), (_, rain)) in cover.into_iter().zip(rain) {
                let weather = procedural_world_environment(world, SEED, tick, position_m).weather;
                for (label, pixel, expected, compared) in [
                    ("cover", cover, weather.cloudiness, &mut compared_cover),
                    ("rain", rain, weather.rain_intensity, &mut compared_rain),
                ] {
                    // Partial values show the whole scheme; saturated ones hide it.
                    if !(0.05..=0.95).contains(&expected) {
                        continue;
                    }
                    let actual = scalar_debug_amount(&pixel);
                    assert!(
                        (actual - expected).abs() < 0.05,
                        "{label} at {position_m:?}, {world_time_seconds} s: rendered {actual}, \
                         Rust {expected}",
                    );
                    *compared += 1;
                }
            }
        }
        assert!(
            compared_cover >= 6 && compared_rain >= 6,
            "from {start_seconds} s, only {compared_cover} partial cover and {compared_rain} \
             partial rain positions",
        );
    }
}

#[test]
fn rendered_deck_cover_matches_authoritative_rust_upper_cloudiness() {
    let world = WorldGeometry::default();
    let mut compared = 0;
    for clock in 0..4 {
        if compared >= 8 {
            break;
        }
        let world_time_seconds = f64::from(clock) * 21_600.0;
        let tick = (world_time_seconds * TICKS_PER_SECOND as f64) as u64;
        for (position_m, pixel) in
            render_world_positions(world, world_time_seconds, "lighting_ambient_sky_occlusion")
        {
            let expected = procedural_world_environment(world, SEED, tick, position_m)
                .weather
                .upper_cloudiness;
            // Partial values show the whole formula; saturated ones hide it.
            if !(0.05..=0.95).contains(&expected) {
                continue;
            }
            let actual = scalar_debug_amount(&pixel);
            assert!(
                (actual - expected).abs() < 0.05,
                "deck cover at {position_m:?}: rendered {actual}, Rust {expected}",
            );
            compared += 1;
        }
    }
    assert!(compared >= 8, "only {compared} partial deck covers");
}

/// Points of `lighting_wave_surface`: `count` of them (53, 31) m apart from
/// `camera_m`.
fn wave_surface_points(camera_m: Vector, count: usize) -> Vec<Vector> {
    (0..count)
        .map(|point| camera_m + point as f32 * Vector::new(53.0, 31.0))
        .collect()
}

/// The water's surface the renderer draws at `wave_surface_points`, its
/// height and slope at each, filtered by a pixel footprint of
/// `footprint_m`, the height of the one-row view.
fn rendered_wave_surfaces(
    world: WorldGeometry,
    camera_m: Vector,
    world_time_seconds: f64,
    footprint_m: f32,
    count: usize,
) -> Vec<(f32, Vector)> {
    let pixels = render_diagnostic_image_with_view_at(
        world,
        camera_m,
        world_time_seconds,
        footprint_m,
        "lighting_wave_surface",
        3 * count as u32,
        1,
    );
    let values: Vec<f32> = pixels
        .chunks(4)
        .map(|pixel| f32::from(pixel[0]) * 256.0 + f32::from(pixel[1]) - 32_768.0)
        .collect();
    values
        .chunks(3)
        .map(|point| (point[0] / 1000.0, Vector::new(point[1], point[2]) / 1.0e4))
        .collect()
}

/// The authoritative surface the renderer draws at a clock, filtered by a
/// pixel footprint of `footprint_m`: the wind sea of the environment's
/// resolved wind over its depth, without the swell, with the environment
/// sample that sets it and the unfiltered sea's significant height.
fn drawn_surface(
    world: WorldGeometry,
    time_s: f64,
    position_m: Vector,
    footprint_m: f32,
) -> (game::WorldEnvironment, f32, game::SurfaceFit) {
    let tick_position = time_s * TICKS_PER_SECOND as f64;
    let tick = tick_position.floor() as u64;
    let fraction = (tick_position - tick as f64) as f32;
    let sample = procedural_world_environment_interpolated(world, SEED, tick, fraction, position_m);
    let forcing = OceanWaveForcing {
        swell: Swell::NONE,
        ..sample.wave_forcing
    };
    let point = Waterplane {
        heading_rad: 0.0,
        length_m: 0.0,
        beam_m: 0.0,
    };
    (
        sample,
        ocean_wave_state(world, SEED, tick, fraction, position_m, forcing)
            .significant_wave_height_m,
        hull_wave_fit(
            world,
            SEED,
            tick,
            fraction,
            position_m,
            forcing,
            point,
            f64::from(footprint_m),
        )
        .wind_sea,
    )
}

/// The renderer draws the authoritative wind sea, leaving the swell out and
/// filtering it by the pixel's footprint: at deep open-water points in a
/// calm, a moderate sea and the two stormiest seas a survey finds, at a whole
/// and a fractional clock, for footprints of a millimetre and of 240 m and
/// 2 km views of 1080 and 540 rows, at least 450 of the 1152 points, its
/// height agrees with Rust's within 2 mm plus 0.05% of the significant
/// height, and its slope within 0.001, under 1% of a fully developed sea's
/// steepness, 2π Hs / λ_p = 0.16.
#[test]
fn rendered_waves_match_authoritative_rust() {
    let world = WorldGeometry::default();
    let deep = |time_s: f64, position_m: Vector, footprint_m: f32| {
        let (sample, height_m, drawn) = drawn_surface(world, time_s, position_m, footprint_m);
        // Wide footprints draw the pack's floes coarser than Rust decides them.
        let clear_of_the_pack = sample.surface_climate.polar_ice_closure <= 0.0;
        (sample.environment.water_depth_m >= 100.0 && clear_of_the_pack)
            .then_some((height_m, drawn))
    };
    let mut compared = 0;
    for time_s in [0.0, 4_321.37] {
        let mut seas: Vec<(f32, Vector)> = (0..600)
            .map(|index| {
                Vector::new(
                    (index % 30) as f32 * 2_011.0 - 30_000.0,
                    (index / 30) as f32 * 2_903.0 - 29_000.0,
                )
            })
            .filter_map(|position_m| {
                deep(time_s, position_m, 0.001).map(|(height_m, _)| (height_m, position_m))
            })
            .collect();
        seas.sort_by(|left, right| left.0.total_cmp(&right.0));
        let cameras = [
            seas[0],
            seas[seas.len() / 2],
            seas[seas.len() - 2],
            seas[seas.len() - 1],
        ];
        assert!(cameras[3].0 >= 8.0, "stormiest sea {} m", cameras[3].0);
        for footprint_m in [0.001, 240.0 / 1080.0, 2_000.0 / 540.0] {
            for (_, camera_m) in cameras {
                let rendered = rendered_wave_surfaces(world, camera_m, time_s, footprint_m, 48);
                for (position_m, (height, slope)) in
                    wave_surface_points(camera_m, 48).into_iter().zip(rendered)
                {
                    let Some((height_m, drawn)) = deep(time_s, position_m, footprint_m) else {
                        continue;
                    };
                    let height_error = (f64::from(height) - drawn.height_m).abs();
                    assert!(
                        height_error <= 0.002 + 0.0005 * f64::from(height_m),
                        "height at {position_m:?}, {time_s} s, footprint {footprint_m} m, Hs {height_m} m: rendered {height} m, Rust {} m",
                        drawn.height_m,
                    );
                    assert!(
                        (slope.as_dvec2() - drawn.slope).length() <= 0.001,
                        "slope at {position_m:?}, {time_s} s, footprint {footprint_m} m, Hs {height_m} m: rendered {slope:?}, Rust {:?}",
                        drawn.slope,
                    );
                    compared += 1;
                }
            }
        }
    }
    assert!(compared >= 450, "only {compared} deep points compared");
}

/// The swell the renderer's consumers read, run-up and the lab maps, is the
/// authoritative one: at water across latitudes from pole to pole, in the open
/// and behind land, at a whole and a fractional clock, its significant height
/// and peak period agree with Rust's within 0.1% and its direction within
/// 0.002 rad.
#[test]
fn rendered_background_swell_matches_authoritative_rust() {
    let world = WorldGeometry::default();
    let (mut compared, mut sheltered) = (0, 0);
    for time_s in [37.0, 561_600.25] {
        let tick_position = time_s * TICKS_PER_SECOND as f64;
        let tick = tick_position.floor() as u64;
        let fraction = (tick_position - tick as f64) as f32;
        for (index, latitude) in [-85.0_f32, -50.0, -20.0, -0.4, 0.3, 15.0, 45.0, 75.0]
            .into_iter()
            .cycle()
            .take(24)
            .enumerate()
        {
            let camera_m = Vector::new(
                index as f32 * 2_600.0 - 30_000.0,
                latitude / 180.0 * world.height_m() as f32,
            );
            let pixels = render_diagnostic_image_with_view_at(
                world,
                camera_m,
                time_s,
                0.001,
                "lighting_background_swell",
                4 * 8,
                1,
            );
            let values: Vec<f64> = pixels
                .chunks(4)
                .map(|pixel| f64::from(pixel[0]) * 256.0 + f64::from(pixel[1]))
                .collect();
            for (position_m, point) in wave_surface_points(camera_m, 8)
                .into_iter()
                .zip(values.chunks(4))
            {
                let forcing = procedural_world_environment_interpolated(
                    world, SEED, tick, fraction, position_m,
                )
                .wave_forcing;
                if forcing.water_depth_m <= 0.0 {
                    continue;
                }
                let swell = forcing.swell;
                let open = background_swell(world, SEED, tick, fraction, position_m);
                let period_s = std::f64::consts::TAU / (9.81 * swell.peak_wavenumber_per_m).sqrt();
                let height_m = point[0] / 1000.0;
                let rendered_period_s = point[1] / 1000.0;
                let rendered_direction =
                    ((point[3] - 32_768.0) / 1.0e4).atan2((point[2] - 32_768.0) / 1.0e4);
                let direction_error = (rendered_direction - swell.direction_rad)
                    .sin()
                    .atan2((rendered_direction - swell.direction_rad).cos())
                    .abs();
                assert!(
                    (height_m - swell.significant_height_m).abs()
                        <= 0.001 + 0.001 * swell.significant_height_m
                        && (rendered_period_s - period_s).abs() <= 0.001 + 0.001 * period_s
                        && direction_error <= 0.002,
                    "at {position_m:?}, {time_s} s: rendered Hs {height_m} m, Tp {rendered_period_s} s, direction {rendered_direction} rad; Rust {swell:?}, Tp {period_s} s",
                );
                compared += 1;
                sheltered +=
                    usize::from(swell.significant_height_m < 0.7 * open.significant_height_m);
            }
        }
    }
    assert!(
        compared >= 200 && sheltered >= 20,
        "{compared} points at sea, {sheltered} behind land",
    );
}

#[test]
fn rendered_resolved_wind_direction_matches_authoritative_rust() {
    let world = WorldGeometry::default();
    let mut tropical = 0;
    for index in 0..24 {
        let position_m = Vector::new(
            index as f32 * 2_700.0 - 30_000.0,
            (index as f32 + 0.5) / 24.0 * (world.height_m() as f32)
                - 0.5 * (world.height_m() as f32),
        );
        let weather = procedural_world_environment(world, SEED, 0, position_m).weather;
        let expected = weather.wind_velocity_m_s - weather.surface_gust_velocity_m_s;
        if expected.length() < 0.5 {
            continue;
        }
        // A one-metre view leaves the diagnostic's pressure unfiltered.
        let pixel = render_diagnostic_image_with_view_at(
            world,
            position_m,
            0.0,
            1.0,
            "wind_resolved_surface",
            1,
            1,
        );
        // The diagnostic colours direction (x, y) as (1 + x, 1 + y, 1 - x) / 2,
        // scaled by a speed-dependent brightness.
        let [red, green, blue] = [0, 1, 2].map(|channel| srgb_channel_to_linear(pixel[channel]));
        let brightness = red + blue;
        let actual = Vector::new((red - blue) / brightness, 2.0 * green / brightness - 1.0);
        let difference_degrees = actual.angle_to(expected).to_degrees().abs();
        assert!(
            difference_degrees < 2.0,
            "resolved wind at {position_m:?}, latitude {}: rendered direction {actual:?}, Rust {expected:?}",
            world.latitude_degrees(f64::from(position_m.y)),
        );
        tropical += usize::from(world.latitude_degrees(f64::from(position_m.y)).abs() < 20.0);
    }
    assert!(tropical >= 4, "only {tropical} tropical positions compared");
}

/// The share of the wind land leaves over the water is the one that slows
/// boats.
#[test]
fn rendered_land_wind_share_matches_authoritative_rust() {
    let world = WorldGeometry::default();
    let mut sheltered = 0;
    for index in 0..48 {
        let camera_m = Vector::new(
            index as f32 * 1_300.0 - 30_000.0,
            ((index * 7 % 48) as f32 / 48.0 - 0.5) * 44_000.0,
        );
        let pixels = render_diagnostic_image_with_view_at(
            world,
            camera_m,
            0.0,
            0.001,
            "lighting_land_wind_share",
            16,
            1,
        );
        for (position_m, pixel) in wave_surface_points(camera_m, 16)
            .into_iter()
            .zip(pixels.chunks(4))
        {
            let environment = procedural_world_environment(world, SEED, 0, position_m);
            let expected = environment.environment.true_wind_velocity_m_s.length()
                / f64::from(environment.weather.wind_velocity_m_s.length());
            let rendered = (f64::from(pixel[0]) * 256.0 + f64::from(pixel[1])) / 1.0e4;
            assert!(
                (rendered - expected).abs() < 0.01,
                "at {position_m:?}: rendered {rendered}, Rust {expected}",
            );
            sheltered += usize::from(expected < 0.9);
        }
    }
    assert!(sheltered >= 20, "only {sheltered} points behind land");
}

#[test]
fn rendered_current_matches_authoritative_rust() {
    let world = WorldGeometry::default();
    let mut compared = 0;
    for index in 0..400 {
        let position_m = Vector::new(
            (index % 20) as f32 * 1_610.0 - 16_000.0,
            (index / 20) as f32 * 1_630.0 - 16_000.0,
        );
        // Shelf water, where the land bends and blocks the stream.
        if !(-9.0..-1.0).contains(&broad_landform_elevation_m(world, SEED, position_m)) {
            continue;
        }
        let current_m_s = procedural_world_environment(world, SEED, 0, position_m)
            .ocean
            .current_velocity_m_s;
        let speed_m_s = current_m_s.length();
        if speed_m_s < 0.05 {
            continue;
        }
        // `wind_debug_color` of the current as a wind ten times as fast.
        let direction = current_m_s / speed_m_s;
        let share = (10.0 * speed_m_s / 20.0).min(1.0);
        let brightness = 0.35 + 0.65 * share * share * (3.0 - 2.0 * share);
        let expected = [direction.x, direction.y, -direction.x]
            .map(|component| linear_channel_byte(brightness * (0.5 + 0.5 * component)));
        let actual = render_diagnostic_image_with_view_at(
            world,
            position_m,
            0.0,
            1.0,
            "water_ocean_current",
            1,
            1,
        );
        for channel in 0..3 {
            assert!(
                actual[channel].abs_diff(expected[channel]) <= 4,
                "current at {position_m:?}: rendered {actual:?}, Rust {expected:?} ({current_m_s:?} m/s)",
            );
        }
        compared += 1;
    }
    assert!(compared >= 10, "only {compared} positions compared");
}

#[test]
fn rendered_snow_cover_matches_authoritative_rust() {
    let world = WorldGeometry::default();
    let world_time_seconds = world_time_for_season_phase(0.06);
    let tick = (world_time_seconds * TICKS_PER_SECOND as f64) as u64;
    let mut compared = Vec::new();
    for (position_m, pixel) in
        render_world_positions(world, world_time_seconds, "climate_spatial_snow")
    {
        let sample = procedural_world_environment(world, SEED, tick, position_m);
        let expected = sample.surface_climate.seasonal_snow_cover;
        let anomaly_c = sample.weather.primary.surface_air_temperature_anomaly_c;
        // The air-mass anomaly moves snow through ground temperature most where
        // the anomaly is large, the ground near freezing, and cover partial.
        if !(0.1..=0.9).contains(&expected)
            || sample.surface_climate.ground_temperature_c.abs() > 4.0
            || anomaly_c.abs() < 4.0
        {
            continue;
        }
        compared.push((
            position_m,
            pixel[0],
            scalar_debug_pixel(expected)[0],
            expected,
        ));
    }
    assert!(
        compared.len() >= 4,
        "only {} positions had partial snow under a strong anomaly",
        compared.len(),
    );
    // Within one 8-bit level of the diagnostic, Rust's cover encoded alike.
    assert!(
        compared
            .iter()
            .all(|(_, actual, expected, _)| actual.abs_diff(*expected) <= 1),
        "rendered and Rust-encoded snow cover levels, with Rust's cover: {compared:?}",
    );
}

#[test]
fn rendered_surface_temperature_is_continuous_across_a_pole() {
    let world = WorldGeometry::default();
    let pole_y_m = 0.5 * (world.height_m() as f32);
    let before = render_diagnostic_pixel(
        world,
        Vector::new(0.0, pole_y_m - 0.000001 * (world.height_m() as f32)),
        "surface_air_temperature",
    );
    let after = render_diagnostic_pixel(
        world,
        Vector::new(0.0, pole_y_m + 0.000001 * (world.height_m() as f32)),
        "surface_air_temperature",
    );

    for channel in 0..3 {
        assert!(before[channel].abs_diff(after[channel]) <= 1);
    }
}

#[test]
fn rendered_solar_eclipse_matches_authoritative_celestial_geometry() {
    let world = WorldGeometry::default();
    let world_time_seconds = 105.0 * 86_400.0;
    let position_m = Vector::new(9_599.998, -23_822.223);
    let lighting = celestial_lighting(world_celestial_conditions(
        world,
        world_time_seconds,
        position_m,
    ));
    assert!(lighting.solar_eclipse_fraction > 0.5);
    let actual = render_diagnostic_image_with_view_at(
        world,
        position_m,
        world_time_seconds,
        1.0,
        "lighting_solar_eclipse_coverage",
        1,
        1,
    );
    let expected = scalar_debug_pixel(lighting.solar_eclipse_fraction);

    for channel in 0..3 {
        assert!(
            actual[channel].abs_diff(expected[channel]) <= 4,
            "{actual:?} != {expected:?} for {:?}",
            lighting.solar_eclipse_fraction,
        );
    }
}

#[test]
fn rendered_surface_sun_amount_uses_receiver_elevation() {
    let world = WorldGeometry::default();
    let position_m = (0..64)
        .flat_map(|y_index| {
            (0..64).map(move |x_index| {
                Vector::new(
                    (world.width_m() as f32) * (x_index as f32 / 64.0 - 0.5),
                    (world.height_m() as f32) * (y_index as f32 / 128.0 - 0.25),
                )
            })
        })
        .max_by(|left, right| {
            procedural_terrain_elevation_m(world, SEED, *left)
                .total_cmp(&procedural_terrain_elevation_m(world, SEED, *right))
        })
        .unwrap();
    let elevation_m = procedural_terrain_elevation_m(world, SEED, position_m);
    assert!(elevation_m > 0.0);
    let (world_time_seconds, expected) = (0..24 * 60)
        .map(|minute| minute as f64 * 60.0)
        .find_map(|world_time_seconds| {
            let conditions = world_celestial_conditions(world, world_time_seconds, position_m);
            let datum = celestial_lighting(conditions);
            let elevated = celestial_lighting_at_height(world, conditions, elevation_m);
            // A low Sun stands higher above the raised receiver's lower Earth
            // horizon and crosses less air there.
            (datum.sun_intensity > 0.0 && elevated.sun_intensity > datum.sun_intensity + 0.04)
                .then_some((world_time_seconds, elevated.sun_intensity))
        })
        .expect("elevated terrain should see more of a low Sun than the datum");

    let actual = render_diagnostic_image_with_view_at(
        world,
        position_m,
        world_time_seconds,
        1.0,
        "lighting_surface_sun_amount",
        1,
        1,
    );
    let expected = scalar_debug_pixel(expected);
    for channel in 0..3 {
        assert!(
            actual[channel].abs_diff(expected[channel]) <= 4,
            "{actual:?} != {expected:?} at elevation {elevation_m}",
        );
    }
}

#[test]
fn rendered_cloud_layer_sun_visibility_uses_the_world_horizon() {
    let world = WorldGeometry::default();
    let world_time_seconds = 0.0;
    let position_m = (0..4_096)
        .map(|index| {
            Vector::new(
                (world.width_m() as f32) * (index as f32 / 4_096.0 - 0.5),
                0.0,
            )
        })
        .find(|position_m| {
            let sun_z = celestial_lighting(world_celestial_conditions(
                world,
                world_time_seconds,
                *position_m,
            ))
            .sun_direction[2];
            (-0.205..=-0.195).contains(&sun_z)
        })
        .expect("the equator should cross the selected twilight elevation");
    let sun_z = celestial_lighting(world_celestial_conditions(
        world,
        world_time_seconds,
        position_m,
    ))
    .sun_direction[2];

    for (diagnostic, height_m) in [
        ("lighting_low_cloud_sun_visibility", 900.0),
        ("lighting_canopy_sun_visibility", 3_600.0),
    ] {
        let actual = render_diagnostic_image_with_view_at(
            world,
            position_m,
            world_time_seconds,
            1.0,
            diagnostic,
            1,
            1,
        );
        let expected = scalar_debug_pixel(celestial_disc_visibility_at_height(
            world, height_m, sun_z, 0.00465,
        ));
        for channel in 0..3 {
            assert!(
                actual[channel].abs_diff(expected[channel]) <= 4,
                "{diagnostic}: {actual:?} != {expected:?} at sun z {sun_z}",
            );
        }
    }
}

#[test]
fn full_canopy_passes_a_moonless_nights_light_as_thick_clouds_do() {
    let world = WorldGeometry::default();
    let position_m = Vector::ZERO;
    let world_time_seconds = (0..28 * 24 * 6)
        .map(|step| step as f64 * 600.0)
        .find(|time| {
            let light = celestial_lighting(world_celestial_conditions(world, *time, position_m));
            // Still above the canopy's horizon, so the canopy could see the Sun.
            (-30.0_f32.to_radians().sin()..-25.0_f32.to_radians().sin())
                .contains(&light.sun_direction[2])
                && light.moon_direction[2] < (-10.0_f32).to_radians().sin()
        })
        .expect("the lunar month should hold a moonless night");
    let render = |diagnostic| {
        render_diagnostic_image_at(world, position_m, world_time_seconds, diagnostic, 1, 1)
    };
    let clear = render("lighting_canopy_transfer_clear");
    // A full deck stops the Sun's beam where it crosses the deck's level on the
    // far side, so the underside receives none of it and only the night sky's
    // diffuse light arrives. Thick clouds that absorb nothing pass
    // 1 / (1.072 + 0.75 (1 - g) tau) of that (Atmos. Chem. Phys. 6, 5537, 2006).
    for (diagnostic, optical_depth) in [
        ("lighting_canopy_transfer_thin", 6.0),
        ("lighting_canopy_transfer_thick", 30.0),
    ] {
        let covered = render(diagnostic);
        let passed = 1.0 / (1.072 + 0.75 * 0.15 * optical_depth);
        let ratio = linear_luminance(&covered) / linear_luminance(&clear);
        let tolerance = 0.02 + ratio * (green_step(&covered) + green_step(&clear));
        assert!(
            (ratio - passed).abs() <= tolerance,
            "{diagnostic}: ratio {ratio}, not {passed} within {tolerance}",
        );
    }
}

#[test]
fn thin_full_canopy_passes_twilight_sky_light() {
    let world = WorldGeometry::default();
    let position_m = Vector::ZERO;
    for sun_degrees in [0.0_f32, -3.5, -7.0] {
        let target_z = sun_degrees.to_radians().sin();
        let time_seconds = (0..28 * 24 * 6)
            .map(|step| step as f64 * 600.0)
            .filter(|time| {
                let light =
                    celestial_lighting(world_celestial_conditions(world, *time, position_m));
                light.moon_direction[2] < (-10.0_f32).to_radians().sin()
            })
            .min_by(|left, right| {
                let offset = |time| {
                    let light =
                        celestial_lighting(world_celestial_conditions(world, time, position_m));
                    (light.sun_direction[2] - target_z).abs()
                };
                offset(*left).total_cmp(&offset(*right))
            })
            .unwrap();
        let render = |diagnostic| {
            render_diagnostic_image_at(world, position_m, time_seconds, diagnostic, 1, 1)
        };
        let clear = render("lighting_canopy_transfer_clear");
        // A full canopy of optical depth 0 and 1: with the Sun at or below the
        // canopy's level its light reaches the layer diffuse, which passes the
        // two-stream transmittance 2 / (2 + 1.66 (1 - g) tau).
        for (diagnostic, optical_depth) in [
            ("lighting_canopy_transfer_zero", 0.0_f32),
            ("lighting_canopy_transfer_veil", 1.0),
        ] {
            let covered = render(diagnostic);
            let transmittance = 2.0 / (2.0 + 1.66 * 0.15 * optical_depth);
            let lowest = transmittance / (1.0 + green_step(&covered) + green_step(&clear));
            let ratio = linear_luminance(&covered) / linear_luminance(&clear);
            assert!(
                ratio >= lowest,
                "{diagnostic}: ratio {ratio} below {lowest} with the Sun at {sun_degrees} degrees",
            );
        }
    }
}

/// After a half-covering deck's own sunset, the light its underside reflects
/// to the ground dims and reddens as the Sun's ray grazes lower through the
/// air, so the Sun's disc sets behind the limb on a faint trace. At the deck's
/// level the beam keeps the colour it has from just above it.
#[test]
fn deck_underside_light_fades_and_reddens_as_the_suns_ray_grazes_lower() {
    let world = WorldGeometry::default();
    let width = 1200;
    // A centimetre-wide view keeps every column in the same weather, here
    // where no deck rains out the regional aerosol.
    let image = render_diagnostic_image_with_view_at(
        world,
        Vector::new(0.0, -4_000.0),
        0.0,
        0.01 / width as f32,
        "lighting_canopy_underside_sweep",
        width,
        1,
    );
    // The diagnostic sweeps the Sun from 0.5 degrees above the deck's level to
    // 2.5 degrees below it, with the light in ten-thousandths of a zenith Sun's
    // clear-sky light in red and its red share in green.
    let depression_degrees = |column: usize| -0.5 + 3.0 * (column as f32 + 0.5) / width as f32;
    let pixels = image.as_chunks::<4>().0;
    let light: Vec<f32> = pixels
        .iter()
        .map(|pixel| srgb_channel_to_linear(pixel[0]))
        .collect();
    let red_share: Vec<f32> = pixels
        .iter()
        .map(|pixel| srgb_channel_to_linear(pixel[1]))
        .collect();
    let level = (0..width as usize)
        .find(|column| depression_degrees(*column) > 0.0)
        .unwrap();
    // The deck, 3.6 km up, loses the Sun below the horizon that height has on
    // Earth; the disc starts to set there when its centre is a radius above it.
    let (earth_radius_m, deck_height_m) = (6.371e6_f32, 3_600.0_f32);
    let setting_degrees = (earth_radius_m / (earth_radius_m + deck_height_m))
        .acos()
        .to_degrees()
        - 0.00465_f32.to_degrees();
    let setting = (0..width as usize)
        .rfind(|column| depression_degrees(*column) <= setting_degrees)
        .unwrap();
    let peak = (level..setting)
        .max_by(|left, right| light[*left].total_cmp(&light[*right]))
        .unwrap();
    for column in level..setting {
        assert!(
            (light[column + 1] - light[column]).abs() <= 0.1 * light[peak],
            "light steps from {} to {} at {} degrees down",
            light[column],
            light[column + 1],
            depression_degrees(column),
        );
    }
    for column in peak..setting {
        assert!(
            light[column + 1] <= light[column],
            "light rises at {} degrees down",
            depression_degrees(column),
        );
    }
    // The beam along its grazing path keeps about 4% of its peak there.
    assert!(
        light[setting] <= 0.05 * light[peak],
        "{} of the peak light remains as the disc starts to set {} degrees down",
        light[setting] / light[peak],
        depression_degrees(setting),
    );
    for column in level..setting {
        assert!(
            red_share[column + 1] >= red_share[column],
            "the red share falls at {} degrees down",
            depression_degrees(column),
        );
    }
    assert!(
        red_share[setting] - red_share[level] >= 0.05,
        "red share {} at the deck's level and {} as the disc starts to set",
        red_share[level],
        red_share[setting],
    );
    assert!(
        pixels[level][1].abs_diff(pixels[level - 1][1]) <= 1,
        "colour {:?} just below the deck's level and {:?} just above it",
        pixels[level],
        pixels[level - 1],
    );
}

/// Red, green and blue of the receiver sweep diagnostic
/// `lighting_receiver_{sweep}_sweep` as the Sun sinks from 0.5 degrees above
/// the horizontal of a receiver `height_m` above sea level to 2.5 degrees below
/// it, with the depression of each column in degrees.
fn receiver_sweep(sweep: &str, height_m: f32) -> (Vec<f32>, Vec<f32>, Vec<f32>, Vec<f32>) {
    let width = 1200;
    // A centimetre-wide view keeps every column in the same weather.
    let image = render_diagnostic_image_with_view_at(
        WorldGeometry::default(),
        Vector::ZERO,
        0.0,
        0.01 / width as f32,
        &format!("lighting_receiver_{sweep}_sweep_{height_m}"),
        width,
        1,
    );
    let pixels = image.as_chunks::<4>().0;
    (
        (0..width)
            .map(|column| -0.5 + 3.0 * (column as f32 + 0.5) / width as f32)
            .collect(),
        pixels
            .iter()
            .map(|pixel| srgb_channel_to_linear(pixel[0]))
            .collect(),
        pixels
            .iter()
            .map(|pixel| srgb_channel_to_linear(pixel[1]))
            .collect(),
        pixels
            .iter()
            .map(|pixel| srgb_channel_to_linear(pixel[2]))
            .collect(),
    )
}

/// Once the Sun sinks below a raised receiver's horizontal, its ray grazes
/// ever lower through the air on the way, so the direct light on a surface
/// facing it dims and reddens continuously until the disc sets behind the
/// horizon the receiver's height has on Earth, a hill's as much as a cloud's.
#[test]
fn direct_light_on_raised_receivers_fades_and_reddens_down_to_their_earth_horizon() {
    for height_m in [300.0_f32, 1_000.0] {
        let (depression_degrees, light, red_share, _) = receiver_sweep("beam", height_m);
        let level = depression_degrees
            .iter()
            .position(|depression| *depression > 0.0)
            .unwrap();
        let earth_radius_m = 6.371e6_f32;
        let horizon_degrees = (earth_radius_m / (earth_radius_m + height_m))
            .acos()
            .to_degrees();
        let disc_degrees = 0.00465_f32.to_degrees();
        let set = depression_degrees
            .iter()
            .position(|depression| *depression > horizon_degrees + disc_degrees)
            .unwrap();
        let setting = depression_degrees
            .iter()
            .rposition(|depression| *depression <= horizon_degrees - disc_degrees)
            .unwrap();
        assert!(
            light[level] > 0.0,
            "{height_m} m: no light at its horizontal"
        );
        for column in level - 1..set {
            assert!(
                (light[column + 1] - light[column]).abs() <= 0.1 * light[level],
                "{height_m} m: light steps from {} to {} at {} degrees down",
                light[column],
                light[column + 1],
                depression_degrees[column],
            );
        }
        for column in level..set {
            assert!(
                light[column + 1] <= light[column],
                "{height_m} m: light rises at {} degrees down",
                depression_degrees[column],
            );
        }
        for column in level..setting {
            assert!(
                red_share[column + 1] >= red_share[column],
                "{height_m} m: the red share falls at {} degrees down",
                depression_degrees[column],
            );
        }
        assert!(
            red_share[setting] - red_share[level] >= 0.02,
            "{height_m} m: red share {} at its horizontal and {} as the disc starts to set",
            red_share[level],
            red_share[setting],
        );
        assert!(
            (red_share[level] - red_share[level - 1]).abs() <= 0.01,
            "{height_m} m: red share {} just below its horizontal and {} just above it",
            red_share[level],
            red_share[level - 1],
        );
        assert!(
            light[set..].iter().all(|light| *light == 0.0),
            "{height_m} m: light remains {} degrees down, after the disc has set behind \
             the {horizon_degrees} degree horizon",
            depression_degrees[set],
        );
    }
}

/// A raised receiver's light crosses only the air above it, e^(-h/H) of sea
/// level's in an atmosphere of scale height H, which keeps Earth's ratio to
/// Earth's radius. A light at the horizontal of a receiver 1 km up takes the
/// colour that sea level gives a light whose air mass is that share of the
/// horizontal one.
#[test]
fn raised_receivers_light_crosses_only_the_air_above_them() {
    let height_m = 1_000.0_f32;
    let scale_height_m = 6.371e6 / game::PLANET_RADIUS_SCALE_HEIGHTS;
    let air_mass = game::relative_air_mass(0.0) * (-f64::from(height_m) / scale_height_m).exp();
    let (mut low, mut high) = (0.0_f64, 0.1_f64);
    for _ in 0..60 {
        let sine = 0.5 * (low + high);
        if game::relative_air_mass(sine) > air_mass {
            low = sine;
        } else {
            high = sine;
        }
    }
    let equivalent_degrees = low.asin().to_degrees() as f32;
    let (depression_degrees, _, raised_red_share, _) = receiver_sweep("beam", height_m);
    let (_, _, sea_level_red_share, _) = receiver_sweep("beam", 0.0);
    let column_at = |degrees: f32| {
        (0..depression_degrees.len())
            .min_by(|left, right| {
                (depression_degrees[*left] - degrees)
                    .abs()
                    .total_cmp(&(depression_degrees[*right] - degrees).abs())
            })
            .unwrap()
    };
    let raised = raised_red_share[column_at(0.0)];
    let sea_level = sea_level_red_share[column_at(-equivalent_degrees)];
    assert!(
        (raised - sea_level).abs() <= 0.01,
        "red share {raised} at the horizontal {height_m} m up, {sea_level} at sea level \
         {equivalent_degrees} degrees up",
    );
}

/// Under a full deck, which stops the beam, raised land keeps the diffuse
/// light of the sky above it as the Sun's beam ends behind its horizon: as the
/// light sinks, that light never gains more than the beam's share of clear-sky
/// light at the receiver's horizontal, which the sky leaves faint there.
#[test]
fn diffuse_light_under_a_deck_stays_continuous_where_a_raised_receivers_beam_ends() {
    for height_m in [100.0_f32, 300.0, 1_000.0] {
        let (depression_degrees, diffuse, beam_share, _) = receiver_sweep("deck", height_m);
        let level = depression_degrees
            .iter()
            .position(|depression| *depression > 0.0)
            .unwrap();
        // One 8-bit level of the encoded light.
        let tolerance = 0.01;
        let lowest_before = (level..diffuse.len())
            .map(|column| {
                (
                    column,
                    diffuse[level..=column]
                        .iter()
                        .copied()
                        .fold(f32::INFINITY, f32::min),
                )
            })
            .max_by(|(left, left_min), (right, right_min)| {
                (diffuse[*left] / left_min).total_cmp(&(diffuse[*right] / right_min))
            })
            .unwrap();
        let (column, lowest) = lowest_before;
        let gain = diffuse[column] / lowest - 1.0;
        assert!(
            diffuse[level] > 0.0,
            "{height_m} m: no light at its horizontal"
        );
        assert!(
            gain <= beam_share[level] + tolerance,
            "{height_m} m: diffuse light gains {gain} by {} degrees down, more than the beam's \
             share {} at its horizontal",
            depression_degrees[column],
            beam_share[level],
        );
    }
}

/// CIE 1931 chromaticity x and the correlated colour temperature of a linear
/// sRGB colour, by Hernández-Andrés et al.'s (1999, Appl. Opt. 38) formula for
/// 3,000 to 50,000 K.
fn chromaticity_x_and_colour_temperature_k(rgb: [f32; 3]) -> (f32, f32) {
    let [r, g, b] = rgb;
    let x = 0.4124 * r + 0.3576 * g + 0.1805 * b;
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let z = 0.0193 * r + 0.1192 * g + 0.9505 * b;
    let (x, y) = (x / (x + y + z), y / (x + y + z));
    let n = f64::from((x - 0.3366) / (y - 0.1735));
    let colour_temperature_k = -949.86315
        + 6253.80338 * (-n / 0.92159).exp()
        + 28.70599 * (-n / 0.20039).exp()
        + 0.00004 * (-n / 0.07125).exp();
    (x, colour_temperature_k as f32)
}

/// Below the horizon the clear sky's light turns continuously bluer as the
/// planet's shadow rises toward the ozone layer, whose Chappuis absorption the
/// light still lighting the air above it crosses a second time (Hulburt 1953,
/// J. Opt. Soc. Am. 43). Once the shadow has passed the layer, 4.75 degrees
/// down, the light is at least as blue as the 12,300 K mean measured from the
/// horizon to 5 degrees down (Hernández-Andrés et al. 2001, J. Opt. Soc. Am. A
/// 18), and no bluer than the x 0.215 measured 6 degrees down (Spitschan et
/// al. 2016, Sci. Rep. 6).
#[test]
fn clear_sky_light_turns_bluer_through_twilight() {
    let width = 700;
    // A centimetre-wide view keeps every column in the same weather.
    let image = render_diagnostic_image_with_view_at(
        WorldGeometry::default(),
        Vector::ZERO,
        0.0,
        0.01 / width as f32,
        "lighting_clear_sky_colour_sweep",
        width,
        1,
    );
    let sun_degrees = |column: usize| 1.0 - 7.0 * (column as f32 + 0.5) / width as f32;
    let colours: Vec<[f32; 3]> = image
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| [0, 1, 2].map(|channel| 2.0 * srgb_channel_to_linear(pixel[channel])))
        .collect();
    let blue_share: Vec<f32> = colours.iter().map(|[r, g, b]| b / (r + g + b)).collect();
    // Coincident 8-bit level flips move the blue share by up to about 0.005;
    // switching to a twilight colour at the horizon would step it by about 0.07.
    let (noise, step) = (0.0075, 0.02);
    let horizon = (0..colours.len())
        .find(|column| sun_degrees(*column) < 0.0)
        .unwrap();
    for column in 0..colours.len() - 1 {
        assert!(
            (blue_share[column + 1] - blue_share[column]).abs() <= step,
            "the blue share steps from {} to {} at the Sun's {} degrees",
            blue_share[column],
            blue_share[column + 1],
            sun_degrees(column),
        );
    }
    for column in horizon..colours.len() - 1 {
        assert!(
            blue_share[column + 1] >= blue_share[column] - noise,
            "the blue share falls at the Sun's {} degrees",
            sun_degrees(column),
        );
    }
    for column in (0..colours.len()).filter(|column| sun_degrees(*column) <= -5.0) {
        let (x, colour_temperature_k) = chromaticity_x_and_colour_temperature_k(colours[column]);
        assert!(
            colour_temperature_k >= 12_300.0 && x >= 0.215,
            "{colour_temperature_k} K, x {x} at the Sun's {} degrees",
            sun_degrees(column),
        );
    }
}

/// At sea level direct light on level ground ends at the horizontal, where
/// the beam stands edge-on to the ground.
#[test]
fn direct_light_at_sea_level_ends_at_the_horizontal() {
    let (depression_degrees, _, _, light) = receiver_sweep("beam", 0.0);
    assert!(
        light[0] > 0.0,
        "no light {} degrees up",
        -depression_degrees[0]
    );
    for (depression, light) in depression_degrees.iter().zip(&light) {
        assert!(
            *depression <= 0.0 || *light == 0.0,
            "light {light} remains {depression} degrees down",
        );
    }
}

#[test]
fn full_moon_canopy_scattering_tracks_canopy_coverage() {
    let world = WorldGeometry::default();
    let position_m = Vector::ZERO;
    let world_time_seconds = (0..28 * 24)
        .map(|hour| hour as f64 * 3_600.0)
        .max_by(|left, right| {
            let left = celestial_lighting(world_celestial_conditions(world, *left, position_m));
            let right = celestial_lighting(world_celestial_conditions(world, *right, position_m));
            left.moon_intensity.total_cmp(&right.moon_intensity)
        })
        .unwrap();
    let width = 64;
    let height = 32;
    let coverage = render_diagnostic_image_at(
        world,
        position_m,
        world_time_seconds,
        "weather_sky_fraction",
        width,
        height,
    );
    let scattering = render_diagnostic_image_at(
        world,
        position_m,
        world_time_seconds,
        "lighting_canopy_moon_scattering",
        width,
        height,
    );
    let mut clear_pixels = 0;
    let mut scattering_pixels = 0;
    for (coverage, scattering) in coverage
        .as_chunks::<4>()
        .0
        .iter()
        .zip(scattering.as_chunks::<4>().0.iter())
    {
        let coverage = scalar_debug_amount(coverage);
        let scattering = scalar_debug_amount(scattering);
        // The diagnostic's zero level; one 8-bit level up, partial cover
        // already scatters in proportion to it.
        if coverage <= 0.001 {
            clear_pixels += 1;
            assert!(scattering <= 0.002, "clear canopy scattered {scattering}");
        }
        scattering_pixels += usize::from(scattering > 0.01);
    }
    assert!(clear_pixels > 0);
    assert!(scattering_pixels > 0);
}

#[test]
fn canopy_transfer_preserves_clear_sky_at_zero_thickness_and_transmits_as_a_two_stream_layer() {
    let world = WorldGeometry::default();
    let position_m = Vector::ZERO;
    let world_time_seconds = (0..24 * 60)
        .map(|minute| minute as f64 * 60.0)
        .max_by(|left, right| {
            let left = celestial_lighting(world_celestial_conditions(world, *left, position_m));
            let right = celestial_lighting(world_celestial_conditions(world, *right, position_m));
            left.sun_intensity.total_cmp(&right.sun_intensity)
        })
        .unwrap();
    let clear = render_diagnostic_image_at(
        world,
        position_m,
        world_time_seconds,
        "lighting_canopy_transfer_clear",
        1,
        1,
    );
    let zero = render_diagnostic_image_at(
        world,
        position_m,
        world_time_seconds,
        "lighting_canopy_transfer_zero",
        1,
        1,
    );
    assert_rgb_close(&clear, &zero, 1);

    // Two-stream transmittance 2 / (2 + (1 - g) tau / mu) of a conservatively
    // scattering layer with droplet asymmetry g = 0.85: diffuse sky light
    // crosses it at mu = 1 / 1.66 and the Sun's beam at its own height, so
    // light on level ground falls between the two at every Sun height.
    for sun_degrees in [14.0_f32, 30.0, 53.0, 70.0] {
        let target_z = sun_degrees.to_radians().sin();
        let time_seconds = (0..365 * 24 * 6)
            .map(|step| step as f64 * 600.0)
            .min_by(|left, right| {
                let offset = |time| {
                    let light =
                        celestial_lighting(world_celestial_conditions(world, time, position_m));
                    (light.sun_direction[2] - target_z).abs()
                };
                offset(*left).total_cmp(&offset(*right))
            })
            .unwrap();
        let sun_z = celestial_lighting(world_celestial_conditions(world, time_seconds, position_m))
            .sun_direction[2];
        let clear = render_diagnostic_image_at(
            world,
            position_m,
            time_seconds,
            "lighting_canopy_transfer_clear",
            1,
            1,
        );
        for (diagnostic, optical_depth) in [
            ("lighting_canopy_transfer_thin", 6.0),
            ("lighting_canopy_transfer_thick", 30.0),
        ] {
            let covered =
                render_diagnostic_image_at(world, position_m, time_seconds, diagnostic, 1, 1);
            let transmittance = |mu: f32| 2.0 / (2.0 + 0.15 * optical_depth / mu);
            // 3% absorbs the 8-bit steps of a one-pixel capture, under 1% at these
            // levels, and the colours of sky light and the Sun's beam, whose
            // luminance weights mix the two transmittances slightly off their
            // shares of the light.
            let (beam, sky) = (transmittance(sun_z), transmittance(1.0 / 1.66));
            let (lowest, highest) = (0.97 * beam.min(sky), 1.03 * beam.max(sky));
            let ratio = linear_luminance(&covered) / linear_luminance(&clear);
            assert!(
                (lowest..=highest).contains(&ratio),
                "{diagnostic}: ratio {ratio} outside {lowest}..{highest} at sun z {sun_z}",
            );
        }
    }
}

/// Light colours change hue alone, so moonless clear-sky light on level ground
/// keeps the intensity that exposure follows, from noon through sunset and
/// twilight into night.
#[test]
fn moonless_clear_sky_light_keeps_the_intensity_exposure_follows() {
    let world = WorldGeometry::default();
    let position_m = Vector::ZERO;
    for sun_degrees in [60.0_f32, 20.0, 5.0, 1.0, -4.0, -10.0, -25.0] {
        let target_z = sun_degrees.to_radians().sin();
        let time_seconds = (0..28 * 24 * 12)
            .map(|step| step as f64 * 300.0)
            .filter(|time| {
                let light =
                    celestial_lighting(world_celestial_conditions(world, *time, position_m));
                light.moon_direction[2] < (-20.0_f32).to_radians().sin()
            })
            .min_by(|left, right| {
                let offset = |time| {
                    let light =
                        celestial_lighting(world_celestial_conditions(world, time, position_m));
                    (light.sun_direction[2] - target_z).abs()
                };
                offset(*left).total_cmp(&offset(*right))
            })
            .unwrap();
        let light = celestial_lighting(world_celestial_conditions(world, time_seconds, position_m));
        // The diagnostic shows level-ground light as the settled view exposes
        // it, at half scale.
        let clear = render_diagnostic_image_at(
            world,
            position_m,
            time_seconds,
            "lighting_canopy_transfer_clear",
            1,
            1,
        );
        let ratio = 2.0 * linear_luminance(&clear)
            / (light.ambient_intensity * browser::exposure_target(light.ambient_intensity));
        let tolerance = 0.01 + green_step(&clear);
        assert!(
            (ratio - 1.0).abs() <= tolerance,
            "luminance ratio {ratio} with the Sun at {sun_degrees} degrees; {light:?}",
        );
    }
}

/// The Moon is far too faint to show beside the Sun, so its gate composes
/// under a night sky and the Sun's under a day sky. Both views lie where the
/// authoritative canopy, which the rendered one matches, is partial at their
/// clocks, nearest the equator. One fixed eye sees every picture, since it
/// would brighten a view that fewer lights leave darker.
#[test]
fn scene_light_contribution_gates_compose_independently() {
    let world = WorldGeometry::default();
    let highest = |position_m: Vector, source: usize| {
        (0..28 * 24)
            .map(|hour| hour as f64 * 3_600.0)
            .filter_map(|time| {
                let light = celestial_lighting(world_celestial_conditions(world, time, position_m));
                let (lit, unlit) = if source == 0 {
                    (light.sun_direction[2], light.moon_direction[2])
                } else {
                    (light.moon_direction[2], light.sun_direction[2])
                };
                (source == 0 || (unlit < -0.3 && light.moon_intensity > 0.0)).then_some((time, lit))
            })
            .max_by(|left, right| left.1.total_cmp(&right.1))
            .expect("the source should rise during the lunar month")
            .0
    };
    let partial_canopy = |position_m: Vector, world_time_seconds: f64| {
        let tick = (world_time_seconds * TICKS_PER_SECOND as f64) as u64;
        let cover = procedural_world_environment(world, SEED, tick, position_m)
            .weather
            .upper_cloudiness;
        (0.3..0.7).contains(&cover)
    };
    let mut pixels: Vec<usize> = (0..64 * 64).collect();
    pixels.sort_by_key(|pixel_index| (pixel_index / 64).abs_diff(32));
    let (position_m, clocks) = pixels
        .into_iter()
        .map(|pixel_index| {
            Vector::new(
                (world.width_m() as f32) * (((pixel_index % 64) as f32 + 0.5) / 64.0 - 0.5),
                (world.height_m() as f32) * (0.5 - ((pixel_index / 64) as f32 + 0.5) / 64.0),
            )
        })
        .find_map(|position_m| {
            let clocks = [highest(position_m, 0), highest(position_m, 1)];
            clocks
                .iter()
                .all(|&clock| partial_canopy(position_m, clock))
                .then_some((position_m, clocks))
        })
        .expect("the world should contain mixed canopy conditions");
    for (source, world_time_seconds) in clocks.into_iter().enumerate() {
        scene_light_contribution_gates_compose_at(world, position_m, world_time_seconds, source);
    }
}

fn scene_light_contribution_gates_compose_at(
    world: WorldGeometry,
    position_m: Vector,
    world_time_seconds: f64,
    source: usize,
) {
    let off = render_controlled_image_at(
        world,
        position_m,
        world_time_seconds,
        2_000.0,
        "scene",
        48,
        48,
        &[
            ("--light-contributions", "0,0,0,0"),
            ("--cloud-shadows", "0"),
            ("--fixed-adaptation", ""),
        ],
    );
    assert!(
        off.as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| &pixel[..3])
            .all(|channel| *channel <= 1),
        "all disabled: maximum channel {}",
        off.as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| &pixel[..3])
            .copied()
            .max()
            .unwrap(),
    );

    let mut isolated = Vec::new();
    for contribution in [source, 2, 3] {
        let mut gates = [0; 4];
        gates[contribution] = 1;
        let gate_value = format!("{},{},{},{}", gates[0], gates[1], gates[2], gates[3]);
        let controls = [
            ("--light-contributions", gate_value.as_str()),
            ("--cloud-shadows", "0"),
            ("--fixed-adaptation", ""),
        ];
        let image = render_controlled_image_at(
            world,
            position_m,
            world_time_seconds,
            2_000.0,
            "scene",
            48,
            48,
            &controls,
        );
        let luminance = mean_linear_luminance(&image);
        assert!(
            luminance > 0.000_01,
            "contribution {contribution}: {luminance}"
        );
        isolated.push(image);
    }
    let all = render_controlled_image_at(
        world,
        position_m,
        world_time_seconds,
        2_000.0,
        "scene",
        48,
        48,
        &[
            ("--light-contributions", "1,1,1,1"),
            ("--cloud-shadows", "0"),
            ("--fixed-adaptation", ""),
        ],
    );
    let mean_error = all
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .flat_map(|(pixel_index, pixel)| {
            (0..3).map({
                let isolated = &isolated;
                move |channel| {
                    let expected = isolated
                        .iter()
                        .map(|image| srgb_channel_to_linear(image[4 * pixel_index + channel]))
                        .sum::<f32>();
                    (srgb_channel_to_linear(pixel[channel]) - expected).abs()
                }
            })
        })
        .sum::<f32>()
        / (48.0 * 48.0 * 3.0);
    assert!(mean_error < 0.01, "composition error {mean_error}");
}

#[test]
fn moon_cloud_shadow_grid_estimate_bounds_the_rendered_moon_share() {
    let world = WorldGeometry::default();
    let day_s = 86_400.0;
    // Dry, hazy settled air and moist clean air sit near the two ends of the
    // regional turbidity range.
    let positions = [
        Vector::new(-12_500.0, -14_500.0),
        Vector::new(12_000.0, -16_000.0),
    ];
    let mut samples = positions
        .map(|position_m| {
            let times = (0..(30 * 8))
                .map(|step| 3_094_400.0 - 15.0 * day_s + f64::from(step) * 3.0 * 3_600.0)
                .filter(|&world_time_seconds| {
                    let light = celestial_lighting(world_celestial_conditions(
                        world,
                        world_time_seconds,
                        position_m,
                    ));
                    light.moon_direction[2] > 0.02 && light.sun_direction[2] < 0.25
                })
                .collect::<Vec<_>>();
            (position_m, times)
        })
        .to_vec();
    // Partial and total lunar eclipse with the Moon high.
    samples.push((
        Vector::new(26_850.0, -18_500.0),
        vec![91.0 * day_s - 3_840.0, 91.0 * day_s - 240.0],
    ));
    // The deepest solar eclipse at the datum.
    let solar_eclipse_s = 105.0 * day_s;
    let eclipse_position_m = (0..128)
        .flat_map(|x_index| {
            (0..64).map(move |y_index| {
                Vector::new(
                    (world.width_m() as f32) * (x_index as f32 / 128.0 - 0.5),
                    (world.height_m() as f32) * (y_index as f32 / 64.0 - 0.5),
                )
            })
        })
        .max_by(|left, right| {
            let eclipse = |position_m| {
                celestial_lighting(world_celestial_conditions(
                    world,
                    solar_eclipse_s,
                    position_m,
                ))
                .solar_eclipse_fraction
            };
            eclipse(*left).total_cmp(&eclipse(*right))
        })
        .unwrap();
    samples.push((eclipse_position_m, vec![solar_eclipse_s]));
    let mut worst: Option<(f64, f64, f64, Vector)> = None;
    for (position_m, times) in samples {
        let pixels = render_images_at_times(
            world,
            position_m,
            &times,
            1.0,
            "lighting_receiver_moon_clear_sky_share",
            1,
            1,
            &[],
        );
        for (world_time_seconds, pixel) in times.into_iter().zip(pixels) {
            let rendered = f64::from(if pixel[1] < 255 {
                srgb_channel_to_linear(pixel[1]) / 10.0
            } else {
                srgb_channel_to_linear(pixel[0])
            });
            let estimate = browser::moon_clear_sky_share(
                world,
                world_time_seconds,
                [f64::from(position_m.x), f64::from(position_m.y)],
                [0.5, 0.5],
                0.0,
            );
            let margin = estimate - rendered;
            if worst.is_none_or(|(worst_margin, ..)| margin < worst_margin) {
                worst = Some((margin, rendered, world_time_seconds, position_m));
            }
        }
    }
    let (margin, rendered, world_time_seconds, position_m) = worst.unwrap();
    // One 8-bit level of the encoded share near its larger values.
    assert!(
        margin > -0.006,
        "estimate {} below rendered Moon share {rendered} at {world_time_seconds} s, {position_m:?}",
        rendered + margin,
    );
}

#[test]
fn ambient_uses_rendered_receiver_eclipse_and_direct_partition() {
    let world = WorldGeometry::default();
    let world_time_seconds = 105.0 * 86_400.0;
    let (position_m, datum, surface) = (0..128)
        .flat_map(|x_index| {
            (0..64).map(move |y_index| {
                Vector::new(
                    (world.width_m() as f32) * (x_index as f32 / 128.0 - 0.5),
                    (world.height_m() as f32) * (y_index as f32 / 64.0 - 0.5),
                )
            })
        })
        .filter_map(|position_m| {
            let conditions = world_celestial_conditions(world, world_time_seconds, position_m);
            let datum = celestial_lighting_at_height(world, conditions, 0.0);
            let surface = celestial_lighting_at_height(world, conditions, 600.0);
            (datum.sun_direction[2] > 0.2
                && datum.sun_intensity > 0.05
                && surface.solar_eclipse_fraction > datum.solar_eclipse_fraction + 0.05)
                .then_some((position_m, datum, surface))
        })
        .max_by(|left, right| {
            (left.2.solar_eclipse_fraction - left.1.solar_eclipse_fraction)
                .total_cmp(&(right.2.solar_eclipse_fraction - right.1.solar_eclipse_fraction))
        })
        .expect("the eclipse should differ at an elevated surface receiver");
    let datum_ambient = render_diagnostic_image_with_view_at(
        world,
        position_m,
        world_time_seconds,
        1.0,
        "lighting_receiver_ambient_datum",
        1,
        1,
    );
    let surface_ambient = render_diagnostic_image_with_view_at(
        world,
        position_m,
        world_time_seconds,
        1.0,
        "lighting_receiver_ambient_elevated",
        1,
        1,
    );
    assert!(
        linear_luminance(&surface_ambient) + 0.01 < linear_luminance(&datum_ambient),
        "datum {:?}, surface {:?}; datum light {datum:?}, surface light {surface:?}",
        &datum_ambient[..3],
        &surface_ambient[..3],
    );

    let aerosol = render_diagnostic_image_with_view_at(
        world,
        position_m,
        world_time_seconds,
        1.0,
        "lighting_aerosol_optical_depth",
        1,
        1,
    );
    let aerosol_optical_depth = 0.32 * f64::from(scalar_debug_amount(&aerosol));
    // Each beam's light on level ground is its light on a surface facing it,
    // projected on the horizontal.
    let direct = |direction_z: f32, angular_radius_rad: f64, color: [f32; 3]| {
        let direction_z = f64::from(direction_z);
        game::beam_normal_light(
            aerosol_optical_depth,
            600.0,
            direction_z,
            angular_radius_rad,
            color.map(f64::from),
        ) * direction_z.max(0.0)
    };
    let eclipse = f64::from(surface.solar_eclipse_fraction);
    let expected_share = (1.0
        - ((1.0 - eclipse)
            * direct(
                surface.sun_direction[2],
                0.00465,
                game::SUN_COLOR.map(|channel| channel as f32),
            )
            + f64::from(surface.lunar_light_scale)
                * direct(surface.moon_direction[2], 0.00452, surface.moon_color))
            / f64::from(surface.ambient_intensity))
    .max(0.0) as f32;
    let actual_share = render_diagnostic_image_with_view_at(
        world,
        position_m,
        world_time_seconds,
        1.0,
        "lighting_receiver_ambient_share_elevated",
        1,
        1,
    );
    assert!(
        (scalar_debug_amount(&actual_share) - expected_share).abs() < 0.01,
        "ambient share {} != {expected_share}; datum {datum:?}, surface {surface:?}",
        scalar_debug_amount(&actual_share),
    );
}

#[test]
fn atmospheric_twilight_does_not_shift_with_surface_horizon() {
    let world = WorldGeometry::default();
    let position_m = Vector::ZERO;
    let world_time_seconds = (0..24 * 12)
        .map(|step| step as f64 * 300.0)
        .find(|time| {
            let light = celestial_lighting(world_celestial_conditions(world, *time, position_m));
            (-0.12..-0.08).contains(&light.sun_direction[2])
        })
        .expect("the Sun should pass through twilight each day");
    let datum = render_diagnostic_image_with_view_at(
        world,
        position_m,
        world_time_seconds,
        1.0,
        "lighting_ambient_horizon_datum",
        1,
        1,
    );
    let elevated = render_diagnostic_image_with_view_at(
        world,
        position_m,
        world_time_seconds,
        1.0,
        "lighting_ambient_horizon_elevated",
        1,
        1,
    );
    assert_rgb_close(&datum, &elevated, 1);
}

/// Clear-sky light follows the light's height above the local horizontal, as
/// on Earth, so a raised receiver's lower horizon leaves it unchanged.
#[test]
fn clear_sky_light_follows_the_local_horizontal_at_every_receiver_height() {
    let world = WorldGeometry::default();
    let position_m = Vector::ZERO;
    let world_time_seconds = (0..24 * 60)
        .map(|minute| minute as f64 * 60.0)
        .filter_map(|time| {
            let light = celestial_lighting(world_celestial_conditions(world, time, position_m));
            ((0.06..0.10).contains(&light.sun_direction[2]) && light.solar_eclipse_fraction == 0.0)
                .then_some((time, light.moon_intensity))
        })
        .min_by(|left, right| left.1.total_cmp(&right.1))
        .expect("the Sun should cross the daylight transition each day")
        .0;
    let datum = render_diagnostic_image_with_view_at(
        world,
        position_m,
        world_time_seconds,
        1.0,
        "lighting_ambient_horizon_datum",
        1,
        1,
    );
    let elevated = render_diagnostic_image_with_view_at(
        world,
        position_m,
        world_time_seconds,
        1.0,
        "lighting_ambient_horizon_elevated",
        1,
        1,
    );
    assert!(linear_luminance(&datum) > 0.02, "datum {:?}", &datum[..3]);
    assert_rgb_close(&datum, &elevated, 1);
}

/// Land relief takes each beam by Lambert's law and the sky's light by an
/// isotropic sky's view factor: a slope 30 degrees steep facing a Sun 30
/// degrees high gets sin 60 / sin 30 of level ground's direct light, under a
/// Sun 10 degrees high sin 40 / sin 10, one facing away gets none, and the
/// slope keeps (1 + cos 30) / 2 of the sky's light.
#[test]
fn relief_takes_beams_by_lambert_and_the_sky_by_its_view_factor() {
    let slope = 30.0_f32.to_radians();
    for sun_degrees in [30.0_f32, 10.0] {
        let image = render_diagnostic_image_with_view_at(
            WorldGeometry::default(),
            Vector::ZERO,
            0.0,
            1.0,
            &format!("lighting_relief_30_{sun_degrees}"),
            1,
            1,
        );
        let sun = sun_degrees.to_radians();
        let toward = 4.0 * srgb_channel_to_linear(image[0]);
        let sky = 2.0 * srgb_channel_to_linear(image[2]);
        let lambert = (sun + slope).sin() / sun.sin();
        let view_factor = 0.5 * (1.0 + slope.cos());
        assert!(
            (toward / lambert - 1.0).abs() < 0.03,
            "facing a Sun {sun_degrees} degrees high: {toward} of level light, Lambert {lambert}",
        );
        assert_eq!(
            image[1], 0,
            "facing away from a Sun {sun_degrees} degrees high"
        );
        assert!(
            (sky / view_factor - 1.0).abs() < 0.03,
            "sky light {sky} of level ground's, view factor {view_factor}",
        );
    }
}

/// Twelve places on land, spread evenly over the world.
fn land_places() -> Vec<Vector> {
    let world = WorldGeometry::default();
    let is_land = |position_m| procedural_terrain_elevation_m(world, SEED, position_m) > 4.0;
    let places: Vec<_> = (0..100_000)
        .map(|index| {
            // Multiples of the plastic number's powers fill the plane evenly.
            let along = |step: f64| (0.5 + f64::from(index) * step).fract() - 0.5;
            Vector::new(
                (along(0.754_877_666_2) * world.width_m()).round() as f32,
                (along(0.569_840_291_0) * world.height_m()).round() as f32,
            )
        })
        .filter(|&centre_m| {
            [
                [0.0, 0.0],
                [32.0, 32.0],
                [-32.0, 32.0],
                [32.0, -32.0],
                [-32.0, -32.0],
            ]
            .iter()
            .all(|&[x_m, y_m]| is_land(centre_m + Vector::new(x_m, y_m)))
        })
        .take(12)
        .collect();
    assert_eq!(places.len(), 12, "the world should have land");
    places
}

/// A pixel shows the mean light over the land it covers. Under Suns 10 and 5
/// degrees high by turns, the coarse pixels of the median 16 m patch of land
/// keep the mean relief light of their blocks of fine pixels: they vary at most
/// 1.5 times as much as those block means, and differ from them, on average and
/// per pixel, by small shares of the fine pixels' spread of light.
#[test]
fn coarse_pixels_take_the_mean_relief_light_of_the_land_they_cover() {
    let world = WorldGeometry::default();
    let view_height_m = 64.0;
    // Pixels across the view, coarse pixels across a patch, and fine pixels
    // across a coarse one.
    let (fine, coarse, patch, block) = (1_024_usize, 32_usize, 8_usize, 32_usize);
    let mean = |values: &[f32]| values.iter().sum::<f32>() / values.len() as f32;
    let variance = |values: &[f32]| {
        let centre = mean(values);
        values
            .iter()
            .map(|value| (value - centre).powi(2))
            .sum::<f32>()
            / values.len() as f32
    };
    let (mut variance_ratios, mut mean_changes, mut errors) = (vec![], vec![], vec![]);
    for (position_m, sun_degrees) in land_places().into_iter().zip([10, 5].into_iter().cycle()) {
        let render = |size: usize| {
            render_diagnostic_image_with_view_at(
                world,
                position_m,
                0.0,
                view_height_m,
                &format!("lighting_land_relief_{sun_degrees}"),
                size as u32,
                size as u32,
            )
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| (pixel[1] == 255).then(|| 8.0 * srgb_channel_to_linear(pixel[0])))
            .collect::<Vec<Option<f32>>>()
        };
        let fine_light = render(fine);
        let coarse_light = render(coarse);
        // The light of a square of `size` pixels, if all of it is land.
        let square = |light: &[Option<f32>], width: usize, row: usize, column, size| {
            (row..row + size)
                .flat_map(|row| &light[row * width + column..][..size])
                .copied()
                .collect::<Option<Vec<f32>>>()
        };
        for index in 0..(coarse / patch).pow(2) {
            let row = index / (coarse / patch) * patch;
            let column = index % (coarse / patch) * patch;
            let (Some(fine_light), Some(coarse_light)) = (
                square(
                    &fine_light,
                    fine,
                    row * block,
                    column * block,
                    patch * block,
                ),
                square(&coarse_light, coarse, row, column, patch),
            ) else {
                continue;
            };
            let mut block_means = vec![0.0; patch * patch];
            for (pixel, light) in fine_light.iter().enumerate() {
                let (row, column) = (pixel / (patch * block), pixel % (patch * block));
                block_means[row / block * patch + column / block] += light / (block * block) as f32;
            }
            let fine_spread = variance(&fine_light).sqrt();
            // A patch in full shade has no contrast to keep.
            if fine_spread == 0.0 {
                continue;
            }
            let error = coarse_light
                .iter()
                .zip(&block_means)
                .map(|(coarse, fine)| (coarse - fine).abs())
                .sum::<f32>()
                / (patch * patch) as f32;
            variance_ratios.push(variance(&coarse_light) / variance(&block_means));
            mean_changes.push((mean(&coarse_light) - mean(&block_means)).abs() / fine_spread);
            errors.push(error / fine_spread);
        }
    }
    // The bounds leave room for the footprint average's compromises: one
    // sample per pixel, normal sub-pixel slopes over bimodal ridged relief,
    // and masks that vary within the pixel. They make single patches err
    // by several times the median, either way. The variance bound is mostly
    // the second's: sunlit ridged relief keeps sub-pixel slope spread that
    // the footprint's normal slope distribution only approximates. The
    // mean and error bounds scale with the fine pixels' spread of light,
    // the contrast the coarse pixels average, so they do not change with
    // how much of the patch the Sun lights.
    assert!(errors.len() >= 96, "{} patches of land", errors.len());
    for (what, mut shares, bound) in [
        (
            "coarse variance over the block means'",
            variance_ratios,
            1.5,
        ),
        ("change of the mean over the fine spread", mean_changes, 0.1),
        ("coarse pixels' error over the fine spread", errors, 0.25),
    ] {
        shares.sort_by(f32::total_cmp);
        let median = shares[shares.len() / 2];
        assert!(median <= bound, "{what}: {median}, at most {bound}");
    }
}

#[test]
fn landform_sun_grade_is_independent_of_moon_visibility() {
    let world = WorldGeometry::default();
    let position_m = Vector::ZERO;
    let world_time_seconds = (0..28 * 24)
        .map(|hour| hour as f64 * 3_600.0)
        .filter_map(|time| {
            let light = celestial_lighting(world_celestial_conditions(world, time, position_m));
            let moon = light.moon_intensity / game::FULL_MOON_SUNLIGHT_RATIO;
            (light.sun_intensity > 0.1 && moon > 0.04)
                .then_some((time, light.sun_intensity.min(moon)))
        })
        .max_by(|left, right| left.1.total_cmp(&right.1))
        .expect("Sun and Moon should share the sky during the lunar month")
        .0;
    let coupling = render_diagnostic_image_with_view_at(
        world,
        position_m,
        world_time_seconds,
        1.0,
        "lighting_landform_sun_grade_moon_coupling",
        1,
        1,
    );
    assert!(
        scalar_debug_amount(&coupling) < 0.002,
        "Moon changed the Sun terrain grade by {}",
        scalar_debug_amount(&coupling),
    );
}

#[test]
fn landform_shadows_use_source_specific_apparent_radii() {
    let world = WorldGeometry::default();
    let position_m = representative_shore(world);
    let image = render_diagnostic_image_with_view_at(
        world,
        position_m,
        0.0,
        2_000.0,
        "lighting_landform_shadow_disc_radii",
        256,
        256,
    );

    let baseline = scalar_debug_pixel(0.0);
    let maximum = image
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| pixel[0])
        .max()
        .unwrap();
    assert!(
        maximum > baseline[0].saturating_add(1),
        "Sun and Moon landform penumbrae were identical: {maximum} <= {}",
        baseline[0],
    );
}

/// Under a light down to a raised receiver's horizon, a landform blocking the
/// whole disc is as dark as the densest cloud, on worlds of different sizes.
#[test]
fn shadow_types_share_their_darkness_down_to_the_receivers_horizon() {
    for world in [
        WorldGeometry::default(),
        WorldGeometry::new(128_000.0, 128_000.0).unwrap(),
    ] {
        let transmittance = |light_height: f32, cloud_depth: f32| {
            let pixel = render_diagnostic_image_at(
                world,
                Vector::ZERO,
                0.0,
                &format!("lighting_shadow_darkness_{light_height}_{cloud_depth}"),
                1,
                1,
            );
            [0, 1].map(|channel| srgb_channel_to_linear(pixel[channel]))
        };
        let opaque_cloud_depth = 1_000.0;
        for light_height in [0.002, 0.01, 0.02, 0.035, 0.045, 0.1, 0.3, 0.8] {
            let [landform, cloud] = transmittance(light_height, opaque_cloud_depth);
            assert!(
                landform < 0.01 && cloud < 0.01,
                "{world:?}: blocked light at light height {light_height} above the horizon: \
                 landform {landform}, cloud {cloud}",
            );
        }
    }
}

/// The first time on `day` after local noon when the sea-level Sun at
/// `position_m` sinks below `sun_z`.
fn evening_time_at_sun_z(world: WorldGeometry, position_m: Vector, day: u32, sun_z: f32) -> f64 {
    let sun_z_at = |world_time_seconds: f64| {
        celestial_lighting(world_celestial_conditions(
            world,
            world_time_seconds,
            position_m,
        ))
        .sun_direction[2]
    };
    let start_seconds = f64::from(day) * 86_400.0;
    let noon_seconds = (0..=1_440)
        .map(|minute| start_seconds + f64::from(minute) * 60.0)
        .max_by(|left, right| sun_z_at(*left).total_cmp(&sun_z_at(*right)))
        .unwrap();
    (0..=1_440)
        .map(|step| noon_seconds + f64::from(step) * 30.0)
        .find(|&world_time_seconds| sun_z_at(world_time_seconds) < sun_z)
        .expect("the Sun should set after noon")
}

/// Per-pixel share of direct sunlight that landform shadows remove, over pixels
/// the Sun lights, at full shadow strength; with a reach, from the legacy look's
/// fixed march of that length. Without relief the Sun lights level ground;
/// with it, below a raised receiver's horizontal, only slopes tilted toward it.
fn landform_occlusion(
    world: WorldGeometry,
    seed: u64,
    position_m: Vector,
    world_time_seconds: f64,
    view_height_m: f32,
    legacy_reach_m: Option<u32>,
    relief: bool,
) -> Vec<Option<f32>> {
    let (width, height) = (160, 90);
    // The landform shadow switch changes the light the eye adapts to, so
    // exposure is held to compare the light alone.
    let sun_only = [
        ("--cloud-shadows", "0"),
        ("--light-contributions", "1,0,0,0"),
        ("--fixed-adaptation", ""),
    ];
    let seed = seed.to_string();
    let render = |landform: &str| {
        let mut all = sun_only.to_vec();
        all.push(("--seed", &seed));
        if legacy_reach_m.is_some() {
            all.push(("--legacy-shadow-look", ""));
        }
        all.push(("--landform-lighting", landform));
        render_controlled_image_at(
            world,
            position_m,
            world_time_seconds,
            view_height_m,
            "scene",
            width,
            height,
            &all,
        )
    };
    let reach = legacy_reach_m.unwrap_or(320);
    // The legacy look holds landform shadows to 70% of their strength.
    let strength = if legacy_reach_m.is_some() { 0.7 } else { 1.0 };
    let relief = u32::from(relief);
    let unshadowed = render(&format!("{relief},0,{reach},0"));
    let shadowed = render(&format!("{relief},1,{reach},0"));
    unshadowed
        .as_chunks::<4>()
        .0
        .iter()
        .zip(shadowed.as_chunks::<4>().0)
        .map(|(off, on)| {
            let off = linear_luminance(off);
            (off > 2.0e-4).then(|| (off - linear_luminance(on)) / off / strength)
        })
        .collect()
}

#[test]
fn low_sun_landform_shadows_keep_near_blockers_of_a_dense_march() {
    let world = WorldGeometry::default();
    let position_m = Vector::new(-8_700.0, 1_800.0);
    let view_height_m = 300.0;
    let world_time_seconds =
        evening_time_at_sun_z(world, position_m, 3, 8.0_f32.to_radians().sin());
    let occlusion = |legacy_reach_m| {
        landform_occlusion(
            world,
            SEED,
            position_m,
            world_time_seconds,
            view_height_m,
            legacy_reach_m,
            false,
        )
    };
    let shipped = occlusion(None);
    // Fixed marches of many lengths, each with taps from a sixteenth of its
    // reach to the whole, together sample every distance up to 320 m, the near
    // field a longer march must not lose.
    let mut reference = vec![None::<f32>; shipped.len()];
    let mut high_light_march = Vec::new();
    for reach_m in [20, 40, 80, 160, 320] {
        let march = occlusion(Some(reach_m));
        for (union, sample) in reference.iter_mut().zip(&march) {
            *union = sample.map(|sample| union.map_or(sample, |union| union.max(sample)));
        }
        if reach_m == 320 {
            high_light_march = march;
        }
    }
    let missing_share = |march: &[Option<f32>]| {
        let shadowed: Vec<_> = reference
            .iter()
            .zip(march)
            .filter_map(|(reference, march)| Some((reference.filter(|&r| r > 0.3)?, (*march)?)))
            .collect();
        assert!(
            shadowed.len() > 1_000,
            "the reference shadows only {} pixels",
            shadowed.len()
        );
        let missing = shadowed.iter().filter(|(_, march)| *march < 0.15).count();
        missing as f32 / shadowed.len() as f32
    };
    // The longer march keeps the near blockers that the tuned march finds.
    let shipped_missing = missing_share(&shipped);
    let high_light_missing = missing_share(&high_light_march);
    assert!(
        shipped_missing < high_light_missing + 0.01,
        "the march leaves {shipped_missing} of reference-shadowed pixels lit, \
         the tuned 320 m march {high_light_missing}",
    );
}

#[test]
fn low_light_landform_shadows_keep_every_blocker_within_their_reach() {
    let world = WorldGeometry::default();
    let position_m = Vector::new(-9_000.0, 2_017.0);
    let view_height_m = 600.0;
    // Across this view the march reaches over 1 km.
    let world_time_seconds =
        evening_time_at_sun_z(world, position_m, 3, 15.0_f32.to_radians().sin());
    let shipped = landform_occlusion(
        world,
        SEED,
        position_m,
        world_time_seconds,
        view_height_m,
        None,
        false,
    );
    // Fixed marches from the high-light reach to 960 m together sample from
    // 20 m to 960 m, all within the shipped march.
    let mut reference = vec![None::<f32>; shipped.len()];
    for reach_m in [320, 480, 640, 800, 960] {
        let march = landform_occlusion(
            world,
            SEED,
            position_m,
            world_time_seconds,
            view_height_m,
            Some(reach_m),
            false,
        );
        for (union, sample) in reference.iter_mut().zip(&march) {
            *union = sample.map(|sample| union.map_or(sample, |union| union.max(sample)));
        }
    }
    let shadowed: Vec<_> = reference
        .iter()
        .zip(&shipped)
        .filter_map(|(reference, shipped)| Some((reference.filter(|&r| r > 0.5)?, (*shipped)?)))
        .collect();
    assert!(
        shadowed.len() > 1_000,
        "the reference shadows only {} pixels",
        shadowed.len()
    );
    let missing = shadowed
        .iter()
        .filter(|(_, shipped)| *shipped < 0.25)
        .count();
    assert!(
        missing * 50 < shadowed.len(),
        "{missing} of {} reference-shadowed pixels are lit",
        shadowed.len(),
    );
}

#[test]
fn landform_shadows_stay_on_the_ground_while_the_camera_pans() {
    let world = WorldGeometry::default();
    let start_m = Vector::new(-8_700.0, 1_800.0);
    let view_height_m = 300.0;
    let world_time_seconds = evening_time_at_sun_z(world, start_m, 3, 20.0_f32.to_radians().sin());
    // `landform_occlusion` renders 160 × 90 pixels, so a 100 m pan east moves
    // the ground exactly 30 columns left.
    let (width, height, shift) = (160, 90, 30);
    let pan_change = |legacy_reach_m| {
        let [before, after] = [start_m, start_m + Vector::new(100.0, 0.0)].map(|camera_m| {
            landform_occlusion(
                world,
                SEED,
                camera_m,
                world_time_seconds,
                view_height_m,
                legacy_reach_m,
                false,
            )
        });
        let mut largest = 0.0_f32;
        for row in 0..height {
            for column in shift..width {
                if let (Some(before), Some(after)) = (
                    before[row * width + column],
                    after[row * width + column - shift],
                ) {
                    largest = largest.max((before - after).abs());
                }
            }
        }
        largest
    };
    let shipped = pan_change(None);
    let legacy = pan_change(Some(320));
    assert!(
        shipped <= legacy + 0.02,
        "panning changed landform occlusion by {shipped}, the fixed march by {legacy}",
    );
}

/// Raised land that still sees the Sun after sea-level sunset keeps its
/// landform shadows there. Each of several worlds contributes the view around
/// its highest hill, with the Sun a quarter of a degree below that hill's
/// horizontal, and the shadows are judged over all their sunlit pixels past
/// sea-level sunset.
#[test]
fn landform_shadows_stay_on_lit_hilltops_after_sea_level_sunset() {
    let world = WorldGeometry::default();
    let view_height_m = 1_000.0;
    // landform_occlusion's image size.
    let (width, height) = (160, 90);
    let (mut lit, mut shadowed) = (0, 0);
    for seed in SEED..SEED + 8 {
        let position_m = (0..64)
            .flat_map(|y_index| {
                (0..64).map(move |x_index| {
                    Vector::new(
                        (world.width_m() as f32) * (x_index as f32 / 64.0 - 0.5),
                        (world.height_m() as f32) * (y_index as f32 / 128.0 - 0.25),
                    )
                })
            })
            .max_by(|left, right| {
                procedural_terrain_elevation_m(world, seed, *left)
                    .total_cmp(&procedural_terrain_elevation_m(world, seed, *right))
            })
            .unwrap();
        let world_time_seconds =
            evening_time_at_sun_z(world, position_m, 3, (-0.25_f32).to_radians().sin());
        let occlusion = landform_occlusion(
            world,
            seed,
            position_m,
            world_time_seconds,
            view_height_m,
            None,
            true,
        );
        for (index, share) in occlusion.iter().enumerate() {
            let (column, row) = ((index % width) as f32, (index / width) as f32);
            let pixel_m = position_m
                + Vector::new(
                    ((column + 0.5) / width as f32 - 0.5) * view_height_m * width as f32
                        / height as f32,
                    (0.5 - (row + 0.5) / height as f32) * view_height_m,
                );
            let sun_z = celestial_lighting(world_celestial_conditions(
                world,
                world_time_seconds,
                pixel_m,
            ))
            .sun_direction[2];
            if let Some(share) = share.filter(|_| sun_z < 0.0) {
                lit += 1;
                shadowed += usize::from(share > 0.3);
            }
        }
    }
    assert!(lit > 100, "only {lit} pixels are sunlit");
    assert!(
        shadowed * 50 > lit,
        "{shadowed} of {lit} sunlit hilltop pixels are landform-shadowed",
    );
}

#[test]
fn landform_shadows_are_continuous_across_the_local_tangent() {
    let world = WorldGeometry::default();
    let position_m = representative_shore(world);
    let image = render_diagnostic_image_with_view_at(
        world,
        position_m,
        0.0,
        2_000.0,
        "lighting_landform_shadow_tangent_continuity",
        256,
        256,
    );

    let maximum = image
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| scalar_debug_amount(pixel))
        .fold(0.0, f32::max);
    assert!(maximum < 0.02, "shadow discontinuity was {maximum}");
}

#[test]
fn landform_penumbra_is_centered_on_half_occlusion() {
    let image = render_diagnostic_image_with_view_at(
        WorldGeometry::default(),
        Vector::ZERO,
        0.0,
        1.0,
        "lighting_landform_shadow_penumbra_center",
        1,
        1,
    );
    let amount = scalar_debug_amount(&image);
    assert!(
        (amount - 0.5).abs() < 0.02,
        "penumbra centre occlusion was {amount}",
    );
}

#[test]
fn partially_visible_disc_uses_a_ray_above_the_horizon() {
    let image = render_diagnostic_image_with_view_at(
        WorldGeometry::default(),
        Vector::ZERO,
        0.0,
        1.0,
        "lighting_landform_shadow_partial_disc_ray",
        1,
        1,
    );
    assert!(
        scalar_debug_amount(&image) > 0.98,
        "partial-disc shadow ray entered the planet",
    );
}

#[test]
fn below_datum_water_elevation_changes_cloud_projection() {
    let image = render_diagnostic_image_with_view_at(
        WorldGeometry::default(),
        Vector::ZERO,
        0.0,
        1.0,
        "lighting_below_datum_cloud_projection",
        1,
        1,
    );
    assert!(scalar_debug_amount(&image) > 0.98);
}

#[test]
fn landform_cast_shadows_reach_open_water() {
    let world = WorldGeometry::default();
    let position_m = representative_shore(world);
    let width = 192;
    let height = 192;
    let elevation = render_diagnostic_image_with_view_at(
        world,
        position_m,
        0.0,
        2_000.0,
        "terrain_elevation",
        width,
        height,
    );
    let mut shadowed_water_pixels = 0;
    let mut low_sun_times = [None, None];
    for quarter_hour in 0..192 {
        let world_time_seconds = quarter_hour as f64 * 900.0;
        let light = celestial_lighting(world_celestial_conditions(
            world,
            world_time_seconds,
            position_m,
        ));
        // Above the light heights where shadows fade out near the horizon.
        if light.sun_intensity < 0.7 && light.sun_direction[2] > 0.06 {
            let direction_index = usize::from(light.sun_direction[0] >= 0.0);
            if low_sun_times[direction_index]
                .is_none_or(|(_, intensity)| light.sun_intensity < intensity)
            {
                low_sun_times[direction_index] = Some((world_time_seconds, light.sun_intensity));
            }
        }
    }
    assert!(low_sun_times.iter().all(Option::is_some));
    for (world_time_seconds, _) in low_sun_times.into_iter().flatten() {
        let controls = [
            ("--cloud-shadows", "0"),
            ("--light-contributions", "1,0,0,0"),
        ];
        let unshadowed = render_controlled_image_at(
            world,
            position_m,
            world_time_seconds,
            2_000.0,
            "scene",
            width,
            height,
            &[
                controls[0],
                controls[1],
                ("--landform-lighting", "0,0,320,0"),
            ],
        );
        let shadowed = render_controlled_image_at(
            world,
            position_m,
            world_time_seconds,
            2_000.0,
            "scene",
            width,
            height,
            &[
                controls[0],
                controls[1],
                ("--landform-lighting", "0,1,320,0"),
            ],
        );
        for ((elevation, unshadowed), shadowed) in elevation
            .as_chunks::<4>()
            .0
            .iter()
            .zip(unshadowed.as_chunks::<4>().0.iter())
            .zip(shadowed.as_chunks::<4>().0.iter())
        {
            if elevation[2] > elevation[0].saturating_add(2) {
                shadowed_water_pixels +=
                    usize::from((0..3).any(|channel| unshadowed[channel] > shadowed[channel]));
            }
        }
    }
    assert!(
        shadowed_water_pixels > 0,
        "landform shadows did not darken any open-water pixels",
    );
}

#[test]
fn cloud_projection_stays_continuous_across_mirrored_latitude_boundaries() {
    let world = WorldGeometry::default();
    let projected_offset = |y_m| {
        let pixel = render_diagnostic_image_with_view_at(
            world,
            Vector::new(0.0, y_m),
            0.0,
            1.0,
            "lighting_cloud_projection",
            1,
            1,
        );
        [
            srgb_channel_to_linear(pixel[0]) - 0.5,
            srgb_channel_to_linear(pixel[1]) - 0.5,
        ]
    };
    let before_pole = projected_offset(0.499 * (world.height_m() as f32));
    let after_pole = projected_offset(0.501 * (world.height_m() as f32));

    assert!(
        (before_pole[0] - after_pole[0]).abs() < 0.01
            && (before_pole[1] - after_pole[1]).abs() < 0.01,
        "projected offset jumped at the pole: {before_pole:?}, {after_pole:?}",
    );
}

#[test]
fn cloud_projection_stays_continuous_within_a_latitude_band() {
    let world = WorldGeometry::default();
    let projected_offset = |y_m| {
        let pixel = render_diagnostic_image_with_view_at(
            world,
            Vector::new(0.0, y_m),
            0.0,
            1.0,
            "lighting_cloud_projection",
            1,
            1,
        );
        [
            srgb_channel_to_linear(pixel[0]) - 0.5,
            srgb_channel_to_linear(pixel[1]) - 0.5,
        ]
    };
    let before_branch = projected_offset(20_830.0);
    let after_branch = projected_offset(20_850.0);

    assert!(
        (before_branch[0] - after_branch[0]).abs() < 0.01
            && (before_branch[1] - after_branch[1]).abs() < 0.01,
        "projected offset jumped within one latitude band: {before_branch:?}, {after_branch:?}",
    );
}

#[test]
fn cloud_projection_has_the_same_world_scale_in_each_direction() {
    let world = WorldGeometry::default();
    let difference = render_diagnostic_image_with_view_at(
        world,
        Vector::ZERO,
        0.0,
        1.0,
        "lighting_cloud_projection_isotropy",
        1,
        1,
    );

    assert!(
        scalar_debug_amount(&difference) < 0.01,
        "east/west and north/south projection scales differ: {:?}",
        &difference[..3],
    );
}

#[test]
fn cloud_shadow_diagnostics_use_receiver_local_light() {
    let world = WorldGeometry::default();
    let world_time_seconds = 105.0 * 86_400.0;
    let position_m = (0..128)
        .flat_map(|x_index| {
            (0..64).map(move |y_index| {
                Vector::new(
                    (world.width_m() as f32) * (x_index as f32 / 128.0 - 0.5),
                    (world.height_m() as f32) * (y_index as f32 / 64.0 - 0.5),
                )
            })
        })
        .filter_map(|position_m| {
            let conditions = world_celestial_conditions(world, world_time_seconds, position_m);
            let datum = celestial_lighting_at_height(world, conditions, 0.0);
            let elevated = celestial_lighting_at_height(world, conditions, 600.0);
            let difference = (elevated.solar_eclipse_fraction - datum.solar_eclipse_fraction).abs();
            (datum.sun_direction[2] > 0.2 && datum.sun_intensity > 0.05 && difference > 0.05)
                .then_some((position_m, difference))
        })
        .max_by(|left, right| left.1.total_cmp(&right.1))
        .expect("the eclipse should differ at an elevated surface receiver")
        .0;
    let difference = render_diagnostic_image_with_view_at(
        world,
        position_m,
        world_time_seconds,
        1.0,
        "lighting_cloud_shadow_receiver",
        1,
        1,
    );

    assert!(
        scalar_debug_amount(&difference) < 0.01,
        "shadow diagnostic used different projection and weighting receivers: {:?}",
        &difference[..3],
    );
}

#[test]
fn world_light_direction_stays_continuous_across_the_pole() {
    let world = WorldGeometry::default();
    let sample = |y_m| {
        let pixel = render_diagnostic_image_with_view_at(
            world,
            Vector::new(0.0, y_m),
            0.0,
            1.0,
            "lighting_world_direction",
            1,
            1,
        );
        [
            srgb_channel_to_linear(pixel[0]),
            srgb_channel_to_linear(pixel[1]),
            srgb_channel_to_linear(pixel[2]),
        ]
    };
    let before_pole = sample(0.499 * (world.height_m() as f32));
    let after_pole = sample(0.501 * (world.height_m() as f32));

    for channel in 0..3 {
        assert!(
            (before_pole[channel] - after_pole[channel]).abs() < 0.01,
            "world light direction jumped at the pole: {before_pole:?}, {after_pole:?}",
        );
    }
}

#[test]
fn rendered_lighting_uses_the_connected_hemisphere_after_a_pole() {
    let world = WorldGeometry::default();
    let world_time_seconds = (0.25 - 0.0021) * 365.0 * 86_400.0;
    let ascending_y_m = 0.25 * (world.height_m() as f32);
    let descending_y_m = 0.75 * (world.height_m() as f32);
    let longitude_m = (0..360)
        .map(|index| (world.width_m() as f32) * (index as f32 / 360.0 - 0.5))
        .max_by(|left, right| {
            let sun_z = |longitude_m| {
                celestial_lighting(world_celestial_conditions(
                    world,
                    world_time_seconds,
                    Vector::new(longitude_m, ascending_y_m),
                ))
                .sun_direction[2]
            };
            sun_z(*left).total_cmp(&sun_z(*right))
        })
        .unwrap();
    let sample_z = |y_m| {
        let pixel = render_diagnostic_image_with_view_at(
            world,
            Vector::new(longitude_m, y_m),
            world_time_seconds,
            1.0,
            "lighting_world_direction",
            1,
            1,
        );
        2.0 * srgb_channel_to_linear(pixel[2]) - 1.0
    };

    assert!(sample_z(ascending_y_m) > 0.6);
    assert!(sample_z(descending_y_m) < -0.6);
}

#[test]
fn receiver_height_moon_geometry_matches_authoritative_rust() {
    let world = WorldGeometry::default();
    let world_time_seconds = 105.0 * 86_400.0;
    let position_m = Vector::new(9_599.998, -23_822.223);
    let conditions = world_celestial_conditions(world, world_time_seconds, position_m);
    let mut expected_directions = Vec::new();
    let mut expected_eclipses = Vec::new();
    for (diagnostic, height_m) in [
        ("lighting_receiver_moon_datum", 0.0),
        ("lighting_receiver_moon_low_cloud", 900.0),
        ("lighting_receiver_moon_canopy", 3_600.0),
    ] {
        let expected = celestial_lighting_at_height(world, conditions, height_m);
        let actual = render_diagnostic_image_with_view_at(
            world,
            position_m,
            world_time_seconds,
            1.0,
            diagnostic,
            1,
            1,
        );
        for channel in 0..3 {
            let expected_channel =
                linear_channel_byte(0.5 + 0.5 * expected.moon_direction[channel]);
            assert!(
                actual[channel].abs_diff(expected_channel) <= 3,
                "{diagnostic} direction: {actual:?} != {:?}",
                expected.moon_direction,
            );
        }
        let expected_eclipse = (255.0 * expected.solar_eclipse_fraction).round() as u8;
        assert!(
            actual[3].abs_diff(expected_eclipse) <= 2,
            "{diagnostic} eclipse: {} != {}",
            actual[3],
            expected.solar_eclipse_fraction,
        );
        expected_directions.push(expected.moon_direction);
        expected_eclipses.push(expected.solar_eclipse_fraction);
    }
    assert!(
        expected_directions[0]
            .iter()
            .zip(expected_directions[2])
            .any(|(datum, canopy)| (datum - canopy).abs() > 0.001),
    );
    assert!((expected_eclipses[0] - expected_eclipses[2]).abs() > 0.01);
}

#[test]
fn diffuse_moon_horizon_matches_authoritative_rust() {
    let world = WorldGeometry::default();
    let position_m = Vector::new(0.0, 0.42 * (world.height_m() as f32));
    let world_time_seconds = (0..28 * 24 * 4)
        .map(|quarter_hour| quarter_hour as f64 * 900.0)
        .filter_map(|time| {
            let lighting = celestial_lighting(world_celestial_conditions(world, time, position_m));
            (lighting.moon_ambient_intensity > 0.04 * game::FULL_MOON_SUNLIGHT_RATIO)
                .then_some((time, lighting.moon_direction[2].abs()))
        })
        .min_by(|left, right| left.1.total_cmp(&right.1))
        .expect("the lunar month should contain diffuse Moon twilight")
        .0;
    let conditions = world_celestial_conditions(world, world_time_seconds, position_m);
    for (diagnostic, height_m) in [
        ("lighting_receiver_moon_ambient_datum", 0.0),
        ("lighting_receiver_moon_ambient_low_cloud", 900.0),
        ("lighting_receiver_moon_ambient_canopy", 3_600.0),
    ] {
        let expected = celestial_lighting_at_height(world, conditions, height_m);
        let actual = render_diagnostic_image_with_view_at(
            world,
            position_m,
            world_time_seconds,
            1.0,
            diagnostic,
            1,
            1,
        );
        let expected =
            scalar_debug_pixel(expected.moon_ambient_intensity / game::FULL_MOON_SUNLIGHT_RATIO);
        assert_rgb_close(&actual, &expected, 3);
    }
}

/// Times when a source at the view centre has just become or is just about to
/// stop casting shadows: the Sun or Moon at the horizon of the surface, of
/// raised receivers, or of the cloud shadow plane. Footprints reach farthest
/// there.
fn grazing_light_times(world: WorldGeometry, position_m: Vector) -> Vec<f64> {
    let step_seconds = 60.0;
    let lit = |world_time_seconds: f64| {
        let conditions = world_celestial_conditions(world, world_time_seconds, position_m);
        let surface = celestial_lighting_at_height(world, conditions, 0.0);
        let plane = celestial_lighting_at_height(world, conditions, 900.0);
        // Raised receivers keep shadows while the light is below the
        // sea-level horizon.
        [
            surface.sun_direction[2] > 0.0,
            surface.moon_direction[2] > 0.0,
            surface.sun_direction[2] > -0.15,
            surface.sun_direction[2] > -0.3,
            surface.moon_direction[2] > -0.15,
            surface.moon_direction[2] > -0.3,
            plane.sun_intensity > 0.0,
            plane.moon_intensity > 0.0,
        ]
    };
    let start_seconds = 9_072_240.0;
    let mut times = Vec::new();
    let mut previous = lit(start_seconds);
    for step in 1..=(2 * 86_400 / 60) {
        let world_time_seconds = start_seconds + f64::from(step) * step_seconds;
        let current = lit(world_time_seconds);
        for (now, before) in current.into_iter().zip(previous) {
            if now != before {
                times.push(if now {
                    world_time_seconds
                } else {
                    world_time_seconds - step_seconds
                });
            }
        }
        previous = current;
    }
    times
}

fn clamped_lookup_pixels(image: &[u8]) -> usize {
    image
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[..3] == [255, 0, 255])
        .count()
}

#[test]
fn occluder_field_lookups_stay_inside_their_grids() {
    let world = WorldGeometry::default();
    let views = [
        (Vector::new(2_400.0, 2_000.0), 1_500.0),
        (Vector::new(-3_700.0, -13_400.0), 2_400.0),
        (Vector::new(-4_000.0, 0.0), 20_000.0),
        (
            Vector::new(0.5 * (world.width_m() as f32) - 200.0, 0.0),
            4_000.0,
        ),
        (Vector::new(0.0, 0.46 * (world.height_m() as f32)), 2_400.0),
        (Vector::new(800.0, 0.0), 300.0),
    ];
    for (position_m, view_height_m) in views {
        let times = grazing_light_times(world, position_m);
        assert!(times.len() >= 4, "{position_m:?}: {times:?}");
        let images = render_images_at_times(
            world,
            position_m,
            &times,
            view_height_m,
            "scene_occluder_coverage",
            96,
            54,
            &[],
        );
        for (world_time_seconds, image) in times.into_iter().zip(images) {
            assert_eq!(
                clamped_lookup_pixels(&image),
                0,
                "{position_m:?} with a {view_height_m} m view at {world_time_seconds} s",
            );
        }
    }
}

#[test]
fn coverage_view_marks_lookups_outside_their_grids() {
    let world = WorldGeometry::default();
    let position_m = Vector::new(800.0, 0.0);
    let night_seconds = (0..96)
        .map(|quarter_hour| f64::from(quarter_hour) * 900.0)
        .find(|&world_time_seconds| {
            let conditions = world_celestial_conditions(world, world_time_seconds, position_m);
            celestial_lighting_at_height(world, conditions, 900.0).sun_direction[2] < -0.6
        })
        .expect("the view centre should have a deep night");
    // Forced branches take Sun shadow taps at night, outside the minimal
    // grid an unlit source gets.
    let image = render_diagnostic_image_with_view_at(
        world,
        position_m,
        night_seconds,
        300.0,
        "scene_occluder_coverage_all_branches",
        96,
        54,
    );

    assert!(clamped_lookup_pixels(&image) > 96 * 54 / 2);
}

#[test]
fn coverage_view_marks_landform_horizon_marches_outside_the_landform_grid() {
    let world = WorldGeometry::default();
    let position_m = Vector::new(800.0, 0.0);
    let world_time_seconds = (0..28 * 96)
        .map(|quarter_hour| f64::from(quarter_hour) * 900.0)
        .find(|&world_time_seconds| {
            let conditions = world_celestial_conditions(world, world_time_seconds, position_m);
            let light = celestial_lighting_at_height(world, conditions, 0.0);
            light.sun_direction[2] > 0.85 && light.moon_direction[2] > 0.85
        })
        .expect("Sun and Moon should both stand high during the lunar month");
    // Under two high lights every grid but the landform's holds the forced
    // taps, while forced horizons march the reach at the highest receiver's
    // horizon.
    let image = render_diagnostic_image_with_view_at(
        world,
        position_m,
        world_time_seconds,
        300.0,
        "scene_occluder_coverage_all_branches",
        96,
        54,
    );

    assert!(clamped_lookup_pixels(&image) > 96 * 54 / 2);
}

#[test]
fn grid_scene_matches_direct_scene_across_longitude_seam() {
    let world = WorldGeometry::default();
    let position_m = Vector::new(0.5 * (world.width_m() as f32) - 200.0, 0.0);
    let seam_column = ((0.5 * (world.width_m() as f32) - position_m.x) / (4_000.0 * 256.0 / 128.0)
        * 256.0
        + 128.0) as usize;
    let render_direct = |world_time_seconds, arguments: &[(&str, &str)]| {
        render_controlled_image_at(
            world,
            position_m,
            world_time_seconds,
            4_000.0,
            "scene_direct",
            256,
            128,
            arguments,
        )
    };
    // The comparison needs a morning whose clouds or their shadows cross the seam.
    let mut best_occluder_maximum = 0;
    let (world_time_seconds, direct, without_occluders) = (0..16)
        .map(|day| (day as f64 + 0.25) * 86_400.0)
        .find_map(|world_time_seconds| {
            let direct = render_direct(world_time_seconds, &[]);
            let without_occluders = render_direct(
                world_time_seconds,
                &[("--cloud-shadows", "0")],
            );
            let occluder_maximum = direct
                .as_chunks::<4>()
                .0
                .chunks(256)
                .zip(without_occluders.as_chunks::<4>().0.chunks(256))
                .flat_map(|(direct, bare)| {
                    direct[seam_column - 8..seam_column + 8]
                        .iter()
                        .zip(&bare[seam_column - 8..seam_column + 8])
                })
                .map(|(direct, bare)| {
                    (0..3)
                        .map(|channel| direct[channel].abs_diff(bare[channel]))
                        .max()
                        .unwrap()
                })
                .max()
                .unwrap();
            best_occluder_maximum = best_occluder_maximum.max(occluder_maximum);
            (occluder_maximum > 3).then_some((world_time_seconds, direct, without_occluders))
        })
        .unwrap_or_else(|| {
            panic!(
                "clouds and their shadows never reach the seam; the largest difference was {best_occluder_maximum}"
            )
        });
    let grid = render_diagnostic_image_with_view_at(
        world,
        position_m,
        world_time_seconds,
        4_000.0,
        "scene",
        256,
        128,
    );
    let differences = direct
        .as_chunks::<4>()
        .0
        .iter()
        .zip(grid.as_chunks::<4>().0.iter())
        .map(|(direct, grid)| {
            (0..3)
                .map(|channel| direct[channel].abs_diff(grid[channel]) as f32)
                .sum::<f32>()
                / 3.0
        })
        .collect::<Vec<_>>();
    let mut seam_band = differences
        .chunks(256)
        .flat_map(|row| &row[seam_column - 8..seam_column + 8])
        .copied()
        .collect::<Vec<_>>();
    seam_band.sort_by(f32::total_cmp);
    let seam_p95 = seam_band[seam_band.len() * 95 / 100];
    // The grids soften cloud shadows where their light changes across the view,
    // so their difference is judged per unit of that change.
    let shade = direct
        .as_chunks::<4>()
        .0
        .iter()
        .zip(without_occluders.as_chunks::<4>().0.iter())
        .map(|(direct, bare)| {
            (0..3)
                .map(|channel| f32::from(direct[channel]) - f32::from(bare[channel]))
                .sum::<f32>()
                / 3.0
        })
        .collect::<Vec<_>>();
    let mut shadow_edge = 0.0;
    for y in 0..127 {
        for x in 0..255 {
            let index = y * 256 + x;
            shadow_edge +=
                (shade[index + 1] - shade[index]).abs() + (shade[index + 256] - shade[index]).abs();
        }
    }
    shadow_edge /= (127 * 255) as f32;
    let mean = differences.iter().sum::<f32>() / differences.len() as f32;

    // Grids soften the deck's rims, which the direct scene keeps sharp, by up
    // to about 150 bytes where a rim lies, so the band beside the seam is judged
    // by its 95th percentile, which rims too sparse to fill a twentieth of a band
    // leave alone. Across the four mornings from day 0, the band's 95th
    // percentile measures 0.33 to 0.67 bytes, and every other 16-column band's
    // at most 3.3; camera-relative positions that skip the longitude wrap raise
    // the band's to 10 to 23.
    assert!(
        seam_p95 < 5.0,
        "95th percentile of the grid/direct byte difference beside the seam: {seam_p95}"
    );
    // The grids' difference measures 0.252 of the shadow-edge content; a cloud
    // weather lattice of 256 m instead of 120 m measures 0.36. The difference
    // also counts deck rims, which the edge content does not, and in this 4 km
    // view shadow texels of 8 or 16 m measure as 4 m do.
    assert!(
        mean < 0.3 * shadow_edge,
        "mean grid/direct byte difference {mean} against {shadow_edge} of shadow-edge content"
    );
}

#[test]
fn incrementally_filled_caches_render_like_fresh_ones() {
    let coast_m = rugged_coast_m();
    let (camera_x, camera_y) = (coast_m.x.to_string(), coast_m.y.to_string());
    let end = [
        "--camera-x",
        &camera_x,
        "--camera-y",
        &camera_y,
        "--view-height",
        "240",
    ];
    // Pans within one finest-level window while zooming out through coarser
    // levels and back, so the end view reuses texels from every step. The last
    // step is narrower, so the end view zooms out and reads the baked level a
    // fresh view reads; the check below covers a zoom in.
    let prior_views = [
        (-840.0, -160.0, 240.0),
        (-590.0, -110.0, 240.0),
        (-340.0, -50.0, 600.0),
        (-240.0, -10.0, 2400.0),
        (-90.0, 0.0, 600.0),
        (-40.0, -5.0, 200.0),
    ]
    .map(|(x_m, y_m, view_height_m)| {
        format!("{},{},{view_height_m}", coast_m.x + x_m, coast_m.y + y_m)
    });
    let prior_views = prior_views
        .iter()
        .flat_map(|view| ["--prior-view", view.as_str()])
        .collect::<Vec<_>>();
    let fresh = render_capture("cache-fresh", &end);
    let incremental = render_capture("cache-incremental", &[&end[..], &prior_views].concat());
    let unfilled = render_capture(
        "cache-unfilled",
        &[&end[..], &prior_views, &["--skip-prior-fills"]].concat(),
    );

    let incremental_differences = pixel_differences(&fresh, &incremental);
    assert!(
        incremental_differences
            .iter()
            .all(|&difference| difference <= 1),
        "incremental fills differ from a fresh fill by up to {}",
        incremental_differences.iter().max().unwrap(),
    );
    let unfilled_pixels = pixel_differences(&fresh, &unfilled)
        .iter()
        .filter(|&&difference| difference > 16)
        .count();
    assert!(
        unfilled_pixels > fresh.len() / 4 / 10,
        "unfilled cache texels left only {unfilled_pixels} pixels visibly wrong",
    );

    // A zoom in may read a level one rung coarser than a fresh view reads.
    let zoomed_in = render_capture(
        "cache-zoomed-in",
        &[&end[..], &prior_views[..prior_views.len() - 2]].concat(),
    );
    let quarter_pixel_m = 0.25 * 240.0 / 144.0;
    let panned_x = (coast_m.x + quarter_pixel_m).to_string();
    let direct = ["--diagnostic", "scene_direct"];
    assert_flips_within_a_quarter_pixel_pan(
        "a zoom in",
        &zoomed_in,
        &fresh,
        &render_capture("cache-direct", &[&end[..], &direct].concat()),
        &render_capture(
            "cache-panned",
            &[
                &[
                    "--camera-x",
                    &panned_x,
                    "--camera-y",
                    &camera_y,
                    "--view-height",
                    "240",
                ][..],
                &direct,
            ]
            .concat(),
        ),
    );
}

#[test]
fn baked_scene_matches_direct_scene_at_boat_zoom_shorelines_across_the_seam() {
    let world = WorldGeometry::default();
    let coast_m = rugged_coast_m();
    let reef_y_m = coast_m.y;
    let reef_shore_x_m = (0..4_000)
        .map(|step| coast_m.x - 1_000.0 + 0.5 * step as f32)
        .find(|&x_m| {
            let elevation =
                |x_m| procedural_terrain_elevation_m(world, SEED, Vector::new(x_m, reef_y_m));
            elevation(x_m).signum() != elevation(x_m + 0.5).signum()
        })
        .expect("a shoreline should cross the reef coast row");
    // Boat-zoom pixels, as a 240 m view 1080 pixels high has: the reef
    // shoreline, a broader reef coast view, and a shoreline across the seam.
    for camera_m in [
        (reef_shore_x_m, reef_y_m),
        (coast_m.x, reef_y_m),
        seam_shore_m(world),
    ] {
        assert_baked_shorelines_match_direct((480, 270), 240.0 / 1080.0, camera_m, &[]);
    }
}

#[test]
fn baked_scene_flips_no_more_pixels_than_a_quarter_pixel_pan_at_overview_zooms() {
    let world = WorldGeometry::default();
    let coast_m = rugged_coast_m();
    // Pixels of 8 km and 16 km views 1080 pixels high, over the coast and the
    // seam.
    for view_height_m in [8_000.0, 16_000.0] {
        let pixel_m = view_height_m / 1080.0;
        for (camera_x_m, camera_y_m) in [(coast_m.x, coast_m.y), seam_shore_m(world)] {
            let render = |label, diagnostic, camera_x_m: f32| {
                render_capture(
                    label,
                    &[
                        "--width",
                        "480",
                        "--height",
                        "270",
                        "--camera-x",
                        &camera_x_m.to_string(),
                        "--camera-y",
                        &camera_y_m.to_string(),
                        "--view-height",
                        &(pixel_m * 270.0).to_string(),
                        "--diagnostic",
                        diagnostic,
                        "--cloud-shadows",
                        "0",
                    ],
                )
            };
            let direct = render("overview-direct", "scene_direct", camera_x_m);
            assert_flips_within_a_quarter_pixel_pan(
                &format!("{view_height_m} m view at ({camera_x_m}, {camera_y_m})"),
                &render("overview-baked", "scene", camera_x_m),
                &direct,
                &direct,
                &render(
                    "overview-panned",
                    "scene_direct",
                    camera_x_m + 0.25 * pixel_m,
                ),
            );
        }
    }
}

/// Pixels that change by more than 32 levels.
fn flipped_pixels(left: &[u8], right: &[u8]) -> usize {
    pixel_differences(left, right)
        .into_iter()
        .filter(|&difference| difference > 32)
        .count()
}

/// Relief finer than a pixel aliases differently in each reconstruction, as in
/// a sub-pixel pan, while a misplaced shoreline or reef edge flips whole runs
/// of pixels; so `reconstructed` may flip against `reference` no more pixels
/// than panning `direct` by a quarter pixel flips.
fn assert_flips_within_a_quarter_pixel_pan(
    label: &str,
    reconstructed: &[u8],
    reference: &[u8],
    direct: &[u8],
    panned: &[u8],
) {
    let reconstructed_flips = flipped_pixels(reconstructed, reference);
    let pan_flips = flipped_pixels(panned, direct);
    assert!(
        reconstructed_flips <= pan_flips,
        "{label}: {reconstructed_flips} pixels flip, a quarter-pixel pan flips {pan_flips}",
    );
}

/// A point on the longitude seam where an island's shoreline crosses it.
fn seam_shore_m(world: WorldGeometry) -> (f32, f32) {
    let seam_x_m = 0.5 * (world.width_m() as f32) - 1.0;
    let seam_shore_y_m = (0..60_000)
        .map(|step| 10.0 * step as f32)
        .find(|&y_m| {
            let elevation =
                |y_m| broad_landform_elevation_m(world, SEED, Vector::new(seam_x_m, y_m));
            elevation(y_m).signum() != elevation(y_m + 10.0).signum()
        })
        .expect("a shoreline should cross the longitude seam");
    (seam_x_m, seam_shore_y_m)
}

#[test]
fn baked_scene_matches_direct_scene_at_shorelines_within_the_touch_budget() {
    let coast_m = rugged_coast_m();
    // A 2048x2732 tablet's scene at the touch render scale of 0.75, whose
    // bake coarsens to fit the budget.
    assert_baked_shorelines_match_direct(
        (1536, 2049),
        240.0 / 2049.0,
        (coast_m.x, coast_m.y),
        &["--touch-budget"],
    );
}

#[test]
fn baked_sea_ice_differs_from_direct_less_than_a_half_pixel_pan() {
    // The bench's northern summer ice edge and the floes beyond it, and the
    // coldest season's ice edge, where the bake's freeze mask ends, in pixels
    // of boat-zoom and 2.4 km views 1080 pixels high.
    for (world_time, (camera_x_m, camera_y_m), view_height_m) in [
        ("15595200", (7_100.0, 28_795.0), 240.0),
        ("15595200", (7_100.0, 29_340.0), 240.0),
        ("15595200", (7_100.0, 28_740.0), 2_400.0),
        ("5529600", (4_878.0, 21_330.0), 240.0),
        ("5529600", (4_878.0, 21_650.0), 2_400.0),
    ] {
        let pixel_m = view_height_m / 1080.0;
        let render = |label, diagnostic, camera_x_m: f32, arguments: &[&str]| {
            render_capture(
                label,
                &[
                    &[
                        "--width",
                        "480",
                        "--height",
                        "270",
                        "--camera-x",
                        &camera_x_m.to_string(),
                        "--camera-y",
                        &camera_y_m.to_string(),
                        "--view-height",
                        &(pixel_m * 270.0).to_string(),
                        "--world-time",
                        world_time,
                        "--diagnostic",
                        diagnostic,
                        "--cloud-shadows",
                        "0",
                    ],
                    arguments,
                ]
                .concat(),
            )
        };
        // Without its colour, sea ice renders black.
        let sea_ice: Vec<bool> = render(
            "sea-ice-mask",
            "scene_direct",
            camera_x_m,
            &["--solid-material-colors", "1,1,1,0"],
        )
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| pixel[..3] == [0, 0, 0])
        .collect();
        // Relief finer than a pixel aliases differently in each reconstruction,
        // as in a sub-pixel pan, while lost or misplaced plate detail shifts
        // every ice pixel.
        let direct = render("sea-ice-direct", "scene_direct", camera_x_m, &[]);
        let baked = mean_difference(
            &render("sea-ice-baked", "scene", camera_x_m, &[]),
            &direct,
            &sea_ice,
        );
        let panned = mean_difference(
            &render(
                "sea-ice-panned",
                "scene_direct",
                camera_x_m + 0.5 * pixel_m,
                &[],
            ),
            &direct,
            &sea_ice,
        );
        let label =
            format!("{view_height_m} m view at ({camera_x_m}, {camera_y_m}), {world_time} s");
        assert!(
            sea_ice.iter().filter(|&&ice| ice).count() > sea_ice.len() / 4,
            "{label}: too little sea ice",
        );
        assert!(
            baked <= panned,
            "{label}: baked sea ice differs by {baked}, a half-pixel pan by {panned}",
        );
    }
}

#[test]
fn baked_snow_over_partial_land_ice_keeps_the_ice_share_of_direct_evaluation() {
    // A snow-covered glacier margin near midwinter, in pixels of boat-zoom and
    // 600 m views 1080 pixels high. Its flat light leaves out the relief, whose
    // sunlit slopes differ by pixel between the bake and direct evaluation.
    for (world_time, (camera_x_m, camera_y_m), view_height_m) in [
        ("31360432", (-30_100.0, 27_900.0), 240.0),
        ("31360432", (-30_100.0, 27_900.0), 600.0),
    ] {
        let pixel_m = view_height_m / 1080.0;
        let render = |label, diagnostic, arguments: &[&str]| {
            render_capture(
                label,
                &[
                    &[
                        "--width",
                        "480",
                        "--height",
                        "270",
                        "--camera-x",
                        &camera_x_m.to_string(),
                        "--camera-y",
                        &camera_y_m.to_string(),
                        "--view-height",
                        &(pixel_m * 270.0).to_string(),
                        "--world-time",
                        world_time,
                        "--diagnostic",
                        diagnostic,
                        "--cloud-shadows",
                        "0",
                    ],
                    arguments,
                ]
                .concat(),
            )
        };
        let without_ice = ["--solid-material-colors", "1,1,0,1"];
        let direct = render("snow-ice-direct", "scene_direct", &[]);
        let direct_without_ice = render("snow-ice-direct-hidden", "scene_direct", &without_ice);
        let direct_without_snow = render(
            "snow-ice-direct-snowless",
            "scene_direct",
            &["--solid-material-colors", "1,0,1,1"],
        );
        // Pixels whose colour both snow and land ice change.
        let snow_and_ice: Vec<bool> = pixel_differences(&direct_without_snow, &direct)
            .into_iter()
            .zip(pixel_differences(&direct_without_ice, &direct))
            .map(|(snow, ice)| snow > 2 && ice > 2)
            .collect();
        // The colour that hiding land ice removes from each pixel.
        let ice_share = |with: &[u8], without: &[u8]| -> Vec<i16> {
            with.iter()
                .zip(without)
                .map(|(&with, &without)| i16::from(with) - i16::from(without))
                .collect()
        };
        let direct_share = ice_share(&direct, &direct_without_ice);
        let baked_share = ice_share(
            &render("snow-ice-baked", "scene", &[]),
            &render("snow-ice-baked-hidden", "scene", &without_ice),
        );
        let (mut share, mut error, mut count) = (0.0, 0.0, 0_u32);
        for (pixel, &selected) in snow_and_ice.iter().enumerate() {
            if selected {
                let channels = 4 * pixel..4 * pixel + 3;
                share += f64::from(
                    direct_share[channels.clone()]
                        .iter()
                        .map(|v| v.abs())
                        .max()
                        .unwrap(),
                );
                error += f64::from(
                    channels
                        .map(|channel| (baked_share[channel] - direct_share[channel]).abs())
                        .max()
                        .unwrap(),
                );
                count += 1;
            }
        }
        let label =
            format!("{view_height_m} m view at ({camera_x_m}, {camera_y_m}), {world_time} s");
        assert!(
            count as usize > snow_and_ice.len() / 2,
            "{label}: too little snow over partial land ice",
        );
        // Snow and lighting approximations of the bake leave about 1% of the
        // share; ice colour taken from autumn colour or left premultiplied
        // leaves 6-10%.
        assert!(
            error <= 0.05 * share,
            "{label}: the baked ice share differs by {} from the direct one of {}",
            error / f64::from(count),
            share / f64::from(count),
        );
    }
}

#[test]
fn baked_relief_takes_direct_light_like_direct_evaluation_on_high_land() {
    // Ground about 350 m up under a low Moon, at a boat-zoom view whose
    // baked texels are finer than the elevation's half-precision steps. The
    // Sun stands about 18 degrees below the horizon, so the eye adapts to the
    // moonlit view rather than to a twilight sky that the view hides.
    let render = |label, diagnostic| {
        render_capture(
            label,
            &[
                "--width",
                "480",
                "--height",
                "270",
                "--camera-x",
                "1850",
                "--camera-y",
                "39215",
                "--view-height",
                "60",
                "--world-time",
                "29084400",
                "--diagnostic",
                diagnostic,
                "--cloud-shadows",
                "0",
                "--light-contributions",
                "1,1,0,0",
            ],
        )
    };
    let direct = mean_linear_luminance(&render("high-relief-direct", "scene_direct"));
    let baked = mean_linear_luminance(&render("high-relief-baked", "scene"));
    assert!(
        direct > srgb_channel_to_linear(32),
        "the ground at {direct} is too dark to compare in 8 bits",
    );
    assert!(
        (baked / direct - 1.0).abs() < 0.03,
        "baked direct light {baked} against direct evaluation {direct}",
    );
}

#[test]
fn baked_land_ice_share_under_snow_ignores_vegetation_colours_at_coarse_spacing() {
    // A small world seen whole in late-March daylight: each baked texel spans
    // several degrees of latitude, so glacier margins border temperate land
    // within one bilinear stencil.
    let render = |label, diagnostic, arguments: &[&str]| {
        render_capture(
            label,
            &[
                &[
                    "--width",
                    "240",
                    "--height",
                    "135",
                    "--world-width",
                    "8000",
                    "--world-height",
                    "8000",
                    "--camera-x",
                    "4000",
                    "--camera-y",
                    "2800",
                    "--view-height",
                    "64000",
                    "--world-time",
                    "38394000",
                    "--diagnostic",
                    diagnostic,
                    "--cloud-shadows",
                    "0",
                ],
                arguments,
            ]
            .concat(),
        )
    };
    let without_ice = ["--solid-material-colors", "1,1,0,1"];
    let without_vegetation = ["--land-material-colors", "0,0,1,1"];
    let without_both = [&without_ice[..], &without_vegetation[..]].concat();
    // The largest change hiding vegetation makes to the colour that hiding
    // land ice removes, over pixels whose colour both snow and land ice change.
    let vegetation_dependence = |diagnostic| {
        let full = render("coarse-ice", diagnostic, &[]);
        let snow_and_ice: Vec<bool> = pixel_differences(
            &render(
                "coarse-ice-snowless",
                diagnostic,
                &["--solid-material-colors", "1,0,1,1"],
            ),
            &full,
        )
        .into_iter()
        .zip(pixel_differences(
            &render("coarse-ice-hidden", diagnostic, &without_ice),
            &full,
        ))
        .map(|(snow, ice)| snow > 2 && ice > 2)
        .collect();
        let ice_share = |with: &[u8], without: &[u8]| -> Vec<i16> {
            with.iter()
                .zip(without)
                .map(|(&with, &without)| i16::from(with) - i16::from(without))
                .collect()
        };
        let share = ice_share(
            &full,
            &render("coarse-ice-hidden", diagnostic, &without_ice),
        );
        let share_without_vegetation = ice_share(
            &render("coarse-ice-vegetationless", diagnostic, &without_vegetation),
            &render("coarse-ice-both-hidden", diagnostic, &without_both),
        );
        let largest = snow_and_ice
            .iter()
            .enumerate()
            .filter(|&(_, &selected)| selected)
            .flat_map(|(pixel, _)| 4 * pixel..4 * pixel + 3)
            .map(|channel| (share[channel] - share_without_vegetation[channel]).abs())
            .max()
            .unwrap_or(0);
        (largest, snow_and_ice.iter().filter(|&&both| both).count())
    };
    let (baked, baked_pixels) = vegetation_dependence("scene");
    let (direct, _) = vegetation_dependence("scene_direct");
    assert!(
        baked_pixels > 100,
        "only {baked_pixels} baked pixels of snow over land ice"
    );
    assert!(
        baked <= direct.max(2),
        "hiding vegetation changes the baked land-ice share by {baked}, the direct one by {direct}",
    );
}

#[test]
fn the_lab_default_scene_renders_like_the_game() {
    // The game interpolates light that the lab works out in every pixel, which
    // moves few pixels by more than a level. A setting that shows in a view
    // moves many.
    // A rocky shore at boat zoom, and an island interior under cumulus.
    for (camera_m, view_height_m, world_time_seconds) in [
        ((-8_420.0, 60.0), 240.0, 37.0),
        ((-8_950.0, 800.0), 300.0, 1_123_237.0),
    ] {
        let render = |label, diagnostic| {
            render_capture(
                label,
                &[
                    "--camera-x",
                    &f32::to_string(&camera_m.0),
                    "--camera-y",
                    &f32::to_string(&camera_m.1),
                    "--view-height",
                    &f32::to_string(&view_height_m),
                    "--world-time",
                    &f64::to_string(&world_time_seconds),
                    "--diagnostic",
                    diagnostic,
                    "--no-scud",
                ],
            )
        };
        let lab = render("lab-default", "scene");
        let game = render("game", "scene_production");
        let differences = pixel_differences(&lab, &game);
        let visible = differences.iter().filter(|&&levels| levels > 1).count();
        assert!(
            visible * 500 < differences.len(),
            "at {camera_m:?} {visible} pixels of the lab's default scene differ from the game's",
        );
    }
}

/// Benchmarks force the work a pixel or a baked texel normally skips. The
/// picture must stay the same, or they time a scene the game never draws. The
/// view holds loose stones and their shadows, solid rock and weed.
#[test]
fn forced_branches_leave_a_rocky_shore_as_it_is() {
    let render = |diagnostic| {
        render_capture(
            diagnostic,
            &[
                "--camera-x",
                "311",
                "--camera-y",
                "9601",
                "--view-height",
                "15",
                "--diagnostic",
                diagnostic,
            ],
        )
    };
    let shipped = render("scene_production");
    let forced = render("scene_production_all_branches");
    let largest = *pixel_differences(&shipped, &forced).iter().max().unwrap();
    assert!(
        largest <= 2,
        "forced branches change a pixel by {largest} levels"
    );
}

#[test]
fn the_game_tints_shallow_water_with_its_bottom() {
    let world = WorldGeometry::default();
    // A sand beach; seaweed darkens rock at this depth.
    let coast_m = Vector::new(-7_850.0, 880.0);
    let dry_seconds = 1_040_437.0;
    let (width, height, view_height_m) = (256, 144, 240.0);
    let image = render_capture(
        "production-shallows",
        &[
            "--camera-x",
            &coast_m.x.to_string(),
            "--camera-y",
            &coast_m.y.to_string(),
            "--view-height",
            &view_height_m.to_string(),
            "--world-time",
            &dry_seconds.to_string(),
            "--diagnostic",
            "scene_production",
        ],
    );
    let pixel_m = view_height_m / height as f32;
    let depths_m: Vec<f32> = (0..width * height)
        .map(|index| {
            let (column, row) = ((index % width) as f32, (index / width) as f32);
            let offset_m = Vector::new(
                column + 0.5 - 0.5 * width as f32,
                0.5 * height as f32 - row - 0.5,
            );
            procedural_water_depth_m(world, SEED, dry_seconds, coast_m + pixel_m * offset_m)
        })
        .collect();
    let mean_luminance = |depths: std::ops::Range<f32>| {
        let (sum, count) = image
            .as_chunks::<4>()
            .0
            .iter()
            .zip(&depths_m)
            .filter(|&(_, depth_m)| depths.contains(depth_m))
            .fold((0.0, 0), |(sum, count), (pixel, _)| {
                (sum + linear_luminance(pixel), count + 1)
            });
        assert!(count >= 100, "only {count} pixels are {depths:?} m deep");
        sum / count as f32
    };
    // A bright sand bed under a few decimetres of water shows through.
    let shallow = mean_luminance(0.05..0.4);
    let deep = mean_luminance(3.0..f32::INFINITY);
    assert!(
        shallow > 1.25 * deep,
        "shallow water luminance {shallow} against deep water {deep}",
    );
}

/// The bake holds the bed's composition as deep as water shows it, so baked
/// water keeps directly evaluated water's brightness in every patch of the
/// view: at the bench's reef coast, over the shallows of a beach where sand and
/// rock share the bed, at a polar ice edge, whose submerged beds keep their
/// ground rather than the shore's land ice, and at the wall of a drowned
/// valley, where one cell of a landform grid that a shadow reach of 8 km
/// coarsens to 64 m holds both deep and shallow bed. The wide views start at 4 m,
/// below their coarse texels' mix across the shoreline. The 5% bound lies
/// beyond the 4.7% the bake's filtering and the field grids leave, and well
/// within the 47% by which a bed composed without its land-surface noise
/// departs at the beach.
/// Sea ice, whose colour is hidden, is left out, and so is the surface's
/// reflection, whose flecks of glint outshine the bed in single pixels.
#[test]
fn baked_water_shows_the_bed_direct_evaluation_shows() {
    let world = WorldGeometry::default();
    let (width, height) = (256, 144);
    let patch_pixels = 32;
    for (seed, view_m, view_height_m, world_time_seconds, shallowest_m, shadow_reach_m) in [
        (
            SEED,
            Vector::new(-8_500.0, 0.0),
            240.0_f32,
            37.0,
            4.0,
            320.0,
        ),
        (
            1,
            Vector::new(8_030.0, -9_380.0),
            40.0,
            11_483_872.0,
            0.5,
            320.0,
        ),
        (
            SEED,
            Vector::new(6_600.0, 28_000.0),
            2_400.0,
            15_595_200.0,
            4.0,
            320.0,
        ),
        (
            4,
            Vector::new(16_227.0, -13_216.0),
            60.0,
            67_000.0,
            4.0,
            8_000.0,
        ),
    ] {
        let render = |label, diagnostic| {
            render_capture(
                label,
                &[
                    "--seed",
                    &seed.to_string(),
                    "--camera-x",
                    &view_m.x.to_string(),
                    "--camera-y",
                    &view_m.y.to_string(),
                    "--view-height",
                    &view_height_m.to_string(),
                    "--world-time",
                    &world_time_seconds.to_string(),
                    "--diagnostic",
                    diagnostic,
                    "--cloud-shadows",
                    "0",
                    "--solid-material-colors",
                    "1,1,1,0",
                    "--water-material-colors",
                    "1,1,0,0",
                    "--caustics",
                    "off",
                    "--landform-lighting",
                    &format!("1,1,{shadow_reach_m},0"),
                ],
            )
        };
        let baked = render("bed-baked", "scene");
        let direct = render("bed-direct", "scene_direct");
        let pixel_m = view_height_m / height as f32;
        let submerged: Vec<bool> = (0..width * height)
            .map(|index| {
                let (column, row) = ((index % width) as f32, (index / width) as f32);
                let offset_m = Vector::new(
                    column + 0.5 - 0.5 * width as f32,
                    0.5 * height as f32 - row - 0.5,
                );
                let shown = |image: &[u8]| image[4 * index..4 * index + 3] != [0, 0, 0];
                (shallowest_m..30.0).contains(&procedural_water_depth_m(
                    world,
                    seed,
                    world_time_seconds,
                    view_m + pixel_m * offset_m,
                )) && shown(&baked)
                    && shown(&direct)
            })
            .collect();
        let mut patches = BTreeMap::new();
        for (index, _) in submerged.iter().enumerate().filter(|&(_, &shown)| shown) {
            let patch = (index % width / patch_pixels, index / width / patch_pixels);
            let (count, sums) = patches.entry(patch).or_insert((0, [0.0; 2]));
            *count += 1;
            for (sum, image) in sums.iter_mut().zip([&baked, &direct]) {
                *sum += linear_luminance(&image.as_chunks::<4>().0[index]);
            }
        }
        patches.retain(|_, (count, _)| *count >= 100);
        assert!(
            !patches.is_empty(),
            "at {view_m:?} no patch shows 100 pixels {shallowest_m} to 30 m deep"
        );
        for (patch, (count, [baked, direct])) in patches {
            assert!(
                (baked / direct - 1.0).abs() < 0.05,
                "at {view_m:?}, over patch {patch:?}'s {count} pixels {shallowest_m} to 30 m deep, \
                 baked water is {} times as bright as direct water",
                baked / direct,
            );
        }
    }
}

/// Water keeps its colour across the depth where it stops reading its bed, also
/// where a gale or a storm stirs sand from beds deeper still: the median colour
/// over beds up to 4 m shallower than that lies within 8 of 255 of the one over
/// beds up to 4 m deeper. A line of stirred sand ending there takes over 30.
#[test]
fn water_keeps_its_colour_where_its_bed_ends_in_strong_wind() {
    let world = WorldGeometry::default();
    let (width, height) = (256, 144);
    let pixel_m = 40.0 / height as f32;
    for (label, seed, view_m, world_time_seconds) in [
        ("gale", SEED, Vector::new(-7_674.0, 2_492.0), 3_637.0),
        ("storm", SEED, Vector::new(16_342.0, 11_912.0), 572_138.0),
    ] {
        let image = render_capture(
            &format!("bed-end-{label}"),
            &[
                "--seed",
                &seed.to_string(),
                "--camera-x",
                &view_m.x.to_string(),
                "--camera-y",
                &view_m.y.to_string(),
                "--view-height",
                "40",
                "--world-time",
                &world_time_seconds.to_string(),
                "--cloud-shadows",
                "0",
            ],
        );
        let median = |depths_m: std::ops::Range<f32>| -> [u8; 3] {
            let pixels: Vec<&[u8; 4]> = image
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
                .filter(|(index, _)| {
                    let offset_m = Vector::new(
                        (index % width) as f32 + 0.5 - 0.5 * width as f32,
                        0.5 * height as f32 - (index / width) as f32 - 0.5,
                    );
                    depths_m.contains(&procedural_water_depth_m(
                        world,
                        seed,
                        world_time_seconds,
                        view_m + pixel_m * offset_m,
                    ))
                })
                .map(|(_, pixel)| pixel)
                .collect();
            assert!(
                pixels.len() >= 500,
                "{label}: {} pixels {depths_m:?} m deep",
                pixels.len()
            );
            [0, 1, 2].map(|channel| {
                let mut values: Vec<u8> = pixels.iter().map(|pixel| pixel[channel]).collect();
                values.sort_unstable();
                values[values.len() / 2]
            })
        };
        let (shallower, deeper) = (median(96.0..100.0), median(100.0..104.0));
        assert!(
            shallower
                .iter()
                .zip(deeper)
                .all(|(&shallower, deeper)| shallower.abs_diff(deeper) <= 8),
            "{label}: {shallower:?} up to 100 m deep, {deeper:?} beyond",
        );
    }
}

/// The mean over `selected` pixels of each one's largest RGB channel difference.
fn mean_difference(left: &[u8], right: &[u8], selected: &[bool]) -> f64 {
    let (sum, count) = pixel_differences(left, right)
        .into_iter()
        .zip(selected)
        .filter(|&(_, &selected)| selected)
        .fold((0.0, 0), |(sum, count), (difference, _)| {
            (sum + f64::from(difference), count + 1)
        });
    sum / f64::from(count)
}

/// Removes every material colour except water's, leaving land and ice black.
const WATER_ONLY: [&str; 4] = [
    "--land-material-colors",
    "0,0,0,0",
    "--solid-material-colors",
    "0,0,0,0",
];

/// Pixels that are water in one image and land or ice in the other.
fn land_water_flips(left: &[u8], right: &[u8]) -> usize {
    let is_water = |pixel: &[u8; 4]| pixel[..3].iter().any(|&channel| channel > 0);
    left.as_chunks::<4>()
        .0
        .iter()
        .zip(right.as_chunks::<4>().0)
        .filter(|(left, right)| is_water(left) != is_water(right))
        .count()
}

/// Renders the shoreline at `camera_m` with baked and directly evaluated
/// terrain, and asserts that baking moves far fewer pixels between land and
/// water than shifting the view by one pixel of `pixel_m` does. This guards
/// against gross breakage only: the rendered coast needs no closer match.
fn assert_baked_shorelines_match_direct(
    (width, height): (u32, u32),
    pixel_m: f32,
    (camera_x_m, camera_y_m): (f32, f32),
    arguments: &[&str],
) {
    let render = |label, diagnostic, camera_x_m: f32| {
        render_capture(
            label,
            &[
                &[
                    "--width",
                    &width.to_string(),
                    "--height",
                    &height.to_string(),
                    "--camera-x",
                    &camera_x_m.to_string(),
                    "--camera-y",
                    &camera_y_m.to_string(),
                    "--view-height",
                    &(pixel_m * height as f32).to_string(),
                    "--diagnostic",
                    diagnostic,
                    "--cloud-shadows",
                    "0",
                ],
                &WATER_ONLY[..],
                arguments,
            ]
            .concat(),
        )
    };
    let baked = render("shore-baked", "scene", camera_x_m);
    let direct = render("shore-direct", "scene_direct", camera_x_m);
    let shifted = render("shore-shifted", "scene_direct", camera_x_m + pixel_m);

    let label = format!("{pixel_m} m pixels at ({camera_x_m}, {camera_y_m})");
    let shift_flips = land_water_flips(&shifted, &direct);
    let baked_flips = land_water_flips(&baked, &direct);
    assert!(
        shift_flips >= 200,
        "{label}: a one-pixel shift moves only {shift_flips} pixels between land and water",
    );
    assert!(
        baked_flips * 5 <= shift_flips,
        "{label}: baking moves {baked_flips} pixels between land and water, a one-pixel shift {shift_flips}",
    );
}

/// A coast in daylight at 37 s that reefs and rocks break up.
fn rugged_coast_m() -> Vector {
    let start = PlaceView {
        center_m: Vector::new(-11_500.0, -8_000.0),
        height_m: 240.0,
        world_time_seconds: 37.0,
    };
    let coast_m = find_place(SEED, start, &"shores=12..".parse().unwrap())
        .expect("the world should have a rugged coast")
        .center_m;
    let sky = celestial_lighting(world_celestial_conditions(
        WorldGeometry::default(),
        37.0,
        coast_m,
    ));
    assert!(sky.sun_direction[2] > 0.5, "{coast_m} is not in daylight");
    coast_m
}

/// Renders a 256x144 capture of the default world at a daytime clock.
fn render_capture(label: &str, arguments: &[&str]) -> Vec<u8> {
    let output = std::env::temp_dir().join(format!(
        "pyboat-{label}-{}-{:016x}.png",
        std::process::id(),
        arguments
            .join(" ")
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
            }),
    ));
    let capture = Command::new(env!("CARGO_BIN_EXE_playground-capture"))
        .args([
            "--width",
            "256",
            "--height",
            "144",
            "--seed",
            &SEED.to_string(),
            "--world-time",
            "37",
            "--output",
            output.to_str().unwrap(),
        ])
        .args(arguments)
        .output()
        .expect("headless capture should start");
    assert!(
        capture.status.success(),
        "{}",
        String::from_utf8_lossy(&capture.stderr),
    );
    let bytes = read_image(&output);
    fs::remove_file(&output).unwrap();
    fs::remove_file(output.with_extension("json")).unwrap();
    bytes
}

/// Each pixel's largest RGB channel difference.
fn pixel_differences(left: &[u8], right: &[u8]) -> Vec<u8> {
    left.as_chunks::<4>()
        .0
        .iter()
        .zip(right.as_chunks::<4>().0)
        .map(|(left, right)| {
            (0..3)
                .map(|channel| left[channel].abs_diff(right[channel]))
                .max()
                .unwrap()
        })
        .collect()
}

#[test]
fn rendered_sea_ice_matches_the_authoritative_solid_surface() {
    let world = WorldGeometry::new(80_000.0, 40_000.0).unwrap();
    let season_phase = 0.09;
    let world_time_seconds = world_time_for_season_phase(season_phase);
    let tick = (world_time_seconds * simulation::TICKS_PER_SECOND as f64) as u64;
    let position_m = (0..512)
        .map(|index| {
            Vector::new(
                (world.width_m() as f32) * (index as f32 / 512.0 - 0.5),
                0.4 * (world.height_m() as f32),
            )
        })
        .find(|position_m| {
            let bedrock = procedural_terrain_elevation_m(world, SEED, *position_m);
            let sample = procedural_world_environment(world, SEED, tick, *position_m);
            bedrock < 0.0 && sample.surface_climate.polar_ice_closure > 0.5
        })
        .expect("winter polar region should contain sea ice");
    let solid_surface = procedural_ground_elevation_m(world, SEED, world_time_seconds, position_m);
    let actual = render_diagnostic_image_at(
        world,
        position_m,
        world_time_seconds,
        "terrain_elevation",
        1,
        1,
    );
    let expected = signed_debug_pixel(solid_surface / 12.0);

    for channel in 0..3 {
        assert!(
            actual[channel].abs_diff(expected[channel]) <= 3,
            "at {position_m:?}: {actual:?} != {expected:?} for solid surface {solid_surface}",
        );
    }
}

#[test]
fn rendered_floes_stand_where_boats_ground_on_them() {
    let world = WorldGeometry::new(64_000.0, 64_000.0).unwrap();
    let (width, height, pixel_m) = (160_u32, 90_u32, 0.5);
    let pixels = (width * height) as usize;
    for (label, camera_m, world_time_seconds, expected_ice) in [
        (
            "summer pack over deep water",
            Vector::new(30_125.0, 27_425.0),
            21_127_331.0,
            pixels / 5..=4 * pixels / 5,
        ),
        // Only the islands around it let this water freeze.
        (
            "winter floes over a deep sound",
            Vector::new(14_800.0, 24_200.0),
            5_452_574.0,
            pixels / 5..=4 * pixels / 5,
        ),
        // Its cracks are frozen shut.
        (
            "closed winter ice",
            Vector::new(-19_640.0, 23_560.0),
            6_073_650.0,
            pixels..=pixels,
        ),
    ] {
        let actual = render_capture(
            "floes",
            &[
                "--width",
                &width.to_string(),
                "--height",
                &height.to_string(),
                "--camera-x",
                &camera_m.x.to_string(),
                "--camera-y",
                &camera_m.y.to_string(),
                "--view-height",
                &(pixel_m * height as f32).to_string(),
                "--world-time",
                &world_time_seconds.to_string(),
                "--diagnostic",
                "terrain_elevation",
            ],
        );
        let (mut ice, mut differing) = (0, 0);
        for row in 0..height {
            for column in 0..width {
                let position_m = camera_m
                    + pixel_m
                        * Vector::new(
                            column as f32 + 0.5 - 0.5 * width as f32,
                            0.5 * height as f32 - 0.5 - row as f32,
                        );
                let solid =
                    procedural_ground_elevation_m(world, SEED, world_time_seconds, position_m)
                        > 0.0;
                let pixel = 4 * (row * width + column) as usize;
                // The diagnostic draws solid ground redder than blue.
                let drawn = actual[pixel] > actual[pixel + 2];
                ice += usize::from(solid);
                differing += usize::from(solid != drawn);
            }
        }
        assert!(
            expected_ice.contains(&ice),
            "{label}: {ice} of {pixels} pixels are ice",
        );
        assert!(
            differing < pixels / 200,
            "{label}: {differing} of {pixels} pixels differ, {ice} of them ice",
        );
    }
}

#[test]
fn whole_world_capture_contains_spatial_seasons_ice_and_solar_time() {
    let world = WorldGeometry::new(80_000.0, 40_000.0).unwrap();
    let climate = render_diagnostic_image(world, "climate_composition", 32, 16);
    let solar = render_diagnostic_image(world, "lighting_solar_elevation", 32, 16);

    let climate_equator = mean_channel(&climate, 32, 7..9, 0);
    let climate_poles =
        0.5 * (mean_channel(&climate, 32, 0..2, 0) + mean_channel(&climate, 32, 14..16, 0));
    assert!(climate_equator > climate_poles + 0.25);

    let northern_snow = mean_channel(&climate, 32, 0..8, 1);
    let southern_snow = mean_channel(&climate, 32, 8..16, 1);
    assert!((northern_snow - southern_snow).abs() > 0.08);

    let ice_equator = mean_channel(&climate, 32, 7..9, 2);
    let ice_poles =
        0.5 * (mean_channel(&climate, 32, 0..2, 2) + mean_channel(&climate, 32, 14..16, 2));
    assert!(ice_poles > ice_equator + 0.25);

    let solar_range = column_luminance_range(&solar, 32, 16);
    assert!(solar_range > 0.30);
}

#[test]
fn whole_world_winter_snow_and_sea_ice_swap_hemispheres() {
    let world = WorldGeometry::new(80_000.0, 40_000.0).unwrap();
    let northern_summer = render_diagnostic_image_at(
        world,
        Vector::ZERO,
        world_time_for_season_phase(0.6336),
        "climate_composition",
        32,
        16,
    );
    let northern_winter = render_diagnostic_image_at(
        world,
        Vector::ZERO,
        world_time_for_season_phase(0.09),
        "climate_composition",
        32,
        16,
    );

    let summer_north_snow = mean_channel(&northern_summer, 32, 0..8, 1);
    let winter_north_snow = mean_channel(&northern_winter, 32, 0..8, 1);
    let summer_south_snow = mean_channel(&northern_summer, 32, 8..16, 1);
    let winter_south_snow = mean_channel(&northern_winter, 32, 8..16, 1);
    assert!(winter_north_snow > summer_north_snow + 0.08);
    assert!(summer_south_snow > winter_south_snow + 0.08);

    let summer_north_ice = mean_channel(&northern_summer, 32, 0..8, 2);
    let winter_north_ice = mean_channel(&northern_winter, 32, 0..8, 2);
    let summer_south_ice = mean_channel(&northern_summer, 32, 8..16, 2);
    let winter_south_ice = mean_channel(&northern_winter, 32, 8..16, 2);
    assert!(winter_north_ice > summer_north_ice + 0.05);
    assert!(summer_south_ice > winter_south_ice + 0.05);
}

#[test]
fn ambient_sky_occlusion_is_lower_frequency_than_the_deck() {
    assert_regional_field_has_half_the_fine_variance_share(
        "lighting_ambient_sky_occlusion",
        "cloud_deck_shadow",
    );
}

#[test]
fn ambient_aerosol_is_lower_frequency_than_local_humidity() {
    assert_regional_field_has_half_the_fine_variance_share(
        "lighting_aerosol_optical_depth",
        "weather_relative_humidity",
    );
}

/// Aerosol particles take up water and scatter more as the air grows humid, so
/// across the world, away from storms that wash it out, regional aerosol
/// optical depth rises with regional humidity.
#[test]
fn regional_aerosol_grows_with_regional_humidity() {
    let world = WorldGeometry::default();
    let render = |diagnostic| render_diagnostic_image(world, diagnostic, 128, 64);
    let condensation = render("weather_regional_condensation");
    let storm = render("weather_storm_potential");
    let aerosol = render("lighting_aerosol_optical_depth");
    let pixels = |image: &[u8]| {
        image
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| scalar_debug_amount(pixel))
            .collect::<Vec<_>>()
    };
    let (condensation, aerosol): (Vec<f32>, Vec<f32>) = pixels(&condensation)
        .into_iter()
        .zip(pixels(&aerosol))
        .zip(pixels(&storm))
        .filter(|(_, storm)| *storm < 0.2)
        .map(|(pair, _)| pair)
        .unzip();
    assert!(
        condensation.len() > 1_000,
        "{} unwashed pixels",
        condensation.len()
    );

    let correlation = pearson_correlation(&condensation, &aerosol);
    assert!(
        correlation > 0.5,
        "humidity-aerosol correlation {correlation}"
    );
}

/// Over five 4 km-high views, the regional field keeps under half the local
/// field's share of variance below about 1 km. The local field must keep at
/// least 0.5% of its variance there, ten times the share that 8-bit
/// quantization of a 0.3-wide range leaves, so the comparison is not between
/// two smooth ramps.
fn assert_regional_field_has_half_the_fine_variance_share(regional: &str, local: &str) {
    let world = WorldGeometry::default();
    // Variances pool over the views, so a nearly uniform view cannot dominate.
    let mut regional_variances = [0.0; 2];
    let mut local_variances = [0.0; 2];
    let positions_m = [
        Vector::new(-12_000.0, -5_000.0),
        Vector::new(9_000.0, 3_000.0),
        Vector::new(-3_000.0, 14_000.0),
        Vector::new(20_000.0, -15_000.0),
        Vector::new(0.0, -24_000.0),
    ];
    for position_m in positions_m {
        let render = |diagnostic| {
            render_diagnostic_image_with_view_at(
                world, position_m, 0.0, 4_000.0, diagnostic, 256, 64,
            )
        };
        for (variances, diagnostic) in [
            (&mut regional_variances, regional),
            (&mut local_variances, local),
        ] {
            let [fine, total] = fine_scale_variances(&render(diagnostic), 256, 64);
            variances[0] += fine;
            variances[1] += total;
        }
    }
    assert!(
        regional_variances[1] > 0.0 && local_variances[1] > 0.0,
        "{regional} or {local} has no variance",
    );
    let regional_fine_fraction = regional_variances[0] / regional_variances[1];
    let local_fine_fraction = local_variances[0] / local_variances[1];

    assert!(
        local_fine_fraction >= 0.005,
        "{local} kept only {local_fine_fraction} of its variance below 1 km",
    );
    assert!(
        regional_fine_fraction < 0.5 * local_fine_fraction,
        "fine-scale variance fraction: {regional} {regional_fine_fraction}, {local} {local_fine_fraction}",
    );
}

/// A scalar image's variance left after subtracting a 17-pixel box blur, about
/// 1 km in the 4 km-high views above, then its whole variance, over pixels whose
/// blur lies inside the image. Water vapour and deck texture still vary at that
/// scale, while regional drivers start at 8 km wavelengths.
fn fine_scale_variances(bytes: &[u8], width: usize, height: usize) -> [f32; 2] {
    const RADIUS: usize = 8;
    let values = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| scalar_debug_amount(pixel))
        .collect::<Vec<_>>();
    let interior = |index: usize| {
        let (row, column) = (index / width, index % width);
        (RADIUS..height - RADIUS).contains(&row) && (RADIUS..width - RADIUS).contains(&column)
    };
    let interior_count = (width - 2 * RADIUS) * (height - 2 * RADIUS);
    let mean = (0..values.len())
        .filter(|&index| interior(index))
        .map(|index| values[index])
        .sum::<f32>()
        / interior_count as f32;
    let mut total_variance = 0.0;
    let mut fine_variance = 0.0;
    for row in RADIUS..height - RADIUS {
        for column in RADIUS..width - RADIUS {
            let mut blurred = 0.0;
            for blur_row in row - RADIUS..=row + RADIUS {
                for blur_column in column - RADIUS..=column + RADIUS {
                    blurred += values[blur_row * width + blur_column];
                }
            }
            blurred /= ((2 * RADIUS + 1) * (2 * RADIUS + 1)) as f32;
            let value = values[row * width + column];
            total_variance += (value - mean) * (value - mean);
            fine_variance += (value - blurred) * (value - blurred);
        }
    }
    [fine_variance, total_variance]
}

#[test]
fn ambient_sky_occlusion_follows_existing_weather_conditions() {
    let world = WorldGeometry::default();
    let width = 32usize;
    let height = 32usize;
    // One world's weather at one time spans few independent systems, so the
    // correlation is pooled over a population of seeds.
    let mut occlusion = Vec::new();
    let mut cloud_condition = Vec::new();
    for seed in [SEED, 1, 2, 3, 4, 5, 6, 7] {
        let ambient = render_diagnostic_image_with_seed(
            world,
            seed,
            Vector::ZERO,
            0.0,
            world.height_m() as f32,
            "lighting_ambient_sky_occlusion",
            width as u32,
            height as u32,
        );
        for row in 0..height {
            for column in 0..width {
                let offset = 4 * (row * width + column);
                occlusion.push(
                    (ambient[offset] as f32
                        + ambient[offset + 1] as f32
                        + ambient[offset + 2] as f32)
                        / (3.0 * 255.0),
                );
                let position_m = Vector::new(
                    (column as f32 + 0.5) / width as f32 * (world.width_m() as f32)
                        - 0.5 * (world.width_m() as f32),
                    (0.5 - (row as f32 + 0.5) / height as f32) * (world.height_m() as f32),
                );
                let weather = procedural_world_environment(world, seed, 0, position_m).weather;
                cloud_condition.push(
                    weather
                        .upper_cloudiness
                        .max(0.5 * weather.cloudiness + 0.5 * weather.rain_intensity),
                );
            }
        }
    }

    let correlation = pearson_correlation(&occlusion, &cloud_condition);
    assert!(correlation > 0.20, "{correlation}");
}

#[test]
fn visual_cloud_fields_are_independent_of_view_center_weather() {
    let world = WorldGeometry::default();
    let width = 64usize;
    let height = 16usize;
    let mut differences = Vec::new();
    for diagnostic in ["cloud_cumulus_shadow", "cloud_deck_shadow"] {
        // Pixels show their sea-level positions, to within 0.1 m, from a camera
        // this high, so the overlapping columns show the same sharp shadow rims.
        let render = |center_m| {
            render_controlled_image_at(
                world,
                center_m,
                0.0,
                8_000.0,
                diagnostic,
                width as u32,
                height as u32,
                &[("--camera-height", "100000000")],
            )
        };
        let storm_centered = render(Vector::new(-4_000.0, 0.0));
        let clear_centered = render(Vector::ZERO);
        let mut maximum_difference = 0u8;
        for row in 0..height {
            for storm_column in 8..width {
                let clear_column = storm_column - 8;
                for channel in 0..3 {
                    let storm = storm_centered[4 * (row * width + storm_column) + channel];
                    let clear = clear_centered[4 * (row * width + clear_column) + channel];
                    maximum_difference = maximum_difference.max(storm.abs_diff(clear));
                }
            }
        }
        differences.push((diagnostic, maximum_difference));
    }
    assert!(
        differences.iter().all(|(_, difference)| *difference <= 1),
        "{differences:?}",
    );
}

/// One world's broad atmosphere holds mixed and overcast regions at once, and
/// clear and storm-thick regions over eight clocks a week apart. About a
/// quarter of single worlds hold four clear blocks at a given clock (22 of 96
/// seeded worlds), and 95 of the 96 hold four over the eight clocks.
/// Storm-thick canopy is of ISCCP's thick class, from
/// `THICK_CLOUD_OPTICAL_DEPTH`'s 23 in composition.wgsl, which holds
/// nimbostratus and deep convection (Rossow and Schiffer 1999); 250 of 256
/// clocks of 32 seeded worlds hold such a block.
#[test]
fn broad_atmosphere_emerges_into_distinct_weather_regimes() {
    let world = WorldGeometry::default();
    let width = 128usize;
    let height = 128usize;
    let debug_amount = |image: &[u8], offset: usize| {
        let srgb = image[offset] as f32 / 255.0;
        let linear = if srgb <= 0.040_45 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        };
        ((linear - 0.015) / 0.905).clamp(0.0, 1.0)
    };
    // Mean amounts over 16 by 16 pixel blocks.
    let block_means = |image: &[u8]| {
        let mut means = Vec::new();
        for block_row in 0..8 {
            for block_column in 0..8 {
                let mut sum = 0.0;
                for row in block_row * 16..(block_row + 1) * 16 {
                    for column in block_column * 16..(block_column + 1) * 16 {
                        sum += debug_amount(image, 4 * (row * width + column));
                    }
                }
                means.push(sum / 256.0);
            }
        }
        means
    };
    let cover = block_means(&render_diagnostic_image(
        world,
        "weather_sky_fraction",
        width as u32,
        height as u32,
    ));
    let mixed = cover
        .iter()
        .filter(|cover| **cover > 0.18 && **cover < 0.42)
        .count();
    let overcast = cover.iter().filter(|cover| **cover > 0.68).count();
    let weekly_blocks = |diagnostic: &str, is_counted: fn(f32) -> bool| -> usize {
        (0..8)
            .map(|week| {
                block_means(&render_diagnostic_image_at(
                    world,
                    Vector::ZERO,
                    f64::from(week) * 7.3 * 86_400.0,
                    diagnostic,
                    width as u32,
                    height as u32,
                ))
                .into_iter()
                .filter(|amount| is_counted(*amount))
                .count()
            })
            .sum()
    };
    let clear = weekly_blocks("weather_sky_fraction", |cover| cover < 0.06);
    let storm = weekly_blocks("weather_canopy_optical_thickness", |thickness| {
        thickness > 0.23
    });

    assert!(clear >= 4, "clear blocks {clear}");
    assert!(mixed >= 4, "mixed blocks {mixed}");
    assert!(overcast >= 2, "overcast blocks {overcast}");
    assert!(storm >= 1, "storm blocks {storm}");
}

#[test]
fn deck_coverage_tracks_ambient_sky_fraction() {
    let world = WorldGeometry::default();
    let width = 128usize;
    let height = 128usize;
    for (seed, world_time_seconds) in [(SEED, 1_800.0), (1, 900.0), (0xdead_beef, 3_600.0)] {
        let canopy = render_diagnostic_image_with_seed(
            world,
            seed,
            Vector::ZERO,
            world_time_seconds,
            world.height_m() as f32,
            "cloud_deck_shadow",
            width as u32,
            height as u32,
        );
        let ambient = render_diagnostic_image_with_seed(
            world,
            seed,
            Vector::ZERO,
            world_time_seconds,
            world.height_m() as f32,
            "lighting_ambient_sky_occlusion",
            width as u32,
            height as u32,
        );
        let mut canopy_cover = Vec::new();
        let mut sky_fraction = Vec::new();
        for block_row in 0..8 {
            for block_column in 0..8 {
                let mut occupied = 0.0;
                let mut ambient_sum = 0.0;
                for row in block_row * 16..(block_row + 1) * 16 {
                    for column in block_column * 16..(block_column + 1) * 16 {
                        let offset = 4 * (row * width + column);
                        occupied += f32::from(scalar_debug_amount(&canopy[offset..]) > 0.05);
                        ambient_sum += scalar_debug_amount(&ambient[offset..]);
                    }
                }
                canopy_cover.push(occupied / 256.0);
                sky_fraction.push(ambient_sum / 256.0);
            }
        }

        let correlation = pearson_correlation(&canopy_cover, &sky_fraction);
        let mean_error = canopy_cover
            .iter()
            .zip(&sky_fraction)
            .map(|(cover, target)| (cover - target).abs())
            .sum::<f32>()
            / canopy_cover.len() as f32;
        let target_mean = sky_fraction.iter().sum::<f32>() / sky_fraction.len() as f32;
        let cover_mean = canopy_cover.iter().sum::<f32>() / canopy_cover.len() as f32;
        assert!(
            correlation > 0.75,
            "seed {seed:#x}: correlation {correlation}"
        );
        assert!(
            (cover_mean - target_mean).abs() < 0.05,
            "seed {seed:#x}: cover {cover_mean}, target {target_mean}",
        );
        assert!(mean_error < 0.10, "seed {seed:#x}: mean error {mean_error}");
    }
}

/// A moonless sunset over the sea, with an overcast where the Sun's light on the
/// 4 km around the edge of night crosses the deck.
fn overcast_sunset() -> (Vector, f64) {
    let world = WorldGeometry::default();
    (0..20_000)
        .map(|index: u16| {
            // Multiples of the golden ratio spread the places evenly over the
            // lower latitudes, where the Sun sets steeply.
            let across = f64::from(index) * 0.618_033_988_7;
            let along = f64::from(index) / 20_000.0;
            let position_m = Vector::new(
                ((across.fract() - 0.5) * world.width_m()) as f32,
                ((along * 89.0).fract() as f32 - 0.5) * 0.3 * world.height_m() as f32,
            );
            (position_m, u32::from(index % 360))
        })
        .find_map(|(position_m, day)| {
            let seconds = evening_time_at_sun_z(world, position_m, day, 0.0);
            let sky = celestial_lighting(world_celestial_conditions(world, seconds, position_m));
            let tick = (seconds * TICKS_PER_SECOND as f64) as u64;
            // The Moon's own cloud shadows would remain after sunset.
            let suits = sky.moon_direction[2] < -0.1
                // The parallel beams meet the deck, 3.6 km up, within 600 m of
                // each other, 7.5 km toward the Sun on this small world.
                && (0..=8).all(|step| {
                    let toward_sun = Vector::new(sky.sun_direction[0], sky.sun_direction[1]);
                    let point_m = position_m + (6_800.0 + 250.0 * step as f32) * toward_sun;
                    procedural_weather(world, SEED, tick, point_m).upper_cloudiness > 0.99
                })
                && (-2..=2).all(|step| {
                    let point_m = position_m + Vector::new(1_024.0 * step as f32, 0.0);
                    procedural_terrain_elevation_m(world, SEED, point_m) < -5.0
                });
            suits.then_some((position_m, seconds))
        })
        .expect("the world should have an overcast sunset")
}

/// Under an overcast, the cloud's shadow fades with the direct sunlight it takes
/// from the ground, down to nothing at the edge of night, without a step. The
/// view spans the Sun's last 0.2 radians.
#[test]
fn cloud_shadows_fade_continuously_at_solar_horizon() {
    let (position_m, world_time_seconds) = overcast_sunset();
    let largest = |shadow: &[f32]| shadow.iter().copied().fold(0.0, f32::max);
    let shadow = render_diagnostic_image_with_view_at(
        WorldGeometry::default(),
        position_m,
        world_time_seconds,
        16.0,
        "lighting_cloud_transmittance",
        256,
        1,
    )
    .as_chunks::<4>()
    .0
    .iter()
    .map(|pixel| 1.0 - scalar_debug_amount(pixel))
    .collect::<Vec<_>>();
    let day = largest(&shadow);
    let night = *shadow.last().unwrap();
    let steps = shadow
        .windows(2)
        .map(|pair| (pair[0] - pair[1]).abs())
        .collect::<Vec<_>>();
    assert!(
        day > 0.3 && night < 0.02,
        "the row must cross the edge of night: {shadow:?}"
    );
    assert!(
        largest(&steps) < 0.04 * day,
        "a step of {} in {shadow:?}",
        largest(&steps)
    );
}

/// A grazing beam crosses more cloud, not less, so the share of direct
/// sunlight that reaches the sea under cloud does not jump back up as the Sun
/// sinks toward the horizon.
#[test]
fn sunlight_under_cloud_does_not_brighten_as_the_sun_sinks() {
    let world = WorldGeometry::default();
    let position_m = Vector::ZERO;
    let (size, view_height_m) = (256usize, 4_000.0_f32);
    let cloudy_evenings = (0..80)
        .map(|day| evening_time_at_sun_z(world, position_m, day, 0.10))
        .filter(|&world_time_seconds| {
            let tick = (world_time_seconds * TICKS_PER_SECOND as f64) as u64;
            procedural_world_environment(world, SEED, tick, position_m)
                .weather
                .upper_cloudiness
                > 0.5
        })
        .take(2)
        .collect::<Vec<_>>();
    assert_eq!(cloudy_evenings.len(), 2, "too few cloudy evenings");
    for world_time_seconds in cloudy_evenings {
        let sunlight = |cloud_shadows| {
            render_controlled_image_at(
                world,
                position_m,
                world_time_seconds,
                view_height_m,
                "lighting_surface_sunlight",
                size as u32,
                size as u32,
                &[("--cloud-shadows", cloud_shadows)],
            )
        };
        let light = |image: &[u8], offset: usize| {
            let encoded = srgb_channel_to_linear(image[offset]);
            encoded / (1.0 - encoded)
        };
        let (shadowed, unshadowed) = (sunlight("1"), sunlight("0"));
        // Share of direct sunlight that reaches sea pixels whose sea-level Sun
        // lies between the given heights.
        let transmittance = |low: f32, high: f32| {
            let (mut reaching, mut arriving) = (0.0, 0.0);
            for row in 0..size {
                for column in 0..size {
                    let pixel_m = position_m
                        + view_height_m
                            * Vector::new(
                                (column as f32 + 0.5) / size as f32 - 0.5,
                                0.5 - (row as f32 + 0.5) / size as f32,
                            );
                    let sun_z = celestial_lighting(world_celestial_conditions(
                        world,
                        world_time_seconds,
                        pixel_m,
                    ))
                    .sun_direction[2];
                    if (low..high).contains(&sun_z)
                        && procedural_terrain_elevation_m(world, SEED, pixel_m) < 0.0
                    {
                        let offset = 4 * (row * size + column);
                        reaching += light(&shadowed, offset);
                        arriving += light(&unshadowed, offset);
                    }
                }
            }
            reaching / arriving
        };
        let higher = transmittance(0.11, 0.13);
        let lower = transmittance(0.07, 0.08);
        // Share of the sunlight that cloud removes under the higher Sun which
        // returns under the lower one. Ending the shadows between them returns
        // all of it; the bound leaves room for the cloud pattern's sampling
        // within each band.
        let returned = (lower - higher) / (1.0 - higher);
        assert!(
            returned < 0.5,
            "at {world_time_seconds} s, sunlight under cloud rose from {higher} with the \
             sea-level Sun 0.11 to 0.13 high to {lower} with it 0.07 to 0.08 high",
        );
    }
}

#[test]
fn projected_clouds_can_shadow_locally_clear_ground() {
    let world = WorldGeometry::default();
    let width = 128usize;
    let height = 64usize;
    let world_time_seconds = world_time_for_season_phase(0.5021);
    let sky = render_diagnostic_image_at(
        world,
        Vector::ZERO,
        world_time_seconds,
        "lighting_ambient_sky_occlusion",
        width as u32,
        height as u32,
    );
    let shadow = render_diagnostic_image_at(
        world,
        Vector::ZERO,
        world_time_seconds,
        "lighting_cloud_transmittance",
        width as u32,
        height as u32,
    );
    let shadowed_clear_ground = sky
        .as_chunks::<4>()
        .0
        .iter()
        .zip(shadow.as_chunks::<4>().0.iter())
        .filter(|(sky, shadow)| {
            sky[..3] == scalar_debug_pixel(0.0)[..3] && scalar_debug_amount(*shadow) > 0.05
        })
        .count();

    assert!(
        shadowed_clear_ground > 0,
        "no projected cloud crossed a clear-sky boundary"
    );
}

/// Rain falls from cloud, so hard rain falls in that cloud's shade.
#[test]
fn hard_rain_falls_in_shade() {
    let world = WorldGeometry::default();
    for position_m in [
        Vector::new(7_500.0, 4_500.0),
        Vector::new(-13_500.0, -5_000.0),
        Vector::new(1_000.0, 16_000.0),
    ] {
        let times = (0..8_760)
            .map(|hour| f64::from(hour) * 3_600.0)
            .filter(|&seconds| {
                let sun =
                    celestial_lighting(world_celestial_conditions(world, seconds, position_m))
                        .sun_direction;
                let tick = (seconds * TICKS_PER_SECOND as f64) as u64;
                sun[2] > 0.5
                    && rain_rate_mm_h(
                        procedural_weather(world, SEED, tick, position_m).rain_intensity,
                    ) > 2.0
            })
            .take(24)
            .collect::<Vec<_>>();
        assert!(!times.is_empty(), "no hard rain at {position_m:?}");
        let images = render_images_at_times(
            world,
            position_m,
            &times,
            16.0,
            "lighting_cloud_transmittance",
            1,
            1,
            &[],
        );
        for (seconds, image) in times.iter().zip(images) {
            let transmittance = scalar_debug_amount(&image);
            // The diagnostic reads up to 0.2 in full shade under a Sun this low.
            assert!(
                transmittance < 0.3,
                "{transmittance} of the light passes at {position_m:?}, {seconds} s"
            );
        }
    }
}

/// Over unstable air, convection organises the low cloud that rain falls
/// from into cumulus, so heavy rain over unstable afternoon land keeps its
/// cumulus. The check pools two months of heavy-rain cells, since the pole
/// has no afternoon heating, and in each it counts cumulus shadow only where
/// the rendered rain is as heavy as the selection's, over a view one cumulus
/// wavelength wide so that the gaps between cumulus average out.
#[test]
fn heavily_raining_low_cloud_keeps_its_cumulus() {
    let world = WorldGeometry::default();
    let land = (0..64)
        .flat_map(|y| {
            (0..64).map(move |x| {
                Vector::new(
                    (x as f32 / 64.0 - 0.5) * (world.width_m() as f32),
                    (y as f32 / 64.0 - 0.5) * (world.height_m() as f32),
                )
            })
        })
        .filter(|&position_m| procedural_terrain_elevation_m(world, SEED, position_m) > 0.0)
        .collect::<Vec<_>>();
    let raining = (2..=60)
        .flat_map(|day| {
            land.iter().filter_map(move |&position_m| {
                let afternoon_offset =
                    (0.0417 - f64::from(position_m.x) / world.width_m()).rem_euclid(1.0);
                let world_time_seconds = 86_400.0 * (f64::from(day) + afternoon_offset);
                let tick = (world_time_seconds * TICKS_PER_SECOND as f64) as u64;
                let weather = procedural_world_environment(world, SEED, tick, position_m).weather;
                (weather.rain_intensity >= 0.7 && weather.instability >= 0.9)
                    .then_some((position_m, world_time_seconds))
            })
        })
        .collect::<Vec<_>>();
    assert!(
        !raining.is_empty(),
        "no unstable afternoon land cell rains heavily within 60 days"
    );

    let render = |position_m, world_time_seconds, diagnostic| {
        render_diagnostic_image_with_view_at(
            world,
            position_m,
            world_time_seconds,
            1_200.0,
            diagnostic,
            32,
            32,
        )
    };
    let shaded_shares = raining
        .iter()
        .filter_map(|&(position_m, world_time_seconds)| {
            let shadow = render(position_m, world_time_seconds, "cloud_cumulus_shadow");
            let rain = render(position_m, world_time_seconds, "weather_rain");
            let (mut heavy, mut shaded) = (0, 0);
            for (shadow, rain) in shadow
                .as_chunks::<4>()
                .0
                .iter()
                .zip(rain.as_chunks::<4>().0.iter())
            {
                if scalar_debug_amount(rain) >= 0.7 {
                    heavy += 1;
                    shaded += usize::from(scalar_debug_amount(shadow) > 0.05);
                }
            }
            (heavy >= 64).then(|| shaded as f32 / heavy as f32)
        })
        .collect::<Vec<_>>();

    assert!(
        shaded_shares.iter().any(|share| *share > 0.1),
        "cumulus shadow shares under heavy rain: {shaded_shares:?}"
    );
}

/// A cumulus takes its cover from the weather where the cloud is, so it casts
/// the same shadow along lights from opposite sides. Counts pool over summer
/// afternoons on high-latitude islands, where afternoon cumulus are common, so
/// the check does not hang on any one of them having cumulus.
#[test]
fn cumulus_shadows_follow_the_weather_at_the_cloud() {
    let world = WorldGeometry::default();
    let (mut both, mut either) = (0, 0);
    let mut views = Vec::new();
    for day in 2..=10 {
        for position_m in [
            Vector::new(-18_000.0, -26_000.0),
            Vector::new(-6_000.0, -24_000.0),
        ] {
            let afternoon_offset = (0.0417 - f64::from(position_m.x) / 64_000.0).rem_euclid(1.0);
            views.push((position_m, 86_400.0 * (f64::from(day) + afternoon_offset)));
        }
    }
    for (position_m, world_time_seconds) in views {
        let image = render_diagnostic_image_with_view_at(
            world,
            position_m,
            world_time_seconds,
            8_000.0,
            "cloud_cumulus_along_two_lights",
            128,
            128,
        );
        for pixel in image.as_chunks::<4>().0 {
            let [first, second] = [pixel[0] < 128, pixel[1] < 128];
            both += usize::from(first && second);
            either += usize::from(first || second);
        }
    }
    assert!(
        either > 2_000,
        "island afternoons have little cumulus: {either} px"
    );
    let overlap = both as f64 / either as f64;
    assert!(overlap > 0.75, "shadows overlap {overlap}");
}

/// Cumulus shadows keep the detail of their field, not of the pixel that
/// shows them.
#[test]
fn cumulus_shadows_are_independent_of_pixel_footprint() {
    let world = WorldGeometry::default();
    let view_height_m = 8_000.0;
    let size = 64;
    let partial = island_afternoons()
        .into_iter()
        .find_map(|(position_m, world_time_seconds)| {
            // Pixels show their sea-level positions, to within 0.1 m, from a
            // camera this high.
            let image = render_controlled_image_at(
                world,
                position_m,
                world_time_seconds,
                view_height_m,
                "cloud_cumulus_shadow",
                size,
                size,
                &[("--camera-height", "100000000")],
            );
            let (index, pixel) = image
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
                .min_by_key(|(_, pixel)| pixel[0].abs_diff(128))?;
            let (column, row) = (
                (index % size as usize) as f32,
                (index / size as usize) as f32,
            );
            let half = 0.5 * size as f32;
            let pixel_m = view_height_m / size as f32;
            (pixel[0].abs_diff(128) < 32).then(|| {
                (
                    position_m
                        + Vector::new(
                            (column + 0.5 - half) * pixel_m,
                            (half - row - 0.5) * pixel_m,
                        ),
                    world_time_seconds,
                )
            })
        });
    let (position_m, world_time_seconds) =
        partial.expect("an island afternoon should have a partly shadowed pixel");
    let [near, far] = [1.0, 200.0].map(|view_height_m| {
        render_diagnostic_image_with_view_at(
            world,
            position_m,
            world_time_seconds,
            view_height_m,
            "cloud_cumulus_shadow",
            1,
            1,
        )
    });
    let amount = scalar_debug_amount(&near);
    assert!((0.05..0.95).contains(&amount), "{position_m:?}: {amount}");
    assert_eq!(&near[..3], &far[..3]);
}

/// Afternoon cumulus shade island land. The floor of a tenth is a regression
/// bound below the share these views have with afternoon cumulus, about 0.41,
/// and above the 0.066 left when the thermals lift no air.
#[test]
fn afternoon_cumulus_shade_island_land() {
    let world = WorldGeometry::default();
    let (view_height_m, size) = (8_000.0_f32, 64usize);
    let (mut shaded, mut land) = (0, 0);
    for (position_m, world_time_seconds) in island_afternoons() {
        let image = render_diagnostic_image_with_view_at(
            world,
            position_m,
            world_time_seconds,
            view_height_m,
            "cloud_cumulus_shadow",
            size as u32,
            size as u32,
        );
        for (index, pixel) in image.as_chunks::<4>().0.iter().enumerate() {
            let pixel_m = position_m
                + view_height_m
                    * Vector::new(
                        ((index % size) as f32 + 0.5) / size as f32 - 0.5,
                        0.5 - ((index / size) as f32 + 0.5) / size as f32,
                    );
            if procedural_terrain_elevation_m(world, SEED, pixel_m) > 0.0 {
                land += 1;
                shaded += usize::from(scalar_debug_amount(pixel) > 0.05);
            }
        }
    }
    assert!(land > 1_000, "the views hold little land: {land} px");
    let share = shaded as f64 / land as f64;
    assert!(share > 0.1, "cumulus shade {share} of the islands' land");
}

/// Local mid-afternoons over two islands, at about 30° and 37° south, on three
/// days.
fn island_afternoons() -> Vec<(Vector, f64)> {
    let mut views = Vec::new();
    for day in 2..=4 {
        for position_m in [
            Vector::new(500.0, -13_000.0),
            Vector::new(-17_500.0, -10_500.0),
        ] {
            let afternoon_offset = (0.0417 - f64::from(position_m.x) / 64_000.0).rem_euclid(1.0);
            views.push((position_m, 86_400.0 * (f64::from(day) + afternoon_offset)));
        }
    }
    views
}

#[test]
fn rendered_temperature_gradient_is_spatial_across_world() {
    let world = WorldGeometry::new(80_000.0, 40_000.0).unwrap();
    let gradient = render_diagnostic_image(world, "temperature_gradient", 32, 16);

    assert!(channel_range(&gradient, 0) > 0.08);
    assert!(channel_range(&gradient, 1) > 0.08);
}

fn representative_shore(world: WorldGeometry) -> Vector {
    for x_index in -32..=32 {
        for y_index in -32..=32 {
            let position_m = Vector::new(
                x_index as f32 * (world.width_m() as f32) / 128.0,
                y_index as f32 * (world.height_m() as f32) / 128.0,
            );
            let elevation_m = procedural_terrain_elevation_m(world, SEED, position_m);
            if (-8.0..=8.0).contains(&elevation_m) {
                return position_m;
            }
        }
    }
    panic!("{world:?} should contain a terrain sample within the diagnostic range");
}

fn read_pixel(path: &std::path::Path) -> [u8; 4] {
    let decoder = png::Decoder::new(BufReader::new(fs::File::open(path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut bytes).unwrap();
    bytes[..info.buffer_size()].try_into().unwrap()
}

fn render_diagnostic_pixel(world: WorldGeometry, position_m: Vector, diagnostic: &str) -> [u8; 4] {
    render_diagnostic_image_at(world, position_m, 0.0, diagnostic, 1, 1)
        .try_into()
        .unwrap()
}

/// Positions 2 km apart all over the default world, each with its pixel.
fn render_world_positions(
    world: WorldGeometry,
    world_time_seconds: f64,
    diagnostic: &str,
) -> Vec<(Vector, [u8; 4])> {
    const SIZE: usize = 32;
    // Pixels show their sea-level positions, to within 0.1 m, from a camera
    // this high.
    let image = render_controlled_image_at(
        world,
        Vector::ZERO,
        world_time_seconds,
        world.height_m() as f32,
        diagnostic,
        SIZE as u32,
        SIZE as u32,
        &[("--camera-height", "100000000")],
    );
    let pixel_m = world.height_m() as f32 / SIZE as f32;
    image
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .map(|(index, &pixel)| {
            let position_m = pixel_m
                * Vector::new(
                    (index % SIZE) as f32 + 0.5 - 0.5 * SIZE as f32,
                    0.5 * SIZE as f32 - (index / SIZE) as f32 - 0.5,
                );
            (position_m, pixel)
        })
        .collect()
}

fn render_diagnostic_image(
    world: WorldGeometry,
    diagnostic: &str,
    width: u32,
    height: u32,
) -> Vec<u8> {
    render_diagnostic_image_at(world, Vector::ZERO, 0.0, diagnostic, width, height)
}

fn world_time_for_season_phase(season_phase: f64) -> f64 {
    let epoch_phase =
        world_celestial_conditions(WorldGeometry::default(), 0.0, Vector::ZERO).season_phase;
    (season_phase - f64::from(epoch_phase)).rem_euclid(1.0) * 86_400.0 * 365.0
}

fn render_diagnostic_image_at(
    world: WorldGeometry,
    position_m: Vector,
    world_time_seconds: f64,
    diagnostic: &str,
    width: u32,
    height: u32,
) -> Vec<u8> {
    render_diagnostic_image_with_view_at(
        world,
        position_m,
        world_time_seconds,
        world.height_m() as f32,
        diagnostic,
        width,
        height,
    )
}

fn render_diagnostic_image_with_view_at(
    world: WorldGeometry,
    position_m: Vector,
    world_time_seconds: f64,
    view_height_m: f32,
    diagnostic: &str,
    width: u32,
    height: u32,
) -> Vec<u8> {
    render_diagnostic_image_with_seed(
        world,
        SEED,
        position_m,
        world_time_seconds,
        view_height_m,
        diagnostic,
        width,
        height,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_diagnostic_image_with_seed(
    world: WorldGeometry,
    seed: u64,
    position_m: Vector,
    world_time_seconds: f64,
    view_height_m: f32,
    diagnostic: &str,
    width: u32,
    height: u32,
) -> Vec<u8> {
    // Tests running in parallel may request the same capture.
    static CAPTURES: AtomicUsize = AtomicUsize::new(0);
    let output = std::env::temp_dir().join(format!(
        "pyboat-spatial-surface-{}-{}.png",
        std::process::id(),
        CAPTURES.fetch_add(1, Ordering::Relaxed),
    ));
    let capture = Command::new(env!("CARGO_BIN_EXE_playground-capture"))
        .args([
            "--width",
            &width.to_string(),
            "--height",
            &height.to_string(),
            "--world-width",
            &(world.width_m() as f32).to_string(),
            "--world-height",
            &(world.height_m() as f32).to_string(),
            "--camera-x",
            &position_m.x.to_string(),
            "--camera-y",
            &position_m.y.to_string(),
            "--view-height",
            &view_height_m.to_string(),
            "--seed",
            &seed.to_string(),
            "--world-time",
            &world_time_seconds.to_string(),
            "--diagnostic",
            diagnostic,
            "--output",
            output.to_str().unwrap(),
        ])
        .output()
        .expect("headless spatial surface capture should start");
    assert!(
        capture.status.success(),
        "{}",
        String::from_utf8_lossy(&capture.stderr),
    );
    let bytes = read_image(&output);
    fs::remove_file(&output).unwrap();
    fs::remove_file(output.with_extension("json")).unwrap();
    bytes
}

#[allow(clippy::too_many_arguments)]
fn render_controlled_image_at(
    world: WorldGeometry,
    position_m: Vector,
    world_time_seconds: f64,
    view_height_m: f32,
    diagnostic: &str,
    width: u32,
    height: u32,
    controls: &[(&str, &str)],
) -> Vec<u8> {
    render_images_at_times(
        world,
        position_m,
        &[world_time_seconds],
        view_height_m,
        diagnostic,
        width,
        height,
        controls,
    )
    .remove(0)
}

/// One picture for each of `times`, all from one run of the capture program.
#[allow(clippy::too_many_arguments)]
fn render_images_at_times(
    world: WorldGeometry,
    position_m: Vector,
    times: &[f64],
    view_height_m: f32,
    diagnostic: &str,
    width: u32,
    height: u32,
    controls: &[(&str, &str)],
) -> Vec<Vec<u8>> {
    // Tests running in parallel may request the same capture.
    static CAPTURES: AtomicUsize = AtomicUsize::new(0);
    let output = std::env::temp_dir().join(format!(
        "pyboat-controlled-{}-{}.png",
        std::process::id(),
        CAPTURES.fetch_add(1, Ordering::Relaxed),
    ));
    let mut capture = Command::new(env!("CARGO_BIN_EXE_playground-capture"));
    capture.args([
        "--width",
        &width.to_string(),
        "--height",
        &height.to_string(),
        "--world-width",
        &(world.width_m() as f32).to_string(),
        "--world-height",
        &(world.height_m() as f32).to_string(),
        "--camera-x",
        &position_m.x.to_string(),
        "--camera-y",
        &position_m.y.to_string(),
        "--view-height",
        &view_height_m.to_string(),
        "--seed",
        &SEED.to_string(),
        "--world-time",
        &times[0].to_string(),
        "--diagnostic",
        diagnostic,
        "--output",
        output.to_str().unwrap(),
    ]);
    for world_time_seconds in &times[1..] {
        capture.args(["--also-at", &world_time_seconds.to_string()]);
    }
    for (option, value) in controls {
        capture.arg(option);
        if !value.is_empty() {
            capture.arg(value);
        }
    }
    let capture = capture
        .output()
        .expect("headless controlled capture should start");
    assert!(
        capture.status.success(),
        "{}",
        String::from_utf8_lossy(&capture.stderr),
    );
    (0..times.len())
        .map(|number| {
            let path = if number == 0 {
                output.clone()
            } else {
                output.with_extension(format!("{number}.png"))
            };
            let bytes = read_image(&path);
            fs::remove_file(&path).unwrap();
            fs::remove_file(path.with_extension("json")).unwrap();
            bytes
        })
        .collect()
}

fn read_image(path: &std::path::Path) -> Vec<u8> {
    let decoder = png::Decoder::new(BufReader::new(fs::File::open(path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut bytes).unwrap();
    bytes.truncate(info.buffer_size());
    bytes
}

fn mean_channel(bytes: &[u8], width: usize, rows: std::ops::Range<usize>, channel: usize) -> f32 {
    let mut sum = 0.0;
    let mut count = 0;
    for row in rows {
        for column in 0..width {
            let offset = 4 * (row * width + column);
            sum += bytes[offset + channel] as f32 / 255.0;
            count += 1;
        }
    }
    sum / count as f32
}

fn column_luminance_range(bytes: &[u8], width: usize, height: usize) -> f32 {
    let columns: Vec<_> = (0..width)
        .map(|column| {
            (0..height)
                .map(|row| {
                    let offset = 4 * (row * width + column);
                    (bytes[offset] as f32 + bytes[offset + 1] as f32 + bytes[offset + 2] as f32)
                        / (3.0 * 255.0)
                })
                .sum::<f32>()
                / height as f32
        })
        .collect();
    columns.iter().copied().fold(f32::NEG_INFINITY, f32::max)
        - columns.iter().copied().fold(f32::INFINITY, f32::min)
}

fn pearson_correlation(left: &[f32], right: &[f32]) -> f32 {
    let left_mean = left.iter().sum::<f32>() / left.len() as f32;
    let right_mean = right.iter().sum::<f32>() / right.len() as f32;
    let mut covariance = 0.0;
    let mut left_variance = 0.0;
    let mut right_variance = 0.0;
    for (&left, &right) in left.iter().zip(right) {
        let centered_left = left - left_mean;
        let centered_right = right - right_mean;
        covariance += centered_left * centered_right;
        left_variance += centered_left * centered_left;
        right_variance += centered_right * centered_right;
    }
    covariance / (left_variance * right_variance).sqrt()
}

fn channel_range(bytes: &[u8], channel: usize) -> f32 {
    let minimum = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| pixel[channel])
        .min()
        .unwrap();
    let maximum = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| pixel[channel])
        .max()
        .unwrap();
    f32::from(maximum - minimum) / 255.0
}

// Relative change of linear light across one 8-bit step of a pixel's green
// channel, which carries most of its luminance.
fn green_step(pixel: &[u8]) -> f32 {
    srgb_channel_to_linear(pixel[1].saturating_add(1)) / srgb_channel_to_linear(pixel[1].max(1))
        - 1.0
}

fn srgb_channel_to_linear(channel: u8) -> f32 {
    let srgb = f32::from(channel) / 255.0;
    if srgb <= 0.040_45 {
        srgb / 12.92
    } else {
        ((srgb + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_channel_byte(linear: f32) -> u8 {
    let srgb = if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (255.0 * srgb.clamp(0.0, 1.0)).round() as u8
}

fn linear_luminance(pixel: &[u8]) -> f32 {
    0.2126 * srgb_channel_to_linear(pixel[0])
        + 0.7152 * srgb_channel_to_linear(pixel[1])
        + 0.0722 * srgb_channel_to_linear(pixel[2])
}

fn mean_linear_luminance(image: &[u8]) -> f32 {
    image
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| linear_luminance(pixel))
        .sum::<f32>()
        / (image.len() / 4) as f32
}

fn assert_rgb_close(left: &[u8], right: &[u8], tolerance: u8) {
    for channel in 0..3 {
        assert!(
            left[channel].abs_diff(right[channel]) <= tolerance,
            "{left:?} != {right:?}",
        );
    }
}

fn scalar_debug_amount(pixel: &[u8]) -> f32 {
    let srgb = pixel[0] as f32 / 255.0;
    let linear = if srgb <= 0.040_45 {
        srgb / 12.92
    } else {
        ((srgb + 0.055) / 1.055).powf(2.4)
    };
    ((linear - 0.015) / 0.905).clamp(0.0, 1.0)
}

fn signed_debug_pixel(value: f32) -> [u8; 4] {
    let amount = value.clamp(-1.0, 1.0);
    let dark = [0.07, 0.10, 0.14];
    let target = if amount >= 0.0 {
        [0.92, 0.52, 0.16]
    } else {
        [0.15, 0.52, 0.86]
    };
    let magnitude = amount.abs();
    let mut pixel = [0, 0, 0, 255];
    for channel in 0..3 {
        let linear = dark[channel] + magnitude * (target[channel] - dark[channel]);
        let srgb = if linear <= 0.003_130_8 {
            12.92 * linear
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        pixel[channel] = (255.0 * srgb).round() as u8;
    }
    pixel
}

fn scalar_debug_pixel(value: f32) -> [u8; 4] {
    let amount = value.clamp(0.0, 1.0);
    let dark = [0.015, 0.025, 0.035];
    let target = [0.92, 0.96, 0.94];
    let mut pixel = [0, 0, 0, 255];
    for channel in 0..3 {
        let linear = dark[channel] + amount * (target[channel] - dark[channel]);
        let srgb = if linear <= 0.003_130_8 {
            12.92 * linear
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        pixel[channel] = (255.0 * srgb).round() as u8;
    }
    pixel
}
