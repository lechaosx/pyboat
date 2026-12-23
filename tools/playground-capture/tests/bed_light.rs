//! The drawn waves focus the Sun's beam on a bed the clear water shows into
//! caustics, without adding or losing light. The boats' shadow on the bed
//! takes that light on every caustics setting, the kelp's with caustics.

use std::{
    fs,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

/// The Sun's light on the bed per unit of level water's, then that light as
/// the boats and the kelp leave it, over the bed-light map of a production view `width`
/// pixels wide at 16:9, `view_height_m` tall about `camera_m`, with
/// `caustics` and `boat_m`'s boat.
fn bed_light(
    name: &str,
    width: u32,
    camera_m: [f64; 2],
    view_height_m: f64,
    world_time_seconds: f64,
    caustics: &str,
    boat_m: Option<[f64; 2]>,
) -> Vec<[f32; 2]> {
    // Tests running in parallel may capture the same view.
    static CAPTURES: AtomicUsize = AtomicUsize::new(0);
    let output = std::env::temp_dir().join(format!(
        "pyboat-bed-light-{}-{}-{name}",
        std::process::id(),
        CAPTURES.fetch_add(1, Ordering::Relaxed),
    ));
    let map = output.with_extension("f16");
    let capture = Command::new(env!("CARGO_BIN_EXE_playground-capture"))
        .args([
            "--diagnostic",
            "scene_production",
            "--width",
            &width.to_string(),
            "--height",
            &(width * 9 / 16).to_string(),
            "--camera-x",
            &camera_m[0].to_string(),
            "--camera-y",
            &camera_m[1].to_string(),
            "--view-height",
            &view_height_m.to_string(),
            "--world-time",
            &world_time_seconds.to_string(),
            "--caustics",
            caustics,
        ])
        .args(
            boat_m
                .map(|[x, y]| ["--boat".to_owned(), format!("{x},{y},30")])
                .into_iter()
                .flatten(),
        )
        .arg("--bed-light")
        .arg(&map)
        .arg("--output")
        .arg(output.with_extension("png"))
        .output()
        .expect("headless capture should start");
    assert!(
        capture.status.success(),
        "{}",
        String::from_utf8_lossy(&capture.stderr),
    );
    let light = fs::read(&map)
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[a, b, c, d]| {
            [
                half_to_f32(u16::from_le_bytes([a, b])),
                half_to_f32(u16::from_le_bytes([c, d])),
            ]
        })
        .collect();
    for path in [
        map,
        output.with_extension("png"),
        output.with_extension("json"),
    ] {
        fs::remove_file(path).unwrap();
    }
    light
}

fn half_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 == 0 { 1.0 } else { -1.0 };
    let exponent = i32::from((bits >> 10) & 0x1f);
    let fraction = f32::from(bits & 0x3ff);
    sign * match exponent {
        0 => fraction * 2f32.powi(-24),
        31 => f32::INFINITY,
        _ => (1024.0 + fraction) * 2f32.powi(exponent - 25),
    }
}

/// Sand 5 m deep under a 4 m/s wind, the Sun 38° high.
#[test]
fn the_waves_focus_the_suns_beam_on_a_clear_bed_without_adding_or_losing_light() {
    for caustics in ["soft", "detailed"] {
        let light: Vec<f32> = bed_light(
            "sand",
            480,
            [-7_800.0, 1_100.0],
            15.0,
            446_400.0,
            caustics,
            None,
        )
        .into_iter()
        .map(|[light, _]| light)
        .collect();
        let count = light.len() as f64;
        let mean = light.iter().map(|&value| f64::from(value)).sum::<f64>() / count;
        let variance = light
            .iter()
            .map(|&value| (f64::from(value) - mean).powi(2))
            .sum::<f64>()
            / count;
        // Beams that leave the map's edges, and the excess folds' lines lose,
        // take a little of its light.
        assert!((mean - 1.0).abs() < 0.01, "{caustics}: mean {mean}");
        // The scale-free spectrum's caustics vary by a coefficient of about
        // 0.4-0.5 at any depth.
        let variation = variance.sqrt() / mean;
        assert!(
            variation > 0.3,
            "{caustics}: coefficient of variation {variation}"
        );
    }
}

/// Shallow rock under light wind, where the shortest tiles' faint net of
/// caustics needs the finer grid.
#[test]
fn detailed_caustics_resolve_more_of_the_faint_net_than_soft_ones() {
    let spread = |caustics| {
        let mut light: Vec<f32> = bed_light(
            "rock",
            480,
            [-8_399.0, -111.0],
            15.0,
            4_800.0,
            caustics,
            None,
        )
        .into_iter()
        .map(|[light, _]| light)
        .collect();
        light.sort_by(f32::total_cmp);
        let percentile = |share: f64| light[(share * (light.len() - 1) as f64) as usize];
        percentile(0.9) - percentile(0.1)
    };
    let (soft, detailed) = (spread("soft"), spread("detailed"));
    // Measured about 1.4 at 480, 960 and 1920 pixels wide.
    assert!(
        detailed > 1.2 * soft,
        "interdecile range: soft {soft}, detailed {detailed}"
    );
}

/// A boat at rest over sand 3 m deep, the Sun 38° high. Without caustics the
/// map carries level water's light, which the boat's grid leaves whole: no
/// texel takes it twice or misses it where its bands meet the level ones.
#[test]
fn a_boats_shadow_takes_the_light_on_the_bed_on_every_caustics_setting() {
    let site = [-7_685.0, 891.0];
    for caustics in ["off", "soft", "detailed"] {
        let shaded = bed_light("boat", 960, site, 15.0, 446_400.0, caustics, Some(site));
        if caustics == "off" {
            let uneven = shaded.iter().filter(|&&[light, _]| light != 1.0).count();
            assert_eq!(uneven, 0, "off: texels not at level water's light");
        }
        let darkest = shaded
            .iter()
            .filter(|&&[light, _]| light > 0.5)
            .map(|&[light, left]| left / light)
            .fold(f32::INFINITY, f32::min);
        assert!(darkest < 0.2, "{caustics}: darkest share left {darkest}");
        let open = bed_light("open", 960, site, 15.0, 446_400.0, caustics, None);
        assert!(
            open.iter().all(|&[light, left]| light == left),
            "{caustics}: light lost without boats"
        );
    }
}

/// Floating kelp over cool rock, the Sun 30° high: with caustics its dense
/// mat leaves the bed beneath it under half the Sun's light; without them no
/// kelp is drawn, so none of the light is lost.
#[test]
fn the_kelps_shadow_takes_the_light_on_the_bed_only_with_caustics() {
    for caustics in ["off", "soft", "detailed"] {
        let light = bed_light(
            "kelp",
            960,
            [985.0, -21_400.0],
            15.0,
            439_200.0,
            caustics,
            None,
        );
        let darkest = light
            .iter()
            .filter(|&&[light, _]| light > 0.5)
            .map(|&[light, left]| left / light)
            .fold(f32::INFINITY, f32::min);
        if caustics == "off" {
            assert!(
                light.iter().all(|&[light, left]| light == left),
                "off: darkest share left {darkest}"
            );
        } else {
            assert!(darkest < 0.5, "{caustics}: darkest share left {darkest}");
        }
    }
}
