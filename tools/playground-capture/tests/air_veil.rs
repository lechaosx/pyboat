//! Rain and haze between the camera and the sea hide what lies beneath alike
//! for everyone.

use std::{fs, process::Command};

use game::{
    ProceduralWeather, celestial_lighting, procedural_weather, rain_rate_mm_h,
    world_celestial_conditions,
};
use rapier2d_f64::glamx::Vec2 as Vector;
use serde_json::Value;
use simulation::{TICKS_PER_SECOND, WorldGeometry};

const SEED: u64 = 0x5eed;
const FIELD_TEXELS: usize = 32;

type Place = ([f32; 2], f64);

fn weather_at(([x_m, y_m], seconds): Place) -> ProceduralWeather {
    procedural_weather(
        WorldGeometry::default(),
        SEED,
        (seconds * TICKS_PER_SECOND as f64) as u64,
        Vector::new(x_m, y_m),
    )
}

fn rain_mm_h_at(([x_m, y_m], seconds): Place, offset_m: [f32; 2]) -> f32 {
    rain_rate_mm_h(weather_at(([x_m + offset_m[0], y_m + offset_m[1]], seconds)).rain_intensity)
}

/// The first of many places and moments of one year, spread evenly over the
/// world, that `suits`.
fn find(what: &str, suits: impl Fn(Place) -> bool) -> Place {
    // Multiples of the plastic number's powers fill three dimensions evenly.
    let spread = |index: u32, step: f64| (0.5 + f64::from(index) * step).fract();
    (0..400_000)
        .map(|index| {
            let [x, y, year] =
                [0.819_172_513_4, 0.671_043_606_7, 0.549_700_477_9].map(|step| spread(index, step));
            let world = WorldGeometry::default();
            (
                [
                    (world.width_m() * (x - 0.5)).round() as f32,
                    (world.height_m() * (y - 0.5)).round() as f32,
                ],
                (year * 365.0 * 86_400.0).round(),
            )
        })
        .find(|&place| suits(place))
        .unwrap_or_else(|| panic!("the world should have {what}"))
}

/// Rain within `rates` as far around as it drifts while it falls.
fn find_rain(rates: std::ops::RangeInclusive<f32>) -> Place {
    find(&format!("rain of {rates:?} mm/h"), |place| {
        [
            [0.0, 0.0],
            [80.0, 0.0],
            [-80.0, 0.0],
            [0.0, 80.0],
            [0.0, -80.0],
        ]
        .iter()
        .all(|&offset_m| rates.contains(&rain_mm_h_at(place, offset_m)))
    })
}

/// Rainless air under a Sun high enough for haze to show.
fn find_dry_weather(relative_humidity: std::ops::RangeInclusive<f32>) -> Place {
    find(
        &format!("rainless air of humidity {relative_humidity:?}"),
        |place| {
            let ([x_m, y_m], seconds) = place;
            let sky = celestial_lighting(world_celestial_conditions(
                WorldGeometry::default(),
                seconds,
                Vector::new(x_m, y_m),
            ));
            sky.sun_direction[2] > 0.4
                && relative_humidity.contains(&weather_at(place).relative_humidity)
                && [
                    [0.0, 0.0],
                    [80.0, 0.0],
                    [-80.0, 0.0],
                    [0.0, 80.0],
                    [0.0, -80.0],
                ]
                .iter()
                .all(|&offset_m| rain_mm_h_at(place, offset_m) == 0.0)
        },
    )
}

/// The share of light the air passes over a view, row by row from the top.
fn air_transmittance(
    name: &str,
    camera_m: [f32; 2],
    view_height_m: f32,
    world_time_seconds: f64,
    size: [u32; 2],
    extra: &[&str],
) -> Vec<f32> {
    let output = std::env::temp_dir().join(format!("pyboat-air-{}-{name}.png", std::process::id()));
    let capture = Command::new(env!("CARGO_BIN_EXE_playground-capture"))
        .args(["--diagnostic", "scene_production"])
        .args(["--seed", &SEED.to_string()])
        .args(["--camera-x", &camera_m[0].to_string()])
        .args(["--camera-y", &camera_m[1].to_string()])
        .args(["--view-height", &view_height_m.to_string()])
        .args(["--world-time", &world_time_seconds.to_string()])
        .args(["--width", &size[0].to_string()])
        .args(["--height", &size[1].to_string()])
        .args(extra)
        .arg("--output")
        .arg(&output)
        .output()
        .expect("headless capture should start");
    assert!(
        capture.status.success(),
        "{}",
        String::from_utf8_lossy(&capture.stderr),
    );
    let sidecar = output.with_extension("json");
    let report: Value = serde_json::from_str(&fs::read_to_string(&sidecar).unwrap()).unwrap();
    fs::remove_file(output).unwrap();
    fs::remove_file(sidecar).unwrap();
    report["derived"]["airTransmittance"]
        .as_array()
        .unwrap()
        .iter()
        .map(|share| share.as_f64().unwrap() as f32)
        .collect()
}

/// At the view's centre, which lies between the four central texels.
fn central(field: &[f32]) -> f32 {
    let half = FIELD_TEXELS / 2;
    [half - 1, half]
        .into_iter()
        .flat_map(|row| [half - 1, half].map(|column| field[row * FIELD_TEXELS + column]))
        .sum::<f32>()
        / 4.0
}

#[test]
fn humid_air_hides_more_than_dry_air_and_heavier_rain_more_than_lighter() {
    let shares = [
        ("dry", find_dry_weather(0.0..=0.65)),
        ("humid", find_dry_weather(0.93..=1.0)),
        ("steady", find_rain(4.0..=8.0)),
        ("heavy", find_rain(15.0..=30.0)),
        ("squall", find_rain(50.0..=f32::INFINITY)),
    ]
    .map(|(name, (camera_m, time))| {
        central(&air_transmittance(
            name,
            camera_m,
            40.0,
            time,
            [320, 200],
            &[],
        ))
    });
    assert!(shares.is_sorted_by(|a, b| a > b), "{shares:?}");
}

/// A squall hides a boat equally in every preset and on every shape of screen.
#[test]
fn a_squall_hides_as_much_on_every_screen_and_preset() {
    // Its rain eases off to the east, so air sampled elsewhere shows, but not
    // within the few metres that a texel spans on a wide screen alone.
    let (camera_m, seconds) = find("a squall easing off to the east", |place| {
        [
            [0.0, 0.0],
            [30.0, 0.0],
            [-30.0, 0.0],
            [0.0, 30.0],
            [0.0, -30.0],
        ]
        .iter()
        .all(|&offset_m| rain_mm_h_at(place, offset_m) > 50.0)
            && rain_mm_h_at(place, [120.0, 0.0]) < 30.0
    });
    let share = |name: &str, size, extra: &[&str]| {
        central(&air_transmittance(
            name, camera_m, 40.0, seconds, size, extra,
        ))
    };
    let reference = share("wide", [640, 360], &[]);
    for (name, size, quality) in [
        ("tall", [180, 400], "high"),
        ("square", [300, 300], "medium"),
        ("low", [640, 360], "low"),
    ] {
        let other = share(name, size, &["--quality", quality]);
        assert!(
            (other - reference).abs() < 1e-3,
            "{name}: {other}, not {reference}",
        );
    }
}

/// Rain runs on across the meridian where the world joins: in a view centred
/// on it, the step between the two middle columns is no steeper than the
/// others.
#[test]
fn rain_joins_across_the_seam() {
    let edge_m = (WorldGeometry::default().width_m() / 2.0) as f32;
    let on_the_seam = |([_, y_m], seconds): Place| ([edge_m, y_m], seconds);
    // Rain falls on the seam and stops elsewhere in the view.
    let (camera_m, seconds) = on_the_seam(find("rain ending near the seam", |place| {
        let place = on_the_seam(place);
        let rain = |x_m| rain_mm_h_at(place, [x_m, 0.0]);
        [-60.0, 0.0, 60.0].iter().all(|&x_m| rain(x_m) > 10.0)
            && (rain(-240.0) == 0.0 || rain(240.0) == 0.0)
    }));
    let field = air_transmittance("seam", camera_m, 400.0, seconds, [640, 400], &[]);
    let steepest = |columns: &mut dyn Iterator<Item = usize>| {
        columns
            .flat_map(|column| {
                field
                    .chunks(FIELD_TEXELS)
                    .map(move |row| (row[column + 1] - row[column]).abs())
            })
            .fold(0.0, f32::max)
    };
    let half = FIELD_TEXELS / 2;
    let seam = steepest(&mut [half - 1].into_iter());
    let elsewhere = steepest(&mut (0..FIELD_TEXELS - 1).filter(|&column| column != half - 1));
    assert!(elsewhere > 0.02, "no rain front in view: {elsewhere}");
    assert!(
        seam <= 1.2 * elsewhere,
        "seam {seam}, elsewhere {elsewhere}"
    );
}
