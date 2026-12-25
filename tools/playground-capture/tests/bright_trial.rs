//! The `bright` trial of web/src/trials.ts brightens a sunny day and leaves the
//! night as it is. Delete this file with the trial.

use std::{fs, io::BufReader, process::Command};

/// A coast's sRGB bytes with the Sun 48 degrees high, and by starlight.
fn day_and_night(options: &[&str]) -> [Vec<u8>; 2] {
    let day = std::env::temp_dir().join(format!(
        "pyboat-bright-trial-{}{}.png",
        std::process::id(),
        options.concat()
    ));
    let result = Command::new(env!("CARGO_BIN_EXE_playground-capture"))
        .args(["--diagnostic", "scene_production", "--quality", "low"])
        .args(["--width", "640", "--height", "360", "--view-height", "40"])
        .args(["--camera-x", "14000", "--camera-y", "1000"])
        .args(["--world-time", "327637", "--also-at", "32437"])
        .args(["--boat", "14008,994,60"])
        .args(options)
        .arg("--output")
        .arg(&day)
        .output()
        .expect("headless capture should start");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    [day.clone(), day.with_extension("1.png")].map(|path| {
        let decoder = png::Decoder::new(BufReader::new(fs::File::open(&path).unwrap()));
        let mut reader = decoder.read_info().unwrap();
        let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut rgba).unwrap();
        fs::remove_file(path.with_extension("json")).unwrap();
        fs::remove_file(path).unwrap();
        rgba
    })
}

#[test]
fn a_sunny_day_is_brighter_and_the_night_is_unchanged() {
    let [day, night] = day_and_night(&[]);
    let [bright_day, bright_night] = day_and_night(&["--bright-trial"]);
    let mean = |rgba: &[u8]| {
        rgba.iter().map(|&channel| f64::from(channel)).sum::<f64>() / rgba.len() as f64
    };
    assert!(
        mean(&bright_day) > mean(&day) + 5.0,
        "{:.1} becomes {:.1}",
        mean(&day),
        mean(&bright_day)
    );
    assert!(bright_night == night, "the night changed");
}
