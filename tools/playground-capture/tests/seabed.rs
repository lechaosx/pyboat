//! The seabed's mobility follows the wind climate's waves, and the sediment
//! they stir from it follows the bed's cover, the waves' stress on it and
//! what it holds. The shore's rock covers follow the tide and the waves.
//! Kelp grows where its bed suits it, sways by the surface water's
//! excursion and shades the bed where the refracted beam crossed it.
//! The view refracted through the waves moves sand ripples by their phase.
//! The year's rain that greens or dries the land follows the weather's.

use std::{
    fs,
    io::BufReader,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

use rapier2d_f64::glamx::Vec2 as Vector;
use simulation::WorldGeometry;

fn capture_rgba(name: &str, arguments: &[&str]) -> Vec<u8> {
    // Tests running in parallel may capture the same view.
    static CAPTURES: AtomicUsize = AtomicUsize::new(0);
    let output = std::env::temp_dir().join(format!(
        "pyboat-seabed-{}-{}-{name}.png",
        std::process::id(),
        CAPTURES.fetch_add(1, Ordering::Relaxed),
    ));
    let capture = Command::new(env!("CARGO_BIN_EXE_playground-capture"))
        .args(arguments)
        .arg("--output")
        .arg(&output)
        .output()
        .expect("headless capture should start");
    assert!(
        capture.status.success(),
        "{}",
        String::from_utf8_lossy(&capture.stderr),
    );
    let decoder = png::Decoder::new(BufReader::new(fs::File::open(&output).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgba).unwrap();
    rgba.truncate(info.buffer_size());
    fs::remove_file(&output).unwrap();
    fs::remove_file(output.with_extension("json")).unwrap();
    rgba
}

/// Each pixel of a diagnostic that writes a 16-bit number, its high byte in
/// red and its low in green, by rows.
fn sixteen_bit_pixels(diagnostic: &str, width: usize, height: usize) -> Vec<Vec<f64>> {
    let rgba = capture_rgba(
        diagnostic,
        &[
            "--diagnostic",
            diagnostic,
            "--width",
            &width.to_string(),
            "--height",
            &height.to_string(),
        ],
    );
    let pixels = rgba.as_chunks::<4>().0;
    (0..height)
        .map(|row| {
            (0..width)
                .map(|column| {
                    let pixel = pixels[row * width + column];
                    f64::from(u32::from(pixel[0]) * 256 + u32::from(pixel[1]))
                })
                .collect()
        })
        .collect()
}

const MOBILITY_COLUMNS: usize = 161;

fn seabed_mobility() -> Vec<Vec<f64>> {
    sixteen_bit_pixels("lighting_seabed_mobility", MOBILITY_COLUMNS, 5)
}

/// The table of the seabed's mobility holds what the wave functions give over
/// the wind climate: within 0.002 at its depths, the integration's and
/// precision's spread, and within 0.01 between them. On failure it prints the
/// table afresh.
#[test]
fn the_seabed_mobility_table_follows_the_wave_climate() {
    let rows = seabed_mobility();
    let share = |row: usize, column: usize| rows[row][column] / 65535.0;
    let mut worst = 0.0_f64;
    let mut failures = Vec::new();
    for (grain, table_row) in [("sand", 0), ("fine sediment", 2)] {
        for column in 0..MOBILITY_COLUMNS {
            let (table, integrated) = (share(table_row, column), share(table_row + 1, column));
            let bound = if column % 2 == 0 { 0.002 } else { 0.01 };
            worst = worst.max((table - integrated).abs() / bound);
            if (table - integrated).abs() > bound {
                let depth_m = 2.0_f64.powf(column as f64 / 16.0 - 2.0);
                failures.push(format!(
                    "{grain} at {depth_m:.3} m: table {table:.5}, integrated {integrated:.5}"
                ));
            }
        }
    }
    let table: Vec<String> = (0..MOBILITY_COLUMNS)
        .step_by(2)
        .map(|column| {
            format!(
                "vec2<f32>({:.5}, {:.5}),",
                share(1, column),
                share(3, column)
            )
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{}\n\nregenerated SEABED_MOBILITY:\n{}",
        failures.join("\n"),
        table
            .chunks(3)
            .map(|line| format!("    {}", line.join(" ")))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    assert!(worst <= 1.0);
}

/// The table of wave ripples on sand holds what the ripple fits give over
/// the wind climate's rippling seas: their length, height and seas' peak
/// wavelength within 0.5% at its depths, the diagnostic's and the
/// integration's precision, and within 15% between them, the interpolation's
/// error below 1 m, where the seas that leave ripples change fastest with
/// depth. On failure it prints the table afresh.
#[test]
fn the_sand_ripple_table_follows_the_wave_climate() {
    let rows = sixteen_bit_pixels("lighting_sand_ripples", MOBILITY_COLUMNS, 6);
    let scales = [1e5, 1e5, 1e1];
    let value = |row: usize, column: usize| rows[row][column] / scales[row / 2];
    let mut failures = Vec::new();
    for (quantity, table_row) in [("length", 0), ("height", 2), ("peak wavelength", 4)] {
        for column in 0..MOBILITY_COLUMNS {
            let (table, integrated) = (value(table_row, column), value(table_row + 1, column));
            let bound = if column % 2 == 0 { 0.005 } else { 0.15 };
            if (table - integrated).abs() > bound * integrated + 1.0 / scales[table_row / 2] {
                let depth_m = 2.0_f64.powf(column as f64 / 16.0 - 2.0);
                failures.push(format!(
                    "{quantity} at {depth_m:.3} m: table {table:.5}, integrated {integrated:.5}"
                ));
            }
        }
    }
    let table: Vec<String> = (0..MOBILITY_COLUMNS)
        .step_by(2)
        .map(|column| {
            format!(
                "vec3<f32>({:.5}, {:.5}, {:.1}),",
                value(1, column),
                value(3, column),
                value(5, column),
            )
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{}\n\nregenerated SAND_RIPPLES:\n{}",
        failures.join("\n"),
        table
            .chunks(3)
            .map(|line| format!("    {}", line.join(" ")))
            .collect::<Vec<_>>()
            .join("\n"),
    );
}

/// Sand 4 m beneath water carries ripples of the table's length λ and
/// height η: over 4096 places, a lattice of 1 cm resolves slopes of
/// root-mean-square πη / (√2 λ) times the sand cover, within the sampling's
/// 3%, that average out to within 5% of it and lie along one storm direction
/// on the level bed, all but 5% of their variance; a lattice of 1 m leaves
/// that slope unresolved instead.
/// Rock 4 m down and beach sand beyond the tide's reach carry none.
#[test]
fn sand_beneath_water_carries_the_ripples_of_the_table() {
    let rows = sixteen_bit_pixels("lighting_sand_ripple_relief", 4096, 6);
    let table = sixteen_bit_pixels("lighting_sand_ripples", MOBILITY_COLUMNS, 6);
    // Column 64 falls on the table's depth of 4 m.
    let (length_m, height_m) = (table[0][64] / 1e5, table[2][64] / 1e5);
    let cover = rows[5][0] / 65535.0;
    let expected = cover * std::f64::consts::PI * height_m / (std::f64::consts::SQRT_2 * length_m);
    let gradients: Vec<[f64; 2]> = (0..4096)
        .map(|column| [0, 1].map(|row| rows[row][column] / 32768.0 - 1.0))
        .collect();
    let count = gradients.len() as f64;
    let mean = [0, 1].map(|axis| gradients.iter().map(|g| g[axis]).sum::<f64>() / count);
    let [xx, yy, xy] = [(0, 0), (1, 1), (0, 1)]
        .map(|(a, b)| gradients.iter().map(|g| g[a] * g[b]).sum::<f64>() / count);
    let root_mean_square = (xx + yy).sqrt();
    assert!(
        cover > 0.0 && (root_mean_square / expected - 1.0).abs() <= 0.03,
        "resolved slope {root_mean_square}, expected {expected} for sand cover {cover}",
    );
    assert!(
        mean[0].hypot(mean[1]) <= 0.05 * expected,
        "mean ripple gradient {mean:?} against slope {expected}",
    );
    // The smaller eigenvalue of the slopes' covariance, across the storm
    // direction: crests that wander or fork tilt little of it there.
    let across = 0.5 * (xx + yy) - (0.25 * (xx - yy).powi(2) + xy * xy).sqrt();
    assert!(
        across <= 0.05 * (xx + yy),
        "slope variance {across} across the storm direction of {}",
        xx + yy,
    );
    let unresolved = rows[2][0] / 65535.0;
    assert!(
        (unresolved / expected - 1.0).abs() <= 0.005,
        "unresolved slope {unresolved}, expected {expected}",
    );
    for (row, bed) in [(3, "rock 4 m down"), (4, "beach sand 2 m up")] {
        assert!(
            rows[row].iter().all(|&slope| slope == 0.0),
            "{bed} carries ripple slope {:?}",
            rows[row].iter().copied().fold(0.0, f64::max) / 65535.0,
        );
    }
}

/// Ripple crests turn continuously with the bed: as the broad bed's slope
/// turns through a full turn in steps of half a degree, 3 m down on a slope of
/// 0.02 and 8 m down on 0.005, the crests' axis turns by no more than three
/// steps between neighbours, through the storm running along the contours. On
/// a level bed, 8 m down on a slope of 0.0001, it keeps the storm direction
/// within 5° whichever way the slope faces, the few degrees Snell's law turns
/// waves running nearly along such contours.
#[test]
fn ripple_crests_turn_continuously_with_the_bed() {
    let rows = sixteen_bit_pixels("lighting_sand_ripple_direction", 720, 3);
    let step = std::f64::consts::TAU / 720.0;
    let axes: Vec<Vec<f64>> = rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|&units| units / 65535.0 * std::f64::consts::PI)
                .collect()
        })
        .collect();
    // The turn from one axis to another, within a quarter turn either way.
    let turn = |from: f64, to: f64| {
        (to - from + std::f64::consts::FRAC_PI_2).rem_euclid(std::f64::consts::PI)
            - std::f64::consts::FRAC_PI_2
    };
    for (row, bed) in axes[..2].iter().zip(["3 m down", "8 m down"]) {
        for column in 0..row.len() {
            let turned = turn(row[column], row[(column + 1) % row.len()]);
            assert!(
                turned.abs() <= 3.0 * step,
                "{bed}: crest axis turns {:.1}° as the slope turns past {:.1}°",
                turned.to_degrees(),
                (column as f64 * step).to_degrees(),
            );
        }
    }
    let level = &axes[2];
    for (column, &axis) in level.iter().enumerate() {
        let turned = turn(level[0], axis);
        assert!(
            turned.abs() <= 5.0_f64.to_radians(),
            "level bed: crest axis {:.1}° off the storm's as the slope faces {:.1}°",
            turned.to_degrees(),
            (column as f64 * step).to_degrees(),
        );
    }
}

/// The wavenumber times depth of waves whose deep-water wavenumber is `k0`
/// over water `depth_m` deep, solving the dispersion relation of linear wave
/// theory, kh tanh(kh) = k0 h, by Newton's method.
fn shallow_wavenumber_depth(k0: f64, depth_m: f64) -> f64 {
    let deep = k0 * depth_m;
    let mut kh = deep.max(deep.sqrt());
    for _ in 0..50 {
        let tanh = kh.tanh();
        kh -= (kh * tanh - deep) / (tanh + kh / kh.cosh().powi(2));
    }
    kh
}

/// Komar and Miller's threshold moves 0.25 mm quartz sand at 0.176 m/s under
/// 6 s waves. The orbital speed at the bed follows linear wave theory under a
/// 4 m sea peaking at Pierson and Moskowitz's wavelength for 15 m/s, 2π U² /
/// (0.769 g), within the 7% that Eckart's 5% in kh gives sinh(kh) there.
#[test]
fn waves_move_the_bed_as_linear_wave_theory_and_komar_and_miller_give() {
    let row = &seabed_mobility()[4];
    let threshold_m_s = row[0] / 1e4;
    assert!(
        (threshold_m_s - 0.1762).abs() <= 5e-4,
        "sand threshold {threshold_m_s} m/s at 6 s"
    );
    let gravity = 9.81;
    let k0 = 0.769 * gravity / (15.0_f64 * 15.0);
    let period_s = std::f64::consts::TAU / (k0 * gravity).sqrt();
    for (depth_m, rendered) in [(20.0, row[1] / 1e4), (30.0, row[2] / 1e4)] {
        let expected =
            std::f64::consts::PI * 4.0 / (period_s * shallow_wavenumber_depth(k0, depth_m).sinh());
        assert!(
            (rendered / expected - 1.0).abs() <= 0.07,
            "{depth_m} m down: {rendered} m/s, linear wave theory {expected} m/s",
        );
    }
}

/// The wind climate's median, 90th and 99th percentiles lie within 5% of
/// those of the game's resolved surface wind, sampled at 20 000 places and
/// times over a year.
#[test]
fn the_wind_climate_matches_the_games_wind() {
    let world = WorldGeometry::default();
    let (width_m, height_m) = (world.width_m(), world.height_m());
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut unit = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1_u64 << 53) as f64
    };
    let mut speeds: Vec<f32> = (0..20_000)
        .map(|_| {
            let position_m = Vector::new(
                (unit() * width_m) as f32,
                ((unit() - 0.5) * height_m) as f32,
            );
            let tick = (unit() * 365.0 * 86_400.0 * 60.0) as u64;
            game::procedural_weather(world, 0x5eed, tick, position_m)
                .wind_velocity_m_s
                .length()
        })
        .collect();
    speeds.sort_by(f32::total_cmp);
    let climate = &seabed_mobility()[4][3..6];
    for (quantile, shipped) in [0.5, 0.9, 0.99].into_iter().zip(climate) {
        let sampled = f64::from(speeds[(quantile * (speeds.len() - 1) as f64) as usize]);
        let shipped = shipped / 1e3;
        assert!(
            (shipped / sampled - 1.0).abs() <= 0.05,
            "quantile {quantile}: climate {shipped} m/s, game {sampled} m/s",
        );
    }
}

/// The shaders' year of rain by latitude lies within 15% of the game's
/// weather's, averaged over 100 000 places, times and worlds at each latitude,
/// whose means scatter by about 4%.
#[test]
fn the_years_rain_matches_the_games_weather() {
    let world = WorldGeometry::default();
    let shipped = &sixteen_bit_pixels("lighting_annual_rain", 10, 1)[0];
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut unit = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1_u64 << 53) as f64
    };
    let samples = 100_000;
    let measured: Vec<f64> = (0..10)
        .map(|knot| {
            let latitude_m = f64::from(knot) / 18.0 * world.height_m();
            let rain_mm_h: f64 = (0..samples)
                .map(|sample| {
                    let hemisphere = if sample % 2 == 0 { 1.0 } else { -1.0 };
                    let position_m = Vector::new(
                        (unit() * world.width_m()) as f32,
                        (hemisphere * latitude_m) as f32,
                    );
                    let tick = (unit() * 365.0 * 86_400.0 * 60.0) as u64;
                    let weather = game::procedural_weather(world, sample % 20, tick, position_m);
                    f64::from(game::rain_rate_mm_h(weather.rain_intensity))
                })
                .sum();
            rain_mm_h / samples as f64 * 365.0 * 24.0
        })
        .collect();
    assert!(
        shipped
            .iter()
            .zip(&measured)
            .all(|(shipped, measured)| (shipped / measured - 1.0).abs() <= 0.15),
        "shipped {shipped:?}, measured {measured:.0?}",
    );
}

fn srgb_channel_to_linear(channel: u8) -> f64 {
    let srgb = f64::from(channel) / 255.0;
    if srgb <= 0.040_45 {
        srgb / 12.92
    } else {
        ((srgb + 0.055) / 1.055).powf(2.4)
    }
}

/// Sand cover by `lighting_seabed_sand_cover`, by rows of `width` columns.
fn sand_cover(width: usize, height: usize) -> Vec<f64> {
    let rgba = capture_rgba(
        "sand-cover",
        &[
            "--diagnostic",
            "lighting_seabed_sand_cover",
            "--width",
            &width.to_string(),
            "--height",
            &height.to_string(),
        ],
    );
    rgba.as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| srgb_channel_to_linear(pixel[0]))
        .collect()
}

/// Below the beach, sand covers the bed in proportion to the beach's
/// sediment against the share of time the waves move it: level ground
/// without coastal rock, from 0.1 m above mean sea level to 40 m below, keeps
/// at least the beach's sand all the way down, gains more with depth as the
/// waves move it less often, unless the beach is all sand, and holds none
/// where the coastal geology holds no beach sediment. The bounds allow the
/// diagnostic's eight-bit steps.
#[test]
fn sand_covers_the_bed_below_the_beach_as_the_waves_leave_it() {
    let (width, height) = (401, 4);
    let pixels = sand_cover(width, height);
    let step = 2.0 / 255.0;
    for (row, amount) in [0.05, 0.2, 0.3, 0.5].into_iter().enumerate() {
        let cover: Vec<f64> = (0..width)
            .map(|column| pixels[row * width + column])
            .collect();
        let elevation_m = |column: usize| 0.1 - 0.1 * column as f64;
        if amount < 0.08 {
            assert!(
                cover.iter().all(|&share| share == 0.0),
                "coastal sediment {amount}: sand cover {cover:?}"
            );
            continue;
        }
        // Half a metre below mean sea level lies within each beach.
        let beach_column = 6;
        let beach = cover[beach_column];
        for column in beach_column + 1..width {
            assert!(
                cover[column] >= cover[column - 1] - step,
                "coastal sediment {amount}: sand cover {} at {} m above {} at {} m",
                cover[column - 1],
                elevation_m(column - 1),
                cover[column],
                elevation_m(column),
            );
        }
        assert!(
            cover[width - 1] > (beach + step).min(1.0 - step),
            "coastal sediment {amount}: sand cover {} 40 m down, the beach's {beach}",
            cover[width - 1],
        );
    }
}

/// Sand thins out as the bed below the beach steepens: from 5 m down to 40 m,
/// it covers a slope of 0.3 as it does level ground, less of a slope of 0.5,
/// and none of a slope of 0.75, steeper than the 30-35° sands rest at. The
/// bounds allow the diagnostic's eight-bit steps.
#[test]
fn sand_thins_out_as_the_bed_steepens() {
    let width = 401;
    let cover = sand_cover(width, 7);
    for column in 51..width {
        let depth_m = 0.1 * column as f64 - 0.1;
        let (level, gentle, middling, steep) = (
            cover[2 * width + column],
            cover[4 * width + column],
            cover[5 * width + column],
            cover[6 * width + column],
        );
        assert!(
            (gentle - level).abs() <= 2.0 / 255.0,
            "{depth_m} m down: sand cover {gentle} on a slope of 0.3, {level} level",
        );
        assert!(
            middling > 0.0 && middling < gentle - 2.0 / 255.0,
            "{depth_m} m down: sand cover {middling} on a slope of 0.5, {gentle} on one of 0.3",
        );
        assert_eq!(
            steep, 0.0,
            "{depth_m} m down: sand cover on a slope of 0.75"
        );
    }
}

/// Fine sediment by `lighting_stirred_sediment`: its named cases in g/m³,
/// then what a bed of fine sediment alone gives the column above it in g/m²,
/// by wind and depth.
fn stirred_sediment() -> (Vec<f64>, Vec<Vec<f64>>) {
    let mut rows = sixteen_bit_pixels("lighting_stirred_sediment", 16, 9);
    let cases = rows
        .remove(0)
        .into_iter()
        .map(|units| units / 100.0)
        .collect();
    let columns = rows
        .into_iter()
        .map(|row| row.into_iter().map(|units| units / 10.0).collect())
        .collect();
    (cases, columns)
}

/// Clear sandy coasts hold little: under the wind climate's median wind a
/// bed all sand 5 m deep holds 1-2 g/m³, as the fringing reefs of Magnetic
/// Island do (Waterhouse et al. 2021), and beds 2 to 10 m deep hold some but
/// no more than Cleveland Bay's fair-weather background of under 5 g/m³
/// (Larcombe et al. 1995), as Jones et al. (2021, Front. Mar. Sci. 8, 727206)
/// cite them. The ceiling takes a 10% margin, 5.5 g/m³: the availability
/// calibrated at 5 m gives a bed 10 m deep 4.55 g/m³. Under 2.9 m/s they hold
/// no more than 2 g/m³.
#[test]
fn sandy_coasts_hold_what_clear_coasts_measure() {
    let (cases, _) = stirred_sediment();
    let median = &cases[0..5];
    assert!(
        (1.0..=2.0).contains(&median[2]),
        "5 m of sand under the median wind: {} g/m³",
        median[2]
    );
    for (depth_m, &load) in [2, 3, 5, 7, 10].iter().zip(median) {
        assert!(
            load > 0.0 && load <= 5.5,
            "{depth_m} m of sand under the median wind: {load} g/m³"
        );
    }
    for (depth_m, &load) in [2, 3, 5, 7, 10].iter().zip(&cases[5..10]) {
        assert!(
            load <= 2.0,
            "{depth_m} m of sand under 2.9 m/s: {load} g/m³"
        );
    }
}

/// Waves stressing a bed of fine sediment alone 3 m down by 0.3 Pa hold
/// 10-100 g/m³, as Tampa Bay's storms raise it from about 10 to over 40 g/m³
/// (Sheng et al. 1995, as Green and Coco 2014 cite it).
#[test]
fn a_muddy_bed_holds_what_shallow_bays_measure() {
    let (cases, _) = stirred_sediment();
    assert!(
        (10.0..=100.0).contains(&cases[10]),
        "fine sediment 3 m down under 0.3 Pa: {} g/m³",
        cases[10]
    );
}

/// A storm stirs tens of g/m³ from a bed of fine sediment alone 20 m down, as
/// a storm raised the Gulf of Lion's inner shelf, 26 m deep, to 70 g/m³ half
/// a metre above the bed (Ferré et al. 2005, Cont. Shelf Res. 25). The median
/// wind's fully developed sea moves that bed just past fine sediment's
/// threshold, so it stirs no more than the fair-weather ceiling of clear
/// coasts, 5.5 g/m³. Open ocean and bare rock hold none even in a storm. Nor
/// does the upper water over sand 80 m deep under 18 m/s, whose waves move that
/// bed: a plume over a bed 70 m deep topped 30 m in two hurricanes (Dickey et
/// al. 1998, Geophys. Res. Lett. 25).
#[test]
fn storms_stir_muddy_shelves_but_not_open_ocean_or_rock() {
    let (cases, _) = stirred_sediment();
    assert!(
        cases[11] >= 10.0,
        "fine sediment 20 m down in a storm: {} g/m³",
        cases[11]
    );
    assert!(
        cases[12] <= 5.5,
        "fine sediment 20 m down under the median wind: {} g/m³",
        cases[12]
    );
    assert_eq!(cases[13], 0.0, "sand 10 km down in a storm");
    assert_eq!(cases[14], 0.0, "bare rock 5 m down in a storm");
    assert_eq!(cases[15], 0.0, "sand 80 m down in a gale");
}

/// Waves lift no more than the bed holds, 500 g/m² of fine sediment, the
/// York River's at the 0.6 Pa top of its measured stresses (Dickhudt et al.
/// 2009), at any wind or depth; and none where they leave the bed below its
/// threshold, as calm water 2 m deep and more.
#[test]
fn waves_lift_no_more_than_the_bed_holds() {
    let (_, columns) = stirred_sediment();
    for (wind_m_s, row) in [0, 3, 6, 9, 12, 15, 20, 25].iter().zip(&columns) {
        for (column, &lifted) in row.iter().enumerate() {
            let depth_m = 2.0_f64.powf(column as f64 / 2.0 - 1.0);
            assert!(
                lifted <= 500.05,
                "{lifted} g/m² from {depth_m} m down under {wind_m_s} m/s"
            );
            if *wind_m_s == 0 && depth_m >= 2.0 {
                assert_eq!(lifted, 0.0, "calm water {depth_m} m deep");
            }
        }
    }
}

/// Under the median wind, sandy shallows 2-5 m deep stay clear enough to
/// show their bed: the sediment the waves stir there leaves at least half of
/// the light a bright sand bed adds through clear seawater. Shallows milky
/// enough to hide their bed would fail it.
#[test]
fn the_median_wind_leaves_sandy_shallows_showing_their_bed() {
    let rgba = capture_rgba(
        "stirred-shallows",
        &[
            "--diagnostic",
            "lighting_stirred_shallows",
            "--width",
            "3",
            "--height",
            "1",
        ],
    );
    let pixels = rgba.as_chunks::<4>().0;
    for (column, depth_m) in [2.0, 3.0, 5.0].into_iter().enumerate() {
        let share = srgb_channel_to_linear(pixels[column][0]);
        assert!(
            share >= 0.5,
            "sand {depth_m} m deep keeps {share} of the light it adds through clear water",
        );
    }
}

/// The wavelength each band takes its optics at.
const BAND_WAVELENGTHS_NM: [f64; 8] = [437.8, 478.0, 501.8, 531.2, 565.9, 589.8, 615.8, 665.3];

/// Stirred sediment absorbs as the colour of its bed implies, by
/// Kubelka and Munk's a / b_b = (1 - w)² / 2w: a 30% grey bed's sediment
/// absorbs alike in every band, within the diagnostic's 3%; and a bed of
/// Babin et al.'s mineral colour gives their mineral sediment's absorption
/// per unit of backscattering, 0.041 e^(-0.0123 (λ - 443 nm)) over
/// 0.010 (555 nm / λ)^0.5, within 30% in each band. The 30% covers two
/// modelled steps between the colour and the bands, projecting three colour
/// channels onto eight bands and immersing the bed, which together leave the
/// red bands up to 27% low.
#[test]
fn stirred_sediment_absorbs_as_the_bed_it_came_from() {
    let rgba = capture_rgba(
        "sediment-optics",
        &[
            "--diagnostic",
            "lighting_sediment_optics",
            "--width",
            "8",
            "--height",
            "2",
        ],
    );
    let pixels = rgba.as_chunks::<4>().0;
    let ratio = |index: usize| {
        let encoded = srgb_channel_to_linear(pixels[index][0]);
        encoded / (1.0 - encoded)
    };
    let grey: Vec<f64> = (8..16).map(ratio).collect();
    for &band in &grey {
        assert!(
            (band / grey[0] - 1.0).abs() <= 0.03,
            "grey bed's sediment by band {grey:?}"
        );
    }
    for (band, wavelength_nm) in BAND_WAVELENGTHS_NM.into_iter().enumerate() {
        let babin = 0.041 * (-0.0123 * (wavelength_nm - 443.0)).exp()
            / (0.010 * (555.0 / wavelength_nm).sqrt());
        let rendered = ratio(band);
        assert!(
            (rendered / babin - 1.0).abs() <= 0.3,
            "band at {wavelength_nm} nm: {rendered}, Babin {babin}"
        );
    }
}

/// The wind climate's mean sea holds the climate's mean significant height
/// within 2%, so its root-mean-square wind stands for the climate's seas,
/// whose heights grow nearly as the wind's square.
#[test]
fn the_mean_sea_holds_the_wind_climates_mean_height() {
    let heights = &sixteen_bit_pixels("lighting_mean_sea", 2, 1)[0];
    let (mean_sea_mm, climate_mm) = (heights[0], heights[1]);
    assert!(
        (mean_sea_mm / climate_mm - 1.0).abs() <= 0.02,
        "mean sea {mean_sea_mm} mm, climate's mean {climate_mm} mm",
    );
}

/// Rock on a cliff takes its cover by height: the brown cover 2 m beneath
/// the astronomical tide's low water, seaweed and barnacles at mean sea
/// level, and black lichen 1 m above high water, within the run-up of the
/// climate's mean sea there, each away from the bare rock's colour by more
/// than the diagnostic's eight-bit step; and 20 m above high water, beyond
/// any run-up, the bare rock's colour within that step.
#[test]
fn rock_takes_its_cover_by_height_on_the_shore() {
    let rgba = capture_rgba(
        "rock-cover",
        &[
            "--diagnostic",
            "lighting_rock_cover",
            "--width",
            "4",
            "--height",
            "2",
        ],
    );
    let pixels = rgba.as_chunks::<4>().0;
    let away = |column: usize| {
        (0..3)
            .map(|channel| pixels[column][channel].abs_diff(pixels[4 + column][channel]))
            .max()
            .unwrap()
    };
    for (column, height) in ["beneath low water", "at mean sea level", "above high water"]
        .into_iter()
        .enumerate()
    {
        assert!(
            away(column) > 1,
            "rock {height}: {:?}, bare {:?}",
            pixels[column],
            pixels[4 + column],
        );
    }
    assert!(
        away(3) <= 1,
        "rock 20 m above high water: {:?}, bare {:?}",
        pixels[3],
        pixels[7],
    );
}

/// Kelp grows only on rock within its depths under water that is cool but
/// does not freeze: the density of its rest pose is zero shallower than
/// 2.5 m, deeper than 24 m, on sand, under water whose warmest season passes
/// 22 °C, and where the water freezes, wherever its mat lies; and some of
/// the canopy covers cool rock 8 m deep.
#[test]
fn kelp_grows_only_on_cool_rock_within_its_depths() {
    let width = 241;
    let rgba = capture_rgba(
        "kelp-placement",
        &[
            "--diagnostic",
            "lighting_kelp_placement",
            "--width",
            &width.to_string(),
            "--height",
            "6",
        ],
    );
    let density: Vec<f64> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| srgb_channel_to_linear(pixel[0]))
        .collect();
    let row = |index: usize| &density[index * width..(index + 1) * width];
    for (column, &share) in row(0).iter().enumerate().take(26) {
        assert_eq!(
            share,
            0.0,
            "kelp {share} on rock {} m deep",
            0.1 * column as f64
        );
    }
    for (index, case) in [
        (2, "on sand 8 m deep"),
        (3, "under water warmer than 22 °C"),
        (4, "where the water freezes"),
        (5, "deeper than 24 m"),
    ] {
        assert!(
            row(index).iter().all(|&share| share == 0.0),
            "kelp {case}: {:?}",
            row(index)
        );
    }
    let covered = row(1).iter().filter(|&&share| share > 0.0).count();
    assert!(
        covered >= width / 5,
        "kelp covers {covered} of {width} points on cool rock 8 m deep"
    );
}

/// Kelp shades the bed where the Sun's beam crossed it: under level water,
/// a canopy 10 m above the bed lies 10 tan θ_w m toward the Sun's azimuth,
/// where sin θ_w = sin θ_a / 1.34 for the Sun's zenith angle θ_a in air,
/// within the diagnostic's millimetre, with the Sun 30° and 60° high.
#[test]
fn kelp_shadows_lie_along_the_refracted_beam() {
    let rows = sixteen_bit_pixels("lighting_kelp_shadow_offset", 2, 2);
    for (column, height_deg) in [(0, 30.0_f64), (1, 60.0)] {
        let refracted = ((90.0 - height_deg).to_radians().sin() / 1.34).asin();
        let reach_m = 10.0 * refracted.tan();
        let azimuth = 40.0_f64.to_radians();
        for (row, expected_m) in [(0, reach_m * azimuth.cos()), (1, reach_m * azimuth.sin())] {
            let offset_m = (rows[row][column] - 32768.0) / 1000.0;
            assert!(
                (offset_m - expected_m).abs() <= 0.0015,
                "Sun {height_deg}° high: offset {offset_m} m, expected {expected_m} m",
            );
        }
    }
}

/// The surface water's excursion that the wave grid holds follows linear
/// theory: in deep water each mode moves the surface water horizontally as
/// far as it lifts it, so over many points of the wind climate's median sea
/// the excursion's mean square matches the height's within 5%.
#[test]
fn the_wave_grid_holds_linear_theorys_surface_excursion() {
    let rows = sixteen_bit_pixels("lighting_wave_excursion", 192, 64);
    let (mut heights, mut excursions) = (0.0, 0.0);
    for row in &rows {
        for pair in row.as_chunks::<2>().0 {
            heights += ((pair[0] - 32768.0) / 10000.0).powi(2);
            excursions += ((pair[1] - 32768.0) / 10000.0).powi(2);
        }
    }
    assert!(
        (excursions / heights - 1.0).abs() <= 0.05,
        "mean square excursion {excursions}, height {heights}, summed over points",
    );
}

/// The refracted view moves sand ripples by their phase: on a sinusoid of
/// the ripple length the view assumes, the gradient moved 0.1, 0.25 and 0.5
/// ripple lengths, along and across the ripples' axis, is the sinusoid's gradient there,
/// and the ripples' mean squared gradient is half the squared amplitude at
/// every phase, each within 0.2% of the squared amplitude, at 16 phases and
/// 3 directions.
#[test]
fn the_refracted_view_moves_sand_ripples_by_their_phase() {
    let rows = sixteen_bit_pixels("lighting_ripple_phase_shift", 48, 3);
    for (column, ((&x, &y), &square)) in rows[0].iter().zip(&rows[1]).zip(&rows[2]).enumerate() {
        let block = column / 16;
        let direction = [0.3_f64, 1.9, 4.0][block];
        let towards = direction + [0.0, 0.7, 2.5][block];
        let shift = [0.1, 0.25, 0.5][block];
        let phase = 0.1 + std::f64::consts::TAU * (column % 16) as f64 / 16.0;
        let along = shift * (towards - direction).cos();
        let expected = (phase + std::f64::consts::TAU * along).cos();
        for (value, component) in [(x, direction.cos()), (y, direction.sin())] {
            let moved = (value - 32768.0) / 10000.0;
            assert!(
                (moved - expected * component).abs() <= 0.002,
                "column {column}: moved {moved}, expected {}",
                expected * component,
            );
        }
        let mean_square = (square - 32768.0) / 10000.0;
        assert!(
            (mean_square - 0.5).abs() <= 0.002,
            "column {column}: mean square {mean_square}, expected 0.5",
        );
    }
}
