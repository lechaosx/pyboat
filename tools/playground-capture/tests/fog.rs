//! Fog hides the same places on every screen, so the picture has to show it
//! where the authoritative weather puts it.

use std::{fs, io::BufReader, process::Command};

use browser::fog_reflectance;
use game::procedural_terrain_elevation_m;
use rapier2d_f64::glamx::Vec2;
use simulation::WorldGeometry;

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;
const VIEW_HEIGHT_M: f32 = 240.0;

/// Open sea with a bank's edge under a Sun: in light air, in a strong wind and
/// across the world's seam.
const PLACES: [(u64, [f32; 2], f64); 3] = [
    (319, [-915.0, -17_647.0], 30_305_598.0),
    (309, [10_291.0, 18_511.0], 11_732_887.0),
    (327, [32_000.0, 18_900.0], 13_873_710.0),
];

/// The luminance of the picture's blocks of 40 by 40 pixels.
fn picture(seed: u64, camera_m: [f32; 2], seconds: f64) -> Vec<f32> {
    let output = std::env::temp_dir().join(format!("pyboat-fog-{}-{seed}.png", std::process::id()));
    let capture = Command::new(env!("CARGO_BIN_EXE_playground-capture"))
        .args(["--diagnostic", "scene_production"])
        .args(["--seed", &seed.to_string()])
        .args(["--camera-x", &camera_m[0].to_string()])
        .args(["--camera-y", &camera_m[1].to_string()])
        .args(["--view-height", &VIEW_HEIGHT_M.to_string()])
        .args(["--world-time", &seconds.to_string()])
        .args([
            "--width",
            &WIDTH.to_string(),
            "--height",
            &HEIGHT.to_string(),
        ])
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
    reader.next_frame(&mut rgba).unwrap();
    fs::remove_file(output.with_extension("json")).unwrap();
    fs::remove_file(output).unwrap();
    blocks()
        .map(|[column, row]| {
            let pixels = (0..1_600).map(|n| {
                let pixel = 4 * ((40 * row + n / 40) * WIDTH + 40 * column + n % 40) as usize;
                let [red, green, blue] = std::array::from_fn(|channel| {
                    (f32::from(rgba[pixel + channel]) / 255.0).powf(2.2)
                });
                0.2126 * red + 0.7152 * green + 0.0722 * blue
            });
            pixels.sum::<f32>() / 1_600.0
        })
        .collect()
}

fn blocks() -> impl Iterator<Item = [u32; 2]> {
    (0..HEIGHT / 40).flat_map(|row| (0..WIDTH / 40).map(move |column| [column, row]))
}

fn correlation(left: &[f32], right: &[f32]) -> f32 {
    let mean = |values: &[f32]| values.iter().sum::<f32>() / values.len() as f32;
    let (left_mean, right_mean) = (mean(left), mean(right));
    let product = |a: &[f32], a_mean: f32, b: &[f32], b_mean: f32| {
        a.iter()
            .zip(b)
            .map(|(a, b)| (a - a_mean) * (b - b_mean))
            .sum::<f32>()
    };
    product(left, left_mean, right, right_mean)
        / (product(left, left_mean, left, left_mean)
            * product(right, right_mean, right, right_mean))
        .sqrt()
}

#[test]
fn drawn_fog_lies_where_the_authoritative_weather_puts_it() {
    let world = WorldGeometry::default();
    for (seed, camera_m, seconds) in PLACES {
        let shares: Vec<f32> = blocks()
            .map(|[column, row]| {
                let metre = VIEW_HEIGHT_M / HEIGHT as f32;
                let at_m = Vec2::from(camera_m)
                    + metre
                        * Vec2::new(
                            40.0 * column as f32 + 20.0 - 0.5 * WIDTH as f32,
                            0.5 * HEIGHT as f32 - 40.0 * row as f32 - 20.0,
                        );
                let at_m = world.wrap_position_m(at_m.as_dvec2().to_array());
                let at_m = Vec2::new(at_m[0] as f32, at_m[1] as f32);
                assert!(procedural_terrain_elevation_m(world, seed, at_m) < -10.0);
                fog_reflectance(world, seed, at_m.to_array(), seconds)
            })
            .collect();
        assert!(
            shares.iter().any(|share| *share < 0.05) && shares.iter().any(|share| *share > 0.2),
            "the view should hold thick fog and clear air: {shares:?}",
        );
        let found = correlation(&shares, &picture(seed, camera_m, seconds));
        assert!(found > 0.96, "seed {seed}: {found}");
    }
}
