//! The game's scene interpolates the weather and the light at sea level across
//! the mesh's cells. The lab's scene evaluates them in every pixel from
//! the same grids.

use std::{fs, io::BufReader, process::Command};

fn capture(diagnostic: &str, name: &str, arguments: &[&str]) -> Vec<u8> {
    let output = std::env::temp_dir().join(format!(
        "pyboat-scene-mesh-{}-{name}-{diagnostic}.png",
        std::process::id(),
    ));
    let capture = Command::new(env!("CARGO_BIN_EXE_playground-capture"))
        .args([
            "--width",
            "480",
            "--height",
            "270",
            "--diagnostic",
            diagnostic,
            "--no-scud",
        ])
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

fn assert_mesh_matches_pixels(name: &str, arguments: &[&str]) {
    let mesh = capture("scene_production", name, arguments);
    let pixels = capture("scene", name, arguments);
    let visible = mesh
        .as_chunks::<4>()
        .0
        .iter()
        .zip(pixels.as_chunks::<4>().0)
        .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 2))
        .count();
    assert!(
        visible * 500 < pixels.len() / 4,
        "{name}: {visible} pixels differ by more than two levels"
    );
}

/// Day, sunset under broken clouds and night in one view.
#[test]
fn light_across_the_terminator_matches_every_pixel() {
    assert_mesh_matches_pixels(
        "terminator",
        &[
            "--camera-x",
            "0",
            "--camera-y",
            "-500",
            "--view-height",
            "3000",
            "--world-time",
            "14437",
        ],
    );
}

#[test]
fn land_above_the_sea_keeps_its_own_light() {
    assert_mesh_matches_pixels(
        "coast",
        &[
            "--camera-x",
            "8500",
            "--camera-y",
            "8500",
            "--view-height",
            "300",
            "--world-time",
            "37",
        ],
    );
}

/// Seen from the side, a mountain stands far from where its line of sight
/// meets the sea, under another height of the Sun.
#[test]
fn leaning_land_takes_the_weather_and_light_where_it_stands() {
    assert_mesh_matches_pixels(
        "mountain",
        &[
            "--camera-x",
            "-10000",
            "--camera-y",
            "2000",
            "--view-height",
            "1500",
            "--world-time",
            "285240",
        ],
    );
}

/// Aerosol thins within tens of metres of where the deck starts to rain, which
/// 64 m corners drew as a sawtooth.
#[test]
fn edge_of_rain_over_ice_stays_sharp() {
    assert_mesh_matches_pixels(
        "ice",
        &[
            "--camera-x",
            "6300",
            "--camera-y",
            "-26850",
            "--view-height",
            "400",
            "--world-time",
            "714742",
        ],
    );
}
