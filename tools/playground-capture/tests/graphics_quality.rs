//! Lower graphics tiers keep what players navigate by: shorelines, shallow
//! water, the sea-ice edge, and night and storm darkening match the high tier.
//! Each check also runs on a gameplay-affecting change that it must catch.

use std::{
    fs,
    io::BufReader,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

use browser::{PlaceView, find_place};
use game::{
    celestial_lighting, procedural_terrain_elevation_m, procedural_weather,
    procedural_world_environment, world_celestial_conditions,
};
use rapier2d_f64::glamx::Vec2 as Vector;
use simulation::{TICKS_PER_SECOND, WorldGeometry};

const SEED: u64 = 0x5eed;
const WIDTH: usize = 640;
const HEIGHT: usize = 360;
const LOWER_TIERS: [&str; 2] = ["medium", "low"];
/// Pixels whose water classification may differ, 0.01% of the image.
const MAXIMUM_RECLASSIFIED_PIXELS: usize = WIDTH * HEIGHT / 10_000;
/// 99th percentile of 8×8-pixel mean water color changes, in 8-bit levels.
/// Appearance detail averages out over a block; moved shallows do not.
const MAXIMUM_SHALLOW_TINT_LEVELS: f64 = 2.0;
const MAXIMUM_MEAN_LUMINANCE_CHANGE: f64 = 0.01;
/// 99th percentile of relative block mean luminance changes.
const MAXIMUM_REGIONAL_LUMINANCE_CHANGE: f64 = 0.05;
/// The pixels a region spans where the comparison hides the water surface's
/// reflection, which shows the waves a tier draws.
const REGION_PIXELS: usize = 16;
/// The longest wave the short-wave tiles draw, their 18 m octave reaching half
/// an octave longer; a lower tier may leave waves up to this long unresolved.
const LONGEST_TILE_WAVELENGTH_M: f64 = 25.5;

/// Hides the water surface's reflection, whose glint sparkles where a tier's
/// resolved waves put them; their mean reflection is tier-independent.
const WITHOUT_SURFACE_REFLECTION: [&str; 2] = ["--water-material-colors", "1,1,0,0"];
/// Turns caustics off, and with them the kelp they draw: both are High-only
/// features, so the tier comparison leaves them out.
const WITHOUT_CAUSTICS_OR_KELP: [&str; 2] = ["--caustics", "off"];
/// Removes every material color except the water body, leaving land, ice, and
/// the bed beneath water, which takes the land's colors, black.
const WATER_ONLY: [&str; 6] = [
    "--land-material-colors",
    "0,0,0,0",
    "--solid-material-colors",
    "0,0,0,0",
    WITHOUT_SURFACE_REFLECTION[0],
    WITHOUT_SURFACE_REFLECTION[1],
];

#[derive(Clone, Copy)]
struct View {
    camera_m: [f32; 2],
    view_height_m: f32,
    world_time_seconds: f64,
}

fn reef_coast() -> View {
    let coast_m = rugged_coast_m();
    View {
        camera_m: [coast_m.x, coast_m.y],
        view_height_m: 240.0,
        world_time_seconds: 37.0,
    }
}

/// The first shoreline crossing along the reef coast's middle row.
fn rocky_shore() -> View {
    let coast_m = rugged_coast_m();
    let is_land =
        |x_m| procedural_terrain_elevation_m(world(), SEED, Vector::new(x_m, coast_m.y)) >= 0.0;
    let shore_x_m = (0..1_000)
        .map(|step| coast_m.x - 240.0 + 0.5 * step as f32)
        .find(|&x_m| is_land(x_m) != is_land(x_m + 0.5))
        .expect("the reef coast's middle row should cross the shoreline");
    View {
        camera_m: [shore_x_m, coast_m.y],
        view_height_m: 60.0,
        world_time_seconds: 37.0,
    }
}

fn moonlit_coast() -> View {
    moonlit(View {
        view_height_m: 400.0,
        ..reef_coast()
    })
}

/// The view at the first dry hour whose night has a high, bright Moon.
fn moonlit(view: View) -> View {
    let position_m = Vector::new(view.camera_m[0], view.camera_m[1]);
    let world_time_seconds = (0..28 * 24)
        .map(|hour| f64::from(hour) * 3_600.0)
        .find(|&world_time_seconds| {
            let light = celestial_lighting(world_celestial_conditions(
                world(),
                world_time_seconds,
                position_m,
            ));
            light.sun_direction[2] < -0.2
                && light.moon_direction[2] > 0.7
                && light.moon_intensity > 0.65 * game::FULL_MOON_SUNLIGHT_RATIO
                && procedural_weather(
                    world(),
                    SEED,
                    (world_time_seconds * TICKS_PER_SECOND as f64) as u64,
                    position_m,
                )
                .rain_intensity
                    == 0.0
        })
        .expect("a lunar month should have a dry moonlit night");
    View {
        world_time_seconds,
        ..view
    }
}

/// A northern summer ice edge across open water beside an ice-free shore, found
/// by scanning meridians 500 m apart for where polar sea ice closes.
fn summer_ice_edge() -> View {
    let world_time_seconds = 15_595_200.0;
    let tick = (world_time_seconds * TICKS_PER_SECOND as f64) as u64;
    let is_land = |position_m| procedural_terrain_elevation_m(world(), SEED, position_m) >= 0.0;
    let is_sea_ice = |position_m| {
        !is_land(position_m)
            && procedural_world_environment(world(), SEED, tick, position_m)
                .surface_climate
                .polar_ice_closure
                > 0.5
    };
    let (half_width_m, half_height_m) = (2_133.0, 1_200.0);
    let camera_m = (0..128)
        .filter_map(|meridian| {
            let x_m = 500.0 * meridian as f32 - 0.5 * world().width_m() as f32;
            let edge_y_m = (0..128)
                .map(|step| 0.3 * world().height_m() as f32 + 100.0 * step as f32)
                .find(|&y_m| is_sea_ice(Vector::new(x_m, y_m)))?;
            Some(Vector::new(x_m, edge_y_m - 0.6 * half_height_m))
        })
        .find(|&center_m| {
            let is_open_water = |position_m| !is_land(position_m) && !is_sea_ice(position_m);
            let open_shore = (0..43 * 24)
                .filter(|index| {
                    let position_m = center_m
                        + Vector::new(
                            100.0 * (index % 43) as f32 - half_width_m,
                            100.0 * (index / 43) as f32 - half_height_m,
                        );
                    is_land(position_m)
                        && [Vector::X, Vector::NEG_X, Vector::Y, Vector::NEG_Y]
                            .into_iter()
                            .any(|step| is_open_water(position_m + 100.0 * step))
                })
                .count();
            open_shore >= 10
        })
        .expect("a summer ice edge should pass an ice-free shore");
    View {
        camera_m: [camera_m.x, camera_m.y],
        view_height_m: 2400.0,
        world_time_seconds,
    }
}

/// Heavy rain at noon over deep water, under a deck that fills the sky toward
/// the Sun.
fn storm() -> View {
    let start = PlaceView {
        center_m: Vector::ZERO,
        // A Sun 60 degrees up shines through the deck, 3.6 km up, at most 1.5 km
        // aside.
        height_m: 3_600.0,
        world_time_seconds: 63_637.0,
    };
    let conditions = "depth=20.. sun=60.. rain=4.. upper-cloud=0.9.. upper-cloud-area=1"
        .parse()
        .unwrap();
    let found = find_place(SEED, start, &conditions)
        .expect("the world should have a daytime storm over water");
    View {
        camera_m: found.center_m.to_array(),
        view_height_m: 240.0,
        world_time_seconds: found.world_time_seconds,
    }
}

/// A coast in daylight at 37 s that reefs and rocks break up.
fn rugged_coast_m() -> Vector {
    let start = PlaceView {
        center_m: Vector::new(-11_500.0, -8_000.0),
        height_m: 240.0,
        world_time_seconds: 37.0,
    };
    let coast_m = find_place(SEED, start, &"shores=12..".parse().unwrap())
        .expect("the world should have a rugged coast")
        .center_m;
    let sky = celestial_lighting(world_celestial_conditions(world(), 37.0, coast_m));
    assert!(sky.sun_direction[2] > 0.5, "{coast_m} is not in daylight");
    coast_m
}

fn world() -> WorldGeometry {
    WorldGeometry::default()
}

#[derive(Debug)]
struct WaterComparison {
    reclassified_pixels: usize,
    shallow_tint_p99_levels: f64,
}

impl WaterComparison {
    fn matches(&self) -> bool {
        self.reclassified_pixels <= MAXIMUM_RECLASSIFIED_PIXELS
            && self.shallow_tint_p99_levels <= MAXIMUM_SHALLOW_TINT_LEVELS
    }
}

#[derive(Debug)]
struct LightComparison {
    mean_luminance_change: f64,
    regional_luminance_change_p99: f64,
}

impl LightComparison {
    fn matches(&self) -> bool {
        self.mean_luminance_change <= MAXIMUM_MEAN_LUMINANCE_CHANGE
            && self.regional_luminance_change_p99 <= MAXIMUM_REGIONAL_LUMINANCE_CHANGE
    }
}

#[test]
fn lower_tiers_keep_the_water_of_a_reef_coast() {
    assert_lower_tiers_keep_water(&reef_coast());
}

#[test]
fn lower_tiers_keep_the_water_of_a_rocky_shore() {
    assert_lower_tiers_keep_water(&rocky_shore());
}

#[test]
fn lower_tiers_keep_the_water_of_a_summer_ice_edge() {
    assert_lower_tiers_keep_water(&summer_ice_edge());
}

#[test]
fn lower_tiers_keep_the_water_of_a_moonlit_coast() {
    assert_lower_tiers_keep_water(&moonlit_coast());
}

#[test]
fn a_moved_ice_edge_counts_as_changed_water() {
    // A week of summer retreat moves the ice edge across open water.
    let summer_ice_edge = summer_ice_edge();
    let a_week_later = View {
        world_time_seconds: summer_ice_edge.world_time_seconds + 7.0 * 86_400.0,
        ..summer_ice_edge
    };
    let moved_ice_edge = compare_water(
        &capture_water(&summer_ice_edge, &[]),
        &capture_water(&a_week_later, &[]),
    );
    assert!(!moved_ice_edge.matches(), "{moved_ice_edge:?}");
}

/// Compares the shorelines, shallow water and ice edge that the view shows.
fn assert_lower_tiers_keep_water(view: &View) {
    let high = capture_water(view, &WITHOUT_CAUSTICS_OR_KELP);
    for quality in LOWER_TIERS {
        let comparison = compare_water(&high, &capture_water(view, &["--quality", quality]));
        assert!(
            comparison.matches(),
            "{quality} at {:?}: {comparison:?}",
            view.camera_m
        );
    }
    // Coastal relief carries reefs, rocks, and fine shorelines, as dropped
    // terrain octaves would remove them.
    let without_coastal_relief = compare_water(
        &high,
        &capture_water(
            view,
            &[
                &WITHOUT_CAUSTICS_OR_KELP[..],
                &["--landscape-visibility", "0,1,1,1"],
            ]
            .concat(),
        ),
    );
    assert!(
        !without_coastal_relief.matches(),
        "control at {:?}: {without_coastal_relief:?}",
        view.camera_m
    );
}

#[test]
fn lower_tiers_keep_night_and_storm_darkening() {
    // Each control removes the light or shadow its view's darkening rests on.
    // Moonlight darkens every surface alike, so the moonlit views leave out the
    // moonglade's sparkle; the storm's darkening of open water shows in the
    // glint and sky reflection its clouds remove.
    // The storm's regions span the longest wave a tier may leave unresolved,
    // so they compare its darkening rather than where its waves glint.
    let lost_moonlight = ["--light-contributions", "1,0,1,1"];
    let lost_storm_darkening = ["--cloud-shadows", "0"];
    let storm = storm();
    let storm_region_pixels = (LONGEST_TILE_WAVELENGTH_M / f64::from(storm.view_height_m)
        * HEIGHT as f64)
        .ceil() as usize;
    for (view, shown, control, region_pixels) in [
        (
            moonlit_coast(),
            &WITHOUT_SURFACE_REFLECTION[..],
            lost_moonlight,
            REGION_PIXELS,
        ),
        (
            moonlit(rocky_shore()),
            &WITHOUT_SURFACE_REFLECTION[..],
            lost_moonlight,
            REGION_PIXELS,
        ),
        (storm, &[][..], lost_storm_darkening, storm_region_pixels),
    ] {
        let high = capture(&view, shown);
        for quality in LOWER_TIERS {
            let comparison = compare_light(
                &high,
                &capture(&view, &[shown, &["--quality", quality]].concat()),
                region_pixels,
            );
            assert!(
                comparison.matches(),
                "{quality} at {:?}: {comparison:?}",
                view.camera_m
            );
        }
        let changed = compare_light(
            &high,
            &capture(&view, &[shown, &control].concat()),
            region_pixels,
        );
        assert!(
            !changed.matches(),
            "control at {:?}: {changed:?}",
            view.camera_m
        );
    }
}

fn compare_water(high: &[u8], other: &[u8]) -> WaterComparison {
    let is_water = |pixel: &[u8; 4]| pixel[..3].iter().any(|channel| *channel > 0);
    let reclassified_pixels = high
        .as_chunks::<4>()
        .0
        .iter()
        .zip(other.as_chunks::<4>().0)
        .filter(|(high, other)| is_water(high) != is_water(other))
        .count();
    let channel_blocks = |image: &[u8], channel: usize| {
        block_means(
            &image
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| f64::from(pixel[channel]))
                .collect::<Vec<_>>(),
            8,
        )
    };
    let mut tint_changes = vec![0.0_f64; (WIDTH / 8) * (HEIGHT / 8)];
    for channel in 0..3 {
        for ((change, high), other) in tint_changes
            .iter_mut()
            .zip(channel_blocks(high, channel))
            .zip(channel_blocks(other, channel))
        {
            *change = change.max((high - other).abs());
        }
    }
    WaterComparison {
        reclassified_pixels,
        shallow_tint_p99_levels: percentile_99(tint_changes),
    }
}

fn compare_light(high: &[u8], other: &[u8], region_pixels: usize) -> LightComparison {
    let high = luminance(high);
    let other = luminance(other);
    let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len() as f64;
    let regional_changes = block_means(&high, region_pixels)
        .into_iter()
        .zip(block_means(&other, region_pixels))
        .map(|(high, other)| (other - high).abs() / high.max(1.0e-4))
        .collect();
    LightComparison {
        mean_luminance_change: (mean(&other) - mean(&high)).abs() / mean(&high),
        regional_luminance_change_p99: percentile_99(regional_changes),
    }
}

fn luminance(image: &[u8]) -> Vec<f64> {
    let linear = |encoded: u8| {
        let encoded = f64::from(encoded) / 255.0;
        if encoded <= 0.04045 {
            encoded / 12.92
        } else {
            ((encoded + 0.055) / 1.055).powf(2.4)
        }
    };
    image
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| {
            0.2126 * linear(pixel[0]) + 0.7152 * linear(pixel[1]) + 0.0722 * linear(pixel[2])
        })
        .collect()
}

fn block_means(values: &[f64], block: usize) -> Vec<f64> {
    let (columns, rows) = (WIDTH / block, HEIGHT / block);
    let mut means = vec![0.0; columns * rows];
    for (index, value) in values.iter().enumerate() {
        let (x, y) = (index % WIDTH / block, index / WIDTH / block);
        if x < columns && y < rows {
            means[y * columns + x] += value / (block * block) as f64;
        }
    }
    means
}

fn percentile_99(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[(values.len() - 1) * 99 / 100]
}

/// Water's body over the bed beneath it, its surface reflection hidden, with
/// every pixel that `WATER_ONLY` leaves black, land and ice, black.
fn capture_water(view: &View, arguments: &[&str]) -> Vec<u8> {
    let water = capture(view, &[&WATER_ONLY[..], arguments].concat());
    let mut shown = capture(view, &[&WITHOUT_SURFACE_REFLECTION[..], arguments].concat());
    for (pixel, mask) in shown
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(water.as_chunks::<4>().0)
    {
        if mask[..3] == [0, 0, 0] {
            pixel[..3].fill(0);
        }
    }
    shown
}

fn capture(view: &View, arguments: &[&str]) -> Vec<u8> {
    let camera_x = view.camera_m[0].to_string();
    let camera_y = view.camera_m[1].to_string();
    let view_height = view.view_height_m.to_string();
    let world_time = view.world_time_seconds.to_string();
    let view_arguments = [
        "--camera-x",
        &camera_x,
        "--camera-y",
        &camera_y,
        "--view-height",
        &view_height,
        "--world-time",
        &world_time,
    ];
    // Tests running in parallel may capture the same view.
    static CAPTURES: AtomicUsize = AtomicUsize::new(0);
    let output = std::env::temp_dir().join(format!(
        "pyboat-graphics-quality-{}-{}.png",
        std::process::id(),
        CAPTURES.fetch_add(1, Ordering::Relaxed),
    ));
    let capture = Command::new(env!("CARGO_BIN_EXE_playground-capture"))
        .args([
            "--width",
            &WIDTH.to_string(),
            "--height",
            &HEIGHT.to_string(),
            "--seed",
            "0x5eed",
            "--output",
            output.to_str().unwrap(),
        ])
        .args(view_arguments)
        .args(arguments)
        .output()
        .expect("headless capture should start");
    assert!(
        capture.status.success(),
        "{}",
        String::from_utf8_lossy(&capture.stderr),
    );
    let decoder = png::Decoder::new(BufReader::new(fs::File::open(&output).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut bytes).unwrap();
    bytes.truncate(info.buffer_size());
    fs::remove_file(&output).unwrap();
    fs::remove_file(output.with_extension("json")).unwrap();
    bytes
}
