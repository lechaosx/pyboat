//! The `night` trial of web/src/trials.ts shows dark hulls at every graphics
//! level, and its lamps light only what is near them. Delete this file with the
//! trial.

use std::{fs, io::BufReader, process::Command};

/// Without rigging the boats carry no lamps.
const DARK: &str = "--boat-hull-only";
const SIZE: [usize; 2] = [1280, 720];
const VIEW_HEIGHT_M: f32 = 40.0;
/// Boats from the view centre in metres, each with its heading in degrees.
const BOATS: [[f32; 3]; 3] = [[0.0, 0.0, 60.0], [19.0, -8.0, 200.0], [24.0, 9.0, 40.0]];

/// Starlight, starlight under cloud, a half Moon, a high Moon over a shoal and
/// one over rough water, each as the camera's x and y and the world's time.
const NIGHTS: [(&str, [f32; 2], &str); 5] = [
    ("stars", [14000.0, 1000.0], "32437"),
    ("cloud", [14500.0, -500.0], "21637"),
    ("half-moon", [14000.0, 1000.0], "7237"),
    ("shoal", [30500.0, 500.0], "594037"),
    ("rough", [-3000.0, 4000.0], "471637"),
];

fn capture(
    night: &(&str, [f32; 2], &str),
    quality: &str,
    view_height_m: f32,
    options: &[&str],
) -> Vec<u8> {
    let &(name, [x, y], time) = night;
    let output = std::env::temp_dir().join(format!(
        "pyboat-night-trial-{}-{name}-{quality}{}.png",
        std::process::id(),
        options.concat()
    ));
    let mut command = Command::new(env!("CARGO_BIN_EXE_playground-capture"));
    command
        .args(["--night-trial", "--diagnostic", "scene_production"])
        .args(["--quality", quality, "--world-time", time])
        .args(["--camera-x", &x.to_string(), "--camera-y", &y.to_string()])
        .args(["--view-height", &view_height_m.to_string()])
        .args([
            "--width",
            &SIZE[0].to_string(),
            "--height",
            &SIZE[1].to_string(),
        ])
        .args(options)
        .arg("--output")
        .arg(&output);
    for [boat_x, boat_y, heading] in BOATS {
        command
            .arg("--boat")
            .arg(format!("{},{},{heading}", x + boat_x, y + boat_y));
    }
    let result = command.output().expect("headless capture should start");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let decoder = png::Decoder::new(BufReader::new(fs::File::open(&output).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut rgba).unwrap();
    fs::remove_file(output.with_extension("json")).unwrap();
    fs::remove_file(output).unwrap();
    rgba
}

/// CIELAB of an sRGB pixel on a screen that reflects 5% of its white from the
/// room, WCAG 2's assumption.
fn lab(pixel: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = pixel.map(|channel| {
        let srgb = channel / 255.0;
        let linear = if srgb <= 0.040_45 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        };
        (linear + 0.05) / 1.05
    });
    let curve = |t: f32| {
        if t > 0.008_856 {
            t.cbrt()
        } else {
            7.787 * t + 16.0 / 116.0
        }
    };
    let x = curve((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.9505);
    let y = curve(0.2126 * r + 0.7152 * g + 0.0722 * b);
    let z = curve((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.089);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

/// Sound hulls stand in for wrecks, the only boats without lamps, which the
/// capture tool can't draw. Wrecks are greyer and stand out less.
#[test]
fn dark_hulls_stand_out_from_the_night_at_every_graphics_level() {
    // Contrast of 1.5 to 1 in brightness alone, on such a dark surround, is a
    // difference of 6; colour counts as well.
    const LEAST_DIFFERENCE: f32 = 7.0;
    let pixels_per_m = SIZE[1] as f32 / VIEW_HEIGHT_M;
    let mut hidden = Vec::new();
    for night in &NIGHTS {
        for quality in ["low", "medium", "high"] {
            let rgba = capture(night, quality, VIEW_HEIGHT_M, &[DARK]);
            for [boat_x, boat_y, _] in BOATS {
                let centre = [
                    0.5 * SIZE[0] as f32 + boat_x * pixels_per_m,
                    0.5 * SIZE[1] as f32 - boat_y * pixels_per_m,
                ];
                let ring = |from: f32, to: f32| -> [f32; 3] {
                    let mut channels = [const { Vec::new() }; 3];
                    for (index, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
                        let offset = [
                            (index % SIZE[0]) as f32 - centre[0],
                            (index / SIZE[0]) as f32 - centre[1],
                        ];
                        if (from..to).contains(&offset[0].hypot(offset[1])) {
                            for channel in 0..3 {
                                channels[channel].push(pixel[channel]);
                            }
                        }
                    }
                    channels.map(|mut values| {
                        values.sort_unstable();
                        f32::from(values[values.len() / 2])
                    })
                };
                // The hull's half beam, and the water from beyond its bow on.
                let [hull, water] = [
                    ring(0.0, 0.45 * pixels_per_m),
                    ring(2.5 * pixels_per_m, 6.0 * pixels_per_m),
                ]
                .map(lab);
                let difference = (0..3)
                    .map(|axis| (hull[axis] - water[axis]).powi(2))
                    .sum::<f32>()
                    .sqrt();
                println!(
                    "{} {quality} boat at {boat_x}, {boat_y}: {difference:.1}",
                    night.0
                );
                if difference < LEAST_DIFFERENCE {
                    hidden.push(format!(
                        "{} {quality} {boat_x}, {boat_y}: {difference:.1}",
                        night.0
                    ));
                }
            }
        }
    }
    assert!(hidden.is_empty(), "{hidden:#?}");
}

#[test]
fn lamps_in_the_rain_leave_the_sea_beyond_their_reach_dark() {
    const VIEW_HEIGHT_M: f32 = 15.0;
    let pixels_per_m = SIZE[1] as f32 / VIEW_HEIGHT_M;
    // The lamp stands amidships and reaches 7 m.
    let beyond = 9.0 * pixels_per_m..10.5 * pixels_per_m;
    let rain = ("rain", [18000.0, 8000.0], "21644");
    let sailing = ["--boat-speed", "3", DARK];
    let [dark, lit] = [&sailing[..], &sailing[..2]].map(|options| {
        let rgba = capture(&rain, "high", VIEW_HEIGHT_M, options);
        let [mut sum, mut count] = [0.0; 2];
        for (index, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
            let x = (index % SIZE[0]) as f32 - 0.5 * SIZE[0] as f32;
            let y = (index / SIZE[0]) as f32 - 0.5 * SIZE[1] as f32;
            if beyond.contains(&x.hypot(y)) {
                sum += pixel[..3]
                    .iter()
                    .map(|&channel| f32::from(channel))
                    .sum::<f32>()
                    / 3.0;
                count += 1.0;
            }
        }
        sum / count
    });
    println!("{dark:.2} without lamps, {lit:.2} with them");
    assert!((lit - dark).abs() < 1.0, "{dark:.2} becomes {lit:.2}");
}
