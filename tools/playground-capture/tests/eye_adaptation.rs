//! The eye adapts to the light falling on the view, pooled over its adapting
//! field, and to how much of it the view returns, and HDR output only adds
//! headroom above the SDR tone curve.

use std::{fs, io::BufReader, process::Command};

use browser::{PlaceView, find_place};
use game::REFERENCE_AEROSOL_OPTICAL_DEPTH;
use rapier2d_f64::glamx::Vec2 as Vector;
use serde_json::Value;

/// Displayed linear light that lies below the tone curve's shoulder even under
/// a zenith Sun, where display.wgsl begins it lowest.
const SHOULDER: f32 = 0.51;
/// The game's HDR output peak in diffuse whites.
const HDR_PEAK: &str = "4";

struct Capture {
    rgba: Vec<u8>,
    derived: Value,
}

fn capture(name: &str, arguments: &[&str]) -> Capture {
    let output = std::env::temp_dir().join(format!("pyboat-eye-{}-{name}.png", std::process::id()));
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
    let sidecar = output.with_extension("json");
    let report: Value = serde_json::from_str(&fs::read_to_string(&sidecar).unwrap()).unwrap();
    fs::remove_file(&output).unwrap();
    fs::remove_file(sidecar).unwrap();
    Capture {
        rgba,
        derived: report["derived"].clone(),
    }
}

/// A view at `camera` (x, y, view height in metres) and `world_time`.
fn view<'a>(
    diagnostic: &'a str,
    size: [&'a str; 2],
    camera: [&'a str; 3],
    world_time: &'a str,
) -> Vec<&'a str> {
    vec![
        "--diagnostic",
        diagnostic,
        "--width",
        size[0],
        "--height",
        size[1],
        "--camera-x",
        camera[0],
        "--camera-y",
        camera[1],
        "--view-height",
        camera[2],
        "--world-time",
        world_time,
    ]
}

fn with<'a>(mut arguments: Vec<&'a str>, extra: &[&'a str]) -> Vec<&'a str> {
    arguments.extend_from_slice(extra);
    arguments
}

fn srgb_channel_to_linear(channel: u8) -> f32 {
    let srgb = f32::from(channel) / 255.0;
    if srgb <= 0.040_45 {
        srgb / 12.92
    } else {
        ((srgb + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_channel_byte(linear: f32) -> u8 {
    let srgb = if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (255.0 * srgb.clamp(0.0, 1.0)).round() as u8
}

fn luminance(pixel: &[u8]) -> f32 {
    0.2126 * srgb_channel_to_linear(pixel[0])
        + 0.7152 * srgb_channel_to_linear(pixel[1])
        + 0.0722 * srgb_channel_to_linear(pixel[2])
}

fn luminances(rgba: &[u8]) -> Vec<f32> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| luminance(pixel))
        .collect()
}

fn mean(values: &[f32]) -> f32 {
    values.iter().sum::<f32>() / values.len() as f32
}

fn percentile(values: &[f32], share: f32) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted[((sorted.len() - 1) as f32 * share).round() as usize]
}

fn adapting_light(capture: &Capture) -> f32 {
    capture.derived["adaptingLight"].as_f64().unwrap() as f32
}

/// Image columns of a view's left and right halves.
fn half_mean(luminance: &[f32], width: usize, right: bool) -> f32 {
    let half: Vec<f32> = luminance
        .chunks_exact(width)
        .flat_map(|row| {
            if right {
                &row[width / 2..]
            } else {
                &row[..width / 2]
            }
        })
        .copied()
        .collect();
    mean(&half)
}

/// HDR output takes the SDR tone curve's values below its shoulder and only
/// adds headroom above it, for a sunlit snowfield and a moonless night alike:
/// the eye's adaptation, rod shift, and vision noise do not see the output.
#[test]
fn hdr_output_matches_sdr_below_the_shoulder_and_only_adds_headroom() {
    let shoulder_byte = linear_channel_byte(SHOULDER);
    for (name, camera, world_time, has_highlights) in [
        ("snow", ["7550", "20670", "3000"], "5253000", true),
        ("moonless-night", ["800", "0", "3000"], "4253400", false),
    ] {
        let arguments = view("scene_production", ["320", "200"], camera, world_time);
        let sdr = capture(&format!("{name}-sdr"), &arguments);
        let hdr = capture(
            &format!("{name}-hdr"),
            &with(arguments.clone(), &["--output-peak", HDR_PEAK]),
        );
        let mut highlights = 0;
        for (sdr, hdr) in sdr
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(hdr.rgba.as_chunks::<4>().0)
        {
            if sdr[..3].iter().all(|&channel| channel < shoulder_byte) {
                assert_eq!(sdr, hdr, "{name}: below the shoulder");
            } else {
                highlights += 1;
            }
            for channel in 0..3 {
                assert!(
                    hdr[channel] >= sdr[channel],
                    "{name}: {hdr:?} below {sdr:?}"
                );
            }
        }
        assert_eq!(
            highlights > 0,
            has_highlights,
            "{name}: {highlights} highlights"
        );
    }
}

/// Along a ramp of one hue from 1/64 to 64 diffuse whites, both outputs rise
/// monotonically and keep the hue, SDR and HDR agree below the shoulder, and
/// only HDR approaches its peak.
#[test]
fn display_response_is_monotone_hue_preserving_and_shares_sdr_below_the_shoulder() {
    // The regression diagnostic's default vision colour and ramp.
    let color = [0.6_f32, 0.25, 0.1];
    let width = 256;
    let ramp = |peak: &str| {
        capture(
            &format!("ramp-{peak}"),
            &[
                "--diagnostic",
                "lighting_display_response",
                "--width",
                &width.to_string(),
                "--height",
                "1",
                "--output-peak",
                peak,
            ],
        )
        .rgba
    };
    let sdr = ramp("1");
    let hdr = ramp(HDR_PEAK);
    for (output, ramp) in [("sdr", &sdr), ("hdr", &hdr)] {
        let pixels = ramp.as_chunks::<4>().0;
        for (column, pair) in pixels.windows(2).enumerate() {
            assert!(
                (0..3).all(|channel| pair[1][channel] >= pair[0][channel]),
                "{output} falls after column {column}",
            );
        }
        for pixel in pixels {
            // Above 1% the 8-bit red channel resolves the hue to one level.
            let red = srgb_channel_to_linear(pixel[0]);
            if red > 0.01 {
                for channel in 1..3 {
                    let expected = linear_channel_byte(red * color[channel] / color[0]);
                    assert!(
                        pixel[channel].abs_diff(expected) <= 1,
                        "{output} hue {pixel:?}",
                    );
                }
            }
        }
    }
    let (sdr, hdr) = (sdr.as_chunks::<4>().0, hdr.as_chunks::<4>().0);
    for column in 0..width {
        // The diagnostic shows a quarter of the light.
        if 4.0 * srgb_channel_to_linear(sdr[column][0]) < SHOULDER {
            assert_eq!(sdr[column], hdr[column], "column {column}");
        }
        assert!(
            sdr[column][..3]
                .iter()
                .zip(&hdr[column][..3])
                .all(|(s, h)| h >= s)
        );
    }
    // SDR stays at or below a quarter of white and HDR reaches nearly all of it.
    let quarter_white = linear_channel_byte(0.25);
    assert!(sdr.iter().all(|pixel| pixel[0] <= quarter_white));
    assert!(hdr[width - 1][0] >= linear_channel_byte(0.95));
}

/// An eye settled to 14 times daylight sees dim surfaces as black. Along a
/// ramp of one colour rising from that black, the displayed luminance never
/// falls, so no dimmer surface shows brighter.
#[test]
fn displayed_luminance_rises_from_black_under_a_flash() {
    let ramp = capture(
        "flash-ramp",
        &[
            "--diagnostic",
            "lighting_flash_vision_ramp",
            "--width",
            "256",
            "--height",
            "1",
        ],
    );
    let shown = luminances(&ramp.rgba);
    assert_eq!(shown[0], 0.0, "the ramp starts above the eye's black");
    for (column, pair) in shown.windows(2).enumerate() {
        assert!(
            pair[1] >= pair[0],
            "luminance falls after column {column}: {pair:?}",
        );
    }
}

/// A deck thick enough to rain, filling the view and the sky toward the Sun,
/// darkens the light falling on the view, and the eye adapts to that light. The
/// lab's cloud-shadow switch clears the deck's shadows from the field grids the
/// eye adapts through, so a matte grey view with them remains darker than the
/// view without them.
#[test]
fn a_view_under_a_deck_adapts_to_its_light_and_stays_darker() {
    let start = PlaceView {
        center_m: Vector::new(16_250.0, -1_700.0),
        // A Sun 70 degrees up shines through the deck, 3.6 km up, at most 1.3 km
        // aside.
        height_m: 3_600.0,
        world_time_seconds: 63_037.0,
    };
    let deck = find_place(
        0x5eed,
        start,
        &"sun=70.. rain=1.. upper-cloud=0.9.. upper-cloud-area=1"
            .parse()
            .unwrap(),
    )
    .expect("the world should have a raining deck at noon");
    let camera = deck.center_m.to_array().map(|metres| metres.to_string());
    let world_time = deck.world_time_seconds.to_string();
    let arguments = view(
        "scene_neutral",
        ["160", "100"],
        [&camera[0], &camera[1], "480"],
        &world_time,
    );
    let shaded = capture("deck-shaded", &arguments);
    let unshaded = capture(
        "deck-unshaded",
        &with(arguments.clone(), &["--cloud-shadows", "0"]),
    );
    let light_ratio = adapting_light(&shaded) / adapting_light(&unshaded);
    assert!(
        light_ratio < 0.3,
        "the eye is adapted to {light_ratio} of the light without the deck's shadows",
    );
    let displayed_ratio = mean(&luminances(&shaded.rgba)) / mean(&luminances(&unshaded.rgba));
    assert!(
        displayed_ratio.is_finite() && displayed_ratio > 0.0 && displayed_ratio < 1.0,
        "displayed ratio {displayed_ratio}",
    );
}

/// The light the eye adapts to, in brightness and colour, is the light falling
/// on the view, whatever its surfaces reflect. Their reflectance only counts
/// as one value for the whole view: with every land and ice colour hidden the
/// view is darker, and the rest of it shows brighter everywhere. Water's body,
/// whose bed and the sediment stirred from it take the land's colours, stays
/// hidden.
#[test]
fn surface_colors_adapt_the_view_as_a_whole_and_leave_its_light_alone() {
    let arguments = with(
        view(
            "scene",
            ["320", "200"],
            ["-8800", "1700", "1500"],
            "1473600",
        ),
        &["--water-material-colors", "0,0,1,0"],
    );
    let colored = capture("coast-colored", &arguments);
    let hidden = capture(
        "coast-hidden",
        &with(
            arguments.clone(),
            &[
                "--land-material-colors",
                "0,0,0,0",
                "--solid-material-colors",
                "0,0,0,0",
            ],
        ),
    );
    assert_eq!(
        adapting_field_stops(&colored),
        adapting_field_stops(&hidden)
    );
    assert_eq!(
        adapting_field_whites(&colored),
        adapting_field_whites(&hidden),
    );
    let mut hidden_pixels = 0;
    for (colored, hidden) in colored
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(hidden.rgba.as_chunks::<4>().0)
    {
        if hidden[..3] == [0, 0, 0] {
            hidden_pixels += 1;
        } else {
            assert!(
                luminance(hidden) >= luminance(colored),
                "{hidden:?} below {colored:?}"
            );
        }
    }
    // Land covers a large share of the view.
    assert!(hidden_pixels > 320 * 200 / 4, "{hidden_pixels}");
}

/// Dusk lies between day and night: as the light falls from a zenith Sun's to
/// a moonless sky's, no surface ever shows brighter, over open sea as in a
/// grey view. Over open sea a surface darker than white shows brighter by day
/// than in a grey view, a white one the same, and by starlight neither gains.
#[test]
fn surfaces_dim_with_the_light_and_a_dark_view_brightens_them_only_by_day() {
    const WIDTH: usize = 256;
    let ramp = |reflectance: &str| {
        let shown = luminances(
            &capture(
                &format!("dimming-{reflectance}"),
                &[
                    "--diagnostic",
                    &format!("lighting_dimming_{reflectance}"),
                    "--width",
                    &WIDTH.to_string(),
                    "--height",
                    "2",
                ],
            )
            .rgba,
        );
        for row in shown.as_chunks::<WIDTH>().0 {
            for (column, pair) in row.windows(2).enumerate() {
                assert!(
                    pair[1] <= pair[0],
                    "{reflectance} brightens after column {column}: {pair:?}",
                );
            }
        }
        let (grey_view, sea_view) = shown.split_at(WIDTH);
        [0, WIDTH - 1].map(|column| sea_view[column] / grey_view[column])
    };
    let [grey_by_day, grey_by_night] = ramp("0.2");
    assert!(grey_by_day > 1.5, "{grey_by_day}");
    assert!((grey_by_night - 1.0).abs() < 0.02, "{grey_by_night}");
    let [white_by_day, white_by_night] = ramp("1");
    assert!((white_by_day - 1.0).abs() < 0.02, "{white_by_day}");
    assert!((white_by_night - 1.0).abs() < 0.02, "{white_by_night}");
}

/// Under a high Sun a 20% grey shows well above a fifth of the screen's white,
/// so daylight looks bright, while white stays below the screen's white, which
/// leaves room for glints and sunlit slopes.
#[test]
fn daylight_brightens_grey_and_leaves_room_above_white() {
    let [grey, white] = ["0.2", "1"].map(|reflectance| {
        let ramp = capture(
            &format!("daylight-{reflectance}"),
            &[
                "--diagnostic",
                &format!("lighting_dimming_{reflectance}"),
                "--width",
                "256",
                "--height",
                "2",
            ],
        );
        luminances(&ramp.rgba)[0]
    });
    assert!(
        grey > 1.3 * 0.2,
        "grey shows at {grey} of the screen's white"
    );
    assert!((0.9..0.97).contains(&white), "white shows at {white}");
}

/// The eye adapts to the Sun's glint as a whole, not to the flecks that happen
/// to flash: under a high Sun, the reflectance it takes from the sea changes
/// little in a tenth of a second.
#[test]
fn flecks_of_sun_glint_leave_the_eyes_adaptation_steady() {
    let reflectances: Vec<f64> = (0..5)
        .map(|step| {
            let world_time = format!("{:.1}", 146_400.0 + 0.1 * f64::from(step));
            let sea = capture(
                &format!("flecks-{step}"),
                &view(
                    "scene_production",
                    ["320", "200"],
                    ["15750", "-3750", "15"],
                    &world_time,
                ),
            );
            sea.derived["viewReflectance"].as_f64().unwrap()
        })
        .collect();
    for pair in reflectances.windows(2) {
        assert!((pair[1] / pair[0] - 1.0).abs() < 0.05, "{reflectances:?}");
    }
}

/// Cumulus shadows are small beside the adapting field, so their cores keep
/// most of the contrast of the diffuse light alone lighting them: at least
/// half of it in stops, where adapting to each shadow would keep a twelfth.
#[test]
fn small_cloud_shadows_keep_most_of_their_contrast() {
    let arguments = view("scene", ["320", "200"], ["-8950", "800", "3000"], "1123237");
    let shaded = capture("cumulus-shaded", &arguments);
    let unshaded = capture(
        "cumulus-unshaded",
        &with(arguments.clone(), &["--cloud-shadows", "0"]),
    );
    let ratios: Vec<f32> = luminances(&shaded.rgba)
        .into_iter()
        .zip(luminances(&unshaded.rgba))
        .filter(|&(shaded, unshaded)| shaded > 1e-3 && unshaded > 1e-3)
        .map(|(shaded, unshaded)| shaded / unshaded)
        .collect();
    let contrast = percentile(&ratios, 0.02) / percentile(&ratios, 0.98);
    let sun_height = shaded.derived["sunDirection"][2].as_f64().unwrap();
    let diffuse_share =
        browser::clear_sky_diffuse_fraction(sun_height, REFERENCE_AEROSOL_OPTICAL_DEPTH, 1.0)
            as f32;
    assert!(
        contrast.log2() < 0.5 * diffuse_share.log2(),
        "shadow cores at {contrast} of sunlit ground, diffuse share {diffuse_share}",
    );
}

/// A view across the terminator partly adapts each side to the other: its
/// night side shows darker than in a view of the night alone, and its
/// twilight side brighter than in a view reaching into daylight.
#[test]
fn a_view_across_the_terminator_partly_adapts_each_side() {
    let (width, height) = (320, 200);
    let view_height_m = 8000.0_f32;
    let half_width_m = 0.5 * view_height_m * width as f32 / height as f32;
    let center_x_m = 16_000.0_f32;
    let render = |name: &str, x_m: f32| {
        let x = x_m.to_string();
        let view_height = view_height_m.to_string();
        let width = width.to_string();
        let height = height.to_string();
        luminances(
            &capture(
                name,
                &view("scene", [&width, &height], [&x, "0", &view_height], "0"),
            )
            .rgba,
        )
    };
    let across = render("terminator-across", center_x_m);
    let night = render("terminator-night", center_x_m + half_width_m);
    let day = render("terminator-day", center_x_m - half_width_m);
    let night_beside_day = half_mean(&across, width, true);
    let night_alone = half_mean(&night, width, false);
    let twilight_beside_night = half_mean(&across, width, false);
    let twilight_beside_day = half_mean(&day, width, true);
    assert!(
        night_beside_day < 0.9 * night_alone,
        "night {night_beside_day} beside day, {night_alone} alone",
    );
    assert!(
        twilight_beside_night > 1.5 * twilight_beside_day,
        "twilight {twilight_beside_night} beside night, {twilight_beside_day} beside day",
    );
}

fn adapting_field_stops(capture: &Capture) -> Vec<f32> {
    capture.derived["adaptingFieldStops"]
        .as_array()
        .unwrap()
        .iter()
        .map(|stops| stops.as_f64().unwrap() as f32)
        .collect()
}

#[test]
fn cone_background_follows_the_physical_neural_response_as_the_view_pans() {
    let day = ["-400", "0", "8000"];
    let dusk = ["6000", "0", "8000"];
    let field = |name: &str, camera, extra: &[&str]| {
        adapting_field_stops(&capture(
            name,
            &with(view("scene_production", ["320", "200"], camera, "0"), extra),
        ))
    };
    let from = field("neural-day", day, &[]);
    let to = field("neural-dusk", dusk, &[]);
    let panned = field(
        "neural-pan",
        dusk,
        &["--prior-view", &day.join(","), "--adaptation-seconds", "1"],
    );
    let mut largest_change = 0.0_f32;
    for ((from, to), actual) in from.iter().zip(&to).zip(&panned) {
        largest_change = largest_change.max((from - to).abs());
        let expected = (to.exp2() + (from.exp2() - to.exp2()) * (-1.0_f32 / 0.08).exp()).log2();
        assert!(
            (actual - expected).abs() < 0.001,
            "{actual} stops, expected {expected}"
        );
    }
    assert!(
        largest_change > 1.0,
        "fixture changes only {largest_change} stops"
    );
}

#[test]
fn pigment_recovers_and_bleaches_with_the_physical_kinetics() {
    let day = ["22000", "2800", "15"];
    let night = ["-10500", "2800", "15"];
    let state = |name: &str, camera, extra: &[&str]| -> [f32; 4] {
        let capture = capture(
            name,
            &with(
                view("scene_production", ["160", "100"], camera, "57600"),
                extra,
            ),
        );
        std::array::from_fn(|channel| {
            capture.derived["eyeAdaptationState"][channel]
                .as_f64()
                .unwrap() as f32
        })
    };
    let settled_day = state("pigment-day", day, &[]);
    let settled_night = state("pigment-night", night, &[]);
    let recovering = state(
        "pigment-recovery",
        night,
        &[
            "--prior-view",
            &day.join(","),
            "--adaptation-seconds",
            "400",
        ],
    );
    let bleaching = state(
        "pigment-bleaching",
        day,
        &[
            "--prior-view",
            &night.join(","),
            "--adaptation-seconds",
            "0.03",
        ],
    );
    for (from, to, actual, seconds) in [
        (settled_day, settled_night, recovering, 400.0),
        (settled_night, settled_day, bleaching, 0.03),
    ] {
        for (background, pigment, regeneration, bleaching) in
            [(0, 2, 400.0, 16.0), (1, 3, 110.0, 2.2e8)]
        {
            let rate = 1.0 / regeneration + to[background] / bleaching;
            let expected = to[pigment] + (from[pigment] - to[pigment]) * (-seconds * rate).exp();
            assert!(
                (actual[pigment] - expected).abs() < 1e-5,
                "pigment {pigment}: {}, expected {expected}",
                actual[pigment]
            );
        }
    }
    let once = state(
        "pigment-once",
        night,
        &["--prior-view", &day.join(","), "--adaptation-seconds", "1"],
    );
    let split = state(
        "pigment-split",
        night,
        &[
            "--prior-view",
            &day.join(","),
            "--prior-view",
            &night.join(","),
            "--adaptation-seconds",
            "0.5",
        ],
    );
    for channel in 0..4 {
        assert!(
            (once[channel] - split[channel]).abs() < 1e-5 * once[channel].abs().max(1.0),
            "split state {channel}: {} versus {}",
            once[channel],
            split[channel]
        );
    }
}

/// The eye adapts to the mean light over its adapting field, as CIE defines
/// adapting luminance, so a field half in daylight adapts to about half of
/// daylight. In a matte grey whole-world view across the terminator, the day
/// side shows within a small factor of a view of daylight alone, and the night
/// side no brighter than a view of the night alone.
#[test]
fn a_view_of_day_and_night_adapts_to_their_mean_light() {
    let (width, height) = (320, 200);
    // Mean luminance over 6 km of world east to west around `center_x_m`,
    // and 6 km about the equator, in a view centred on the equator.
    let region = |name: &str, camera_x_m: f32, view_height_m: f32, center_x_m: f32| {
        let (camera_x, view_height) = (camera_x_m.to_string(), view_height_m.to_string());
        let size = [width.to_string(), height.to_string()];
        let capture = capture(
            name,
            &view(
                "scene_neutral",
                [&size[0], &size[1]],
                [&camera_x, "0", &view_height],
                "0",
            ),
        );
        let metres_per_pixel = view_height_m / height as f32;
        let luminance = luminances(&capture.rgba);
        let pixels: Vec<f32> = (0..width * height)
            .filter(|pixel| {
                let x_m = camera_x_m
                    + ((pixel % width) as f32 + 0.5 - 0.5 * width as f32) * metres_per_pixel;
                let y_m = ((pixel / width) as f32 + 0.5 - 0.5 * height as f32) * metres_per_pixel;
                (x_m - center_x_m).abs() < 3000.0 && y_m.abs() < 3000.0
            })
            .map(|pixel| luminance[pixel])
            .collect();
        mean(&pixels)
    };
    let (day_x_m, night_x_m) = (-5000.0, 30_000.0);
    let day_beside_night = region("whole-world-day", 10_600.0, 32_000.0, day_x_m);
    let night_beside_day = region("whole-world-night", 10_600.0, 32_000.0, night_x_m);
    let day_alone = region("day-alone", day_x_m, 8000.0, day_x_m);
    let night_alone = region("night-alone", night_x_m, 8000.0, night_x_m);
    let day_ratio = day_beside_night / day_alone;
    assert!(
        (1.0 / 1.6..=1.6).contains(&day_ratio),
        "day beside night at {day_ratio} of day alone",
    );
    assert!(
        night_beside_day <= night_alone,
        "night beside day {night_beside_day}, alone {night_alone}",
    );
}

/// Linear light of an 8-bit sRGB pixel.
fn linear_rgb(pixel: &[u8]) -> [f32; 3] {
    [0, 1, 2].map(|channel| srgb_channel_to_linear(pixel[channel]))
}

/// Mean linear light over the middle third of a view along each axis, where
/// the adapting field differs least from its value at the view's centre.
fn central_mean_light(rgba: &[u8], width: usize) -> [f32; 3] {
    let pixels = rgba.as_chunks::<4>().0;
    let height = pixels.len() / width;
    let mut sum = [0.0; 3];
    let mut count = 0.0;
    for row in height / 3..height * 2 / 3 {
        for column in width / 3..width * 2 / 3 {
            let light = linear_rgb(&pixels[row * width + column]);
            for channel in 0..3 {
                sum[channel] += light[channel];
            }
            count += 1.0;
        }
    }
    sum.map(|channel| channel / count)
}

/// Departure of a light's colour from the display's white: its linear
/// channels at unit luminance, less one.
fn tint(light: [f32; 3]) -> [f32; 3] {
    let luminance = 0.2126 * light[0] + 0.7152 * light[1] + 0.0722 * light[2];
    light.map(|channel| channel / luminance - 1.0)
}

/// Share of an unadapted light's tint that a displayed light keeps, along the
/// unadapted tint, and the size of the unadapted tint.
fn remaining_tint(displayed: [f32; 3], unadapted: [f32; 3]) -> (f32, f32) {
    let (displayed, unadapted) = (tint(displayed), tint(unadapted));
    let dot = |a: [f32; 3], b: [f32; 3]| a.iter().zip(&b).map(|(a, b)| a * b).sum::<f32>();
    (
        dot(displayed, unadapted) / dot(unadapted, unadapted),
        dot(unadapted, unadapted).sqrt(),
    )
}

/// CIECAM16's degree of chromatic adaptation for an average surround at the
/// adapting luminance `adapting_luminance`, in cd/m² (CIE 248:2022).
fn degree_of_adaptation(adapting_luminance: f32) -> f32 {
    1.0 - ((-adapting_luminance - 42.0) / 92.0).exp() / 3.6
}

/// CIECAM's adapting luminance, in cd/m², of a view adapted to `light`, in
/// scene light: that light on a 20% grey.
fn adapting_luminance(light: f32) -> f32 {
    0.2 * light * game::ZENITH_DAYLIGHT_LUX / std::f32::consts::PI
}

/// Open sea west of the island at (-8950, 800), at a 3 km view, where the
/// light falls alike across the view's centre.
const OPEN_SEA: [&str; 3] = ["-15000", "800", "3000"];

/// The adapting white of each adapting-field texel, row by row from the top.
fn adapting_field_whites(capture: &Capture) -> Vec<[f32; 3]> {
    capture.derived["adaptingFieldWhite"]
        .as_array()
        .expect("the sidecar should record the adapting field's white")
        .iter()
        .map(|white| std::array::from_fn(|channel| white[channel].as_f64().unwrap() as f32))
        .collect()
}

/// An eye adapted to clear noon daylight sees a neutral surface neutral,
/// though sunlight through the clear sky is visibly warmer than the display's
/// white. The light's colour has three channels, so a neutral surface under
/// the adapting white maps to the display's white exactly; what remains is
/// 8-bit output quantization, under one level at mid grey.
#[test]
fn a_neutral_surface_shows_neutral_under_clear_noon_daylight() {
    let arguments = view("scene_neutral", ["160", "100"], OPEN_SEA, "1827600");
    let adapted = capture("noon-neutral", &arguments);
    let unadapted = capture(
        "noon-unadapted",
        &with(arguments.clone(), &["--fixed-adaptation"]),
    );
    let (remaining, unadapted_tint) = remaining_tint(
        central_mean_light(&adapted.rgba, 160),
        central_mean_light(&unadapted.rgba, 160),
    );
    assert!(unadapted_tint > 0.1, "noon light's tint {unadapted_tint}");
    assert!(
        remaining.abs() < 0.03,
        "a neutral surface keeps {remaining} of noon light's tint",
    );
}

/// The cones adapt to a 2856 K illuminant by CIECAM16's degree of adaptation
/// for their adapting luminance: a grey under it keeps the share of its tint
/// that adaptation leaves incomplete, nearly none in daylight and about a
/// sixth in moonlight, where the degree settles at its lower limit.
#[test]
fn cones_adapt_to_a_coloured_illuminant_by_their_degree_of_adaptation() {
    let illuminant = [1.844_92, 0.826_22, 0.233_44];
    let mut remaining_by_gain = Vec::new();
    for gain in ["1", "150", "160000"] {
        let image = capture(
            &format!("illuminant-a-{gain}"),
            &[
                "--diagnostic",
                &format!("chromatic_adaptation_{gain}"),
                "--width",
                "1",
                "--height",
                "1",
            ],
        )
        .rgba;
        let (remaining, _) = remaining_tint(linear_rgb(&image), illuminant);
        let light = gain
            .parse::<f32>()
            .unwrap()
            .powf(1.0 / (browser::ADAPTED_BRIGHTNESS_EXPONENT - 1.0));
        let expected = 1.0 - degree_of_adaptation(adapting_luminance(light));
        assert!(
            (remaining - expected).abs() < 0.01,
            "gain {gain}: keeps {remaining} of the tint, expected {expected}",
        );
        remaining_by_gain.push(remaining);
    }
    assert!(
        remaining_by_gain[2] > remaining_by_gain[0] + 0.1,
        "{remaining_by_gain:?}"
    );
}

/// Two degrees after sunset, open sea takes only the clear sky's light, whose
/// colour the eye adapts to incompletely: a neutral surface keeps the share
/// of that light's tint that CIECAM16's degree of adaptation for the view's
/// adapting luminance leaves. The narrow view keeps the Sun's depression
/// within a degree across it on the small world.
#[test]
fn a_neutral_surface_after_sunset_keeps_the_tint_incomplete_adaptation_leaves() {
    let camera = ["-15000", "800", "300"];
    let arguments = view("scene_neutral", ["160", "100"], camera, "1330949");
    let adapted = capture("twilight-neutral", &arguments);
    let unadapted = capture(
        "twilight-unadapted",
        &with(arguments.clone(), &["--fixed-adaptation"]),
    );
    let (remaining, unadapted_tint) = remaining_tint(
        central_mean_light(&adapted.rgba, 160),
        central_mean_light(&unadapted.rgba, 160),
    );
    let degree = degree_of_adaptation(adapting_luminance(adapting_light(&adapted)));
    assert!(unadapted_tint > 0.1, "twilight's tint {unadapted_tint}");
    assert!(degree < 0.95, "degree of adaptation {degree}");
    assert!(
        (remaining - (1.0 - degree)).abs() < 0.02,
        "keeps {remaining} of the tint, degree of adaptation {degree}",
    );
}

/// After the view pans from daylight to dusk, each texel's adapting white
/// eases toward the dusk light's colour with chromatic adaptation's 26 s time
/// constant (Fairchild and Reniff 1995), far slower than brightness.
#[test]
fn the_adapting_white_follows_chromatic_adaptations_time_course() {
    let day = ["-400", "0", "8000"];
    let dusk = ["6000", "0", "8000"];
    let field = |name: &str, camera, extra: &[&str]| {
        adapting_field_whites(&capture(
            name,
            &with(view("scene_production", ["320", "200"], camera, "0"), extra),
        ))
    };
    let settled_day = field("white-day", day, &[]);
    let settled_dusk = field("white-dusk", dusk, &[]);
    let panned = field(
        "white-to-dusk",
        dusk,
        &["--prior-view", &day.join(","), "--adaptation-seconds", "26"],
    );
    let remaining = (-1.0_f32).exp();
    let mut largest_change = 0.0_f32;
    for texel in 0..panned.len() {
        for channel in 0..3 {
            let (from, to) = (settled_day[texel][channel], settled_dusk[texel][channel]);
            let expected = to + (from - to) * remaining;
            largest_change = largest_change.max((from - to).abs());
            assert!(
                (panned[texel][channel] - expected).abs() < 0.002,
                "texel {texel} channel {channel}: {}, expected {expected}",
                panned[texel][channel],
            );
        }
    }
    assert!(largest_change > 0.05, "whites change by {largest_change}");
}
