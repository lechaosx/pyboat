//! Scud takes the light of its surroundings and throws its shadow away from the
//! Sun.

use std::{fs, io::BufReader, process::Command};

use browser::ScudField;
use game::{celestial_lighting, world_celestial_conditions};
use rapier2d_f64::glamx::{DVec2, Vec2, vec2};
use simulation::WorldGeometry;

const SIZE: [usize; 2] = [640, 360];

struct Scene {
    name: &'static str,
    seed: u64,
    camera_m: DVec2,
    view_height_m: f32,
    seconds: f64,
    options: &'static [&'static str],
}

/// Each pixel's place from the view centre in metres, and how much brighter
/// its scud makes it.
fn brightening(scene: &Scene) -> Vec<(Vec2, f32)> {
    let [with, without] = [false, true].map(|no_scud| {
        let output = std::env::temp_dir().join(format!(
            "pyboat-scud-{}-{}-{no_scud}.png",
            std::process::id(),
            scene.name
        ));
        let result = Command::new(env!("CARGO_BIN_EXE_playground-capture"))
            .args(["--diagnostic", "scene_production", "--fixed-adaptation"])
            .args(["--width", &SIZE[0].to_string()])
            .args(["--height", &SIZE[1].to_string()])
            .args(["--seed", &scene.seed.to_string()])
            .args(["--camera-x", &scene.camera_m.x.to_string()])
            .args(["--camera-y", &scene.camera_m.y.to_string()])
            .args(["--view-height", &scene.view_height_m.to_string()])
            .args(["--world-time", &scene.seconds.to_string()])
            .args(scene.options)
            .args(no_scud.then_some("--no-scud"))
            .arg("--output")
            .arg(&output)
            .output()
            .expect("headless capture should start");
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
    });
    let pixel_m = scene.view_height_m / SIZE[1] as f32;
    with.as_chunks::<4>()
        .0
        .iter()
        .zip(without.as_chunks::<4>().0)
        .enumerate()
        .map(|(index, (with, without))| {
            let [x, y] = [index % SIZE[0], index / SIZE[0]].map(|at| at as f32 + 0.5);
            let brighter: i32 = (0..3)
                .map(|channel| i32::from(with[channel]) - i32::from(without[channel]))
                .sum();
            (
                pixel_m * vec2(x - 0.5 * SIZE[0] as f32, 0.5 * SIZE[1] as f32 - y),
                brighter as f32 / 3.0,
            )
        })
        .collect()
}

#[test]
fn lightning_at_night_lights_scud_no_less_than_the_sea_below() {
    let pixels = brightening(&Scene {
        name: "lightning",
        seed: 1_176_834_682,
        camera_m: DVec2::new(-21_743.0, -1_981.0),
        view_height_m: 240.0,
        seconds: 492_364.0,
        options: &["--lightning", "700,300,1200,1900"],
    });
    let count = |changed: fn(f32) -> bool| pixels.iter().filter(|(_, by)| changed(*by)).count();
    let (brighter, darker) = (count(|by| by > 2.0), count(|by| by < -2.0));
    assert!(
        brighter > SIZE[0] * SIZE[1] / 10 && darker * 50 < brighter,
        "scud brightens {brighter} pixels and darkens {darker}"
    );
}

#[test]
fn a_shreds_shadow_lies_away_from_the_sun_as_far_as_its_height_throws_it() {
    // One shred over the open sea, off the Sun's glint, which would weight one
    // side of the shadow.
    let scene = Scene {
        name: "shadow",
        seed: 0x5eed,
        camera_m: DVec2::new(22_057.0, -8_744.0),
        view_height_m: 2_400.0,
        seconds: 1_443_207.0,
        options: &[],
    };
    let geometry = WorldGeometry::default();
    let shreds = ScudField::default().drawn(
        geometry,
        scene.seed,
        scene.camera_m,
        Vec2::ZERO,
        scene.seconds,
    );
    let [shred] = shreds[..] else {
        panic!("the view should have one shred, not {shreds:?}");
    };
    let [east, north, up] = celestial_lighting(world_celestial_conditions(
        geometry,
        scene.seconds,
        scene.camera_m.as_vec2(),
    ))
    .sun_direction;
    let away_m = -shred.height_m / up * vec2(east, north);

    let darkened: Vec<_> = brightening(&scene)
        .into_iter()
        .filter(|&(_, brighter)| brighter < -1.0)
        .map(|(place_m, _)| place_m)
        .collect();
    let shadow_m = darkened.iter().sum::<Vec2>() / darkened.len() as f32;
    let thrown_m = shadow_m - shred.offset_m;
    assert!(
        thrown_m.distance(away_m) < 0.1 * away_m.length(),
        "the shadow lies {thrown_m} m from the shred, not {away_m} m"
    );
}
