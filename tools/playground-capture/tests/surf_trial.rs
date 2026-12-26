//! The `surf` trial of web/src/trials.ts draws the same waves for everybody,
//! works with the `night` trial and changes nothing away from beaches. Delete
//! this file with the trial.

use std::{fs, io::BufReader, process::Command};

const SIZE: [usize; 2] = [960, 540];
const VIEW_HEIGHT_M: f32 = 40.0;

/// A picture with the camera at x and y, and at the world's time.
fn capture(([x, y], time): ([f32; 2], f64), options: &[&str]) -> Vec<[f32; 3]> {
    let output = std::env::temp_dir().join(format!(
        "pyboat-surf-trial-{}-{x}-{y}-{time}{}.png",
        std::process::id(),
        options.concat()
    ));
    let result = Command::new(env!("CARGO_BIN_EXE_playground-capture"))
        .args(["--diagnostic", "scene_production"])
        .args(["--world-time", &time.to_string()])
        .args(["--camera-x", &x.to_string(), "--camera-y", &y.to_string()])
        .args(["--view-height", &VIEW_HEIGHT_M.to_string()])
        .args(["--width", &SIZE[0].to_string()])
        .args(["--height", &SIZE[1].to_string()])
        .args(options)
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
    rgba.as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, _]| [r, g, b].map(f32::from))
        .collect()
}

/// The mean difference of two pictures' pixels in grey levels, the second
/// looked up so many pixels to the right.
fn difference(a: &[[f32; 3]], b: &[[f32; 3]], shifted: usize) -> f32 {
    let mut total = 0.0;
    for row in 0..SIZE[1] {
        for column in 0..SIZE[0] - shifted {
            let at = row * SIZE[0] + column;
            total += a[at + shifted]
                .iter()
                .zip(b[at])
                .map(|(a, b)| (a - b).abs())
                .sum::<f32>()
                / 3.0;
        }
    }
    total / (SIZE[1] * (SIZE[0] - shifted)) as f32
}

/// Players see a beach from different places.
#[test]
fn waves_break_in_the_same_place_for_every_view() {
    // This beach lies low, so the camera's perspective hardly shifts it.
    let ([x, y], time) = ([-5614.0, -5648.0], 525_637.0);
    const SHIFTED: usize = 108;
    let moved_m = SHIFTED as f32 * VIEW_HEIGHT_M / SIZE[1] as f32;
    let here = capture(([x, y], time), &["--surf-trial"]);
    let there = capture(([x + moved_m, y], time), &["--surf-trial"]);
    let later = capture(([x + moved_m, y], time + 1.0), &["--surf-trial"]);
    let same = difference(&here, &there, SHIFTED);
    let other = difference(&here, &later, SHIFTED);
    assert!(
        same < 0.25 * other,
        "the same waves differ by {same}, waves a second later by {other}"
    );
}

#[test]
fn away_from_beaches_nothing_changes() {
    let sea = ([14_000.0, 1_000.0], 525_637.0);
    assert!(capture(sea, &[]) == capture(sea, &["--surf-trial"]));
}

/// The wake shares its texture with surf, also where none shows. The trial's
/// texture holds finer steps, which may change a pixel by a level or two.
#[test]
fn a_wake_on_the_open_sea_stays_whole() {
    let sea = ([-8_750.0, -5_750.0], 18_000.0);
    let sailing = ["--boat", "-8760,-5750,175", "--boat-speed", "6"];
    let still = capture(sea, &sailing[..2]);
    let without = capture(sea, &sailing);
    let with = capture(sea, &[&sailing[..], &["--surf-trial"]].concat());
    let differing = |a: &[[f32; 3]], b: &[[f32; 3]]| {
        a.iter()
            .zip(b)
            .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| (a - b).abs() > 3.0))
            .count()
    };
    let wake = differing(&still, &without);
    assert!(wake > 1000, "the wake covers {wake} pixels");
    let lost = differing(&without, &with);
    assert_eq!(lost, 0, "pixels differ of a wake of {wake}");
}

/// So close, the wake and surf need a larger texture than the fish, which are
/// drawn into it first.
#[test]
fn fish_draw_beside_a_wake_up_close() {
    let school = ([-8313.8, 1550.0], 174_810.0);
    let close = ["--view-height", "1.2", "--boat", "-8314,1552,175"];
    capture(school, &[&close[..], &["--surf-trial"]].concat());
}

#[test]
fn surf_and_the_clearer_night_draw_together() {
    let night = ([-8182.0, 1145.0], 381_600.0);
    let plain = capture(night, &["--night-trial"]);
    let both = capture(night, &["--night-trial", "--surf-trial"]);
    let surf = capture(night, &["--surf-trial"]);
    assert!(
        difference(&plain, &both, 0) > 0.3,
        "surf is missing at night"
    );
    assert!(
        difference(&surf, &both, 0) > 0.3,
        "the night is not clearer"
    );
}

/// Boats float on the sea without its surf, which must not hide them where it
/// stands higher.
#[test]
fn a_wave_never_hides_a_boats_hull() {
    let beach = ([-5614.0, -5668.0], 417_600.0);
    let hull = [
        "--surf-trial",
        "--boat",
        "-5610,-5672,20",
        "--boat-hull-only",
    ];
    let without = capture(beach, &hull[..1]);
    let behind = capture(beach, &hull);
    let in_front = capture(beach, &[&hull[..], &["--boat-unhidden"]].concat());
    let differing =
        |a: &[[f32; 3]], b: &[[f32; 3]]| a.iter().zip(b).filter(|(a, b)| a != b).count();
    let shown = differing(&without, &in_front);
    let hidden = differing(&behind, &in_front);
    assert!(shown > 500, "the hull covers {shown} pixels");
    assert_eq!(hidden, 0, "pixels of {shown} hidden");
}

/// Every wave sets out with a shape and strength of its own and keeps them when
/// the next one follows, every 7 s.
#[test]
fn a_wave_keeps_its_shape_as_the_next_sets_out() {
    let beach_m = [-5614.0, -5648.0];
    let next_s = 7.0 * 75_091.0;
    let [earlier, before, after] =
        [-0.06, -0.02, 0.02].map(|s| capture((beach_m, next_s + s), &["--surf-trial"]));
    let usual = difference(&earlier, &before, 0);
    let across = difference(&before, &after, 0);
    assert!(
        across < 1.5 * usual,
        "0.04 s change the picture by {usual}, and by {across} as a wave sets out"
    );
}

/// Benchmarks force the work a pixel normally skips, which must not show. Behind
/// this breaker bubbly water lies under hardly any foam.
#[test]
fn forced_branches_leave_surf_as_it_is() {
    let breaker = ([-8184.0, 1165.0], 856_842.5);
    let close = ["--surf-trial", "--view-height", "15"];
    let forced = ["--diagnostic", "scene_production_all_branches"];
    let shipped = capture(breaker, &close);
    let forced = capture(breaker, &[&close[..], &forced].concat());
    let largest = (shipped.iter().zip(&forced))
        .flat_map(|(a, b)| (0..3).map(|channel| (a[channel] - b[channel]).abs()))
        .fold(0.0, f32::max);
    assert!(
        largest <= 2.0,
        "forced branches change a pixel by {largest} levels"
    );
}
