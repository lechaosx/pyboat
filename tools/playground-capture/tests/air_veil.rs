//! Rain and haze between the camera and the sea hide what lies beneath alike
//! for everyone.

use std::{fs, process::Command};

use serde_json::Value;

const FIELD_TEXELS: usize = 32;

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
        .args(["--diagnostic", "scene_production", "--seed", "0x5eed"])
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

/// A squall of about 100 mm/h.
const SQUALL: ([f32; 2], f64) = ([12_736.6, -11_472.7], 11_215_560.0);

#[test]
fn humid_air_hides_more_than_dry_air_and_heavier_rain_more_than_lighter() {
    let shares = [
        ("dry", ([-3532.02, -6702.8], 5_698_424.0)),
        ("humid", ([-26_528.9, -6019.19], 7_720_707.0)),
        // About 3 and 26 mm/h.
        ("steady", ([12_839.5, -3048.13], 2_046_100.0)),
        ("heavy", ([-23_903.5, -6210.69], 5_112_785.0)),
        ("squall", SQUALL),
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
    let share = |name: &str, size, extra: &[&str]| {
        central(&air_transmittance(
            name, SQUALL.0, 40.0, SQUALL.1, size, extra,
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
    let field = air_transmittance(
        "seam",
        [32_000.0, 20_162.7],
        400.0,
        7_871_278.0,
        [640, 400],
        &[],
    );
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
    assert!(elsewhere > 1e-3, "no rain front in view: {elsewhere}");
    assert!(
        seam <= 1.2 * elsewhere,
        "seam {seam}, elsewhere {elsewhere}"
    );
}
