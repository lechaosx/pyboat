use std::{fs, io::BufReader, process::Command};

use game::{
    Waterplane, celestial_lighting, dinghy_parameters, hull_wave_fit_of_sea,
    procedural_water_depth_m, procedural_water_height_m, procedural_world_environment,
    world_celestial_conditions,
};
use rapier2d_f64::glamx::Vec2 as Vector;
use rapier2d_f64::prelude::Rotation as PhysicsRotation;
use simulation::{WorldGeometry, hull_outline_m};

const SEED: u64 = 0x5eed;
const WORLD_TIME_SECONDS: f64 = 43_200.0;

struct View {
    camera_m: [f32; 2],
    view_height_m: f32,
    size: (u32, u32),
}

fn capture(view: &View, extra: &[&str], name: &str) -> Vec<u8> {
    let output = std::env::temp_dir().join(format!(
        "pyboat-boats-{}-{name}-{:08x}-{:08x}.png",
        std::process::id(),
        view.camera_m[0].to_bits(),
        view.camera_m[1].to_bits(),
    ));
    let capture = Command::new(env!("CARGO_BIN_EXE_playground-capture"))
        .args([
            "--diagnostic",
            "scene_production",
            "--seed",
            &SEED.to_string(),
            "--world-time",
            &WORLD_TIME_SECONDS.to_string(),
            "--width",
            &view.size.0.to_string(),
            "--height",
            &view.size.1.to_string(),
            "--camera-x",
            &view.camera_m[0].to_string(),
            "--camera-y",
            &view.camera_m[1].to_string(),
            "--view-height",
            &view.view_height_m.to_string(),
            "--output",
            output.to_str().unwrap(),
        ])
        .args(extra)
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

/// Pixels that a boat at `boat_m` heading along world x changes in `view`.
fn boat_pixels(view: &View, boat_m: Vector) -> usize {
    let boat = format!("{},{},0", boat_m.x, boat_m.y);
    let without = capture(view, &[], "without");
    let with = capture(view, &["--boat", &boat], "with");
    without
        .chunks(4)
        .zip(with.chunks(4))
        .filter(|(a, b)| a != b)
        .count()
}

/// The hull's plan area in pixels of `view`, at its sea-level scale.
fn hull_pixels(view: &View) -> f32 {
    let hull = dinghy_parameters().hull;
    let pixel_m = view.view_height_m / view.size.1 as f32;
    (hull.length_m * hull.beam_m) as f32 / (pixel_m * pixel_m)
}

fn assert_afloat(boat_m: Vector) {
    let depth_m =
        procedural_water_depth_m(WorldGeometry::default(), SEED, WORLD_TIME_SECONDS, boat_m);
    assert!(
        f64::from(depth_m) > dinghy_parameters().draft_m,
        "water {depth_m} m deep at {boat_m:?}"
    );
}

/// The elevation of the terrain depth's surface at the image centre.
fn terrain_depth_elevation_at_centre_m(view: &View) -> f32 {
    let elevations = std::env::temp_dir().join(format!(
        "pyboat-boats-{}-elevations-{:08x}.f32",
        std::process::id(),
        view.camera_m[0].to_bits(),
    ));
    capture(
        view,
        &["--terrain-elevations", elevations.to_str().unwrap()],
        "elevations",
    );
    let bytes = fs::read(&elevations).unwrap();
    fs::remove_file(&elevations).unwrap();
    let (width, height) = view.size;
    let index = 4 * ((height / 2) * width + width / 2) as usize;
    f32::from_le_bytes(bytes[index..index + 4].try_into().unwrap())
}

#[test]
fn land_leaning_toward_the_camera_hides_a_boat_behind_it() {
    // The tall island's peak leans over the water east of it in a 2 km view.
    let view = View {
        camera_m: [-30_600.0, 10_600.0],
        view_height_m: 2_000.0,
        size: (1920, 1080),
    };
    let behind_m = Vector::new(-28_952.0, 10_544.0);
    let open_m = Vector::new(-32_330.0, 9_730.0);
    assert_afloat(behind_m);
    assert_afloat(open_m);
    let open = boat_pixels(&view, open_m);
    assert!(open > 0, "the boat in open water changes no pixel");
    assert_eq!(boat_pixels(&view, behind_m), 0);
}

#[test]
fn a_boat_against_a_steep_shore_stays_visible() {
    // The terrain depth's landform mesh interpolates across the waterline and
    // stands above the water here.
    let boat_m = Vector::new(-31_649.0, 10_339.0);
    let view = View {
        camera_m: [boat_m.x, boat_m.y],
        view_height_m: 15.0,
        size: (480, 270),
    };
    assert_afloat(boat_m);
    let mesh_m = terrain_depth_elevation_at_centre_m(&view);
    assert!(mesh_m > 0.5, "terrain depth at {mesh_m} m");
    let pixels = boat_pixels(&view, boat_m) as f32;
    assert!(pixels > 0.5 * hull_pixels(&view), "{pixels} pixels");
}

#[test]
fn a_boat_on_a_dry_beach_stays_visible() {
    let boat_m = Vector::new(-31_733.0, 9_973.0);
    let view = View {
        camera_m: [boat_m.x, boat_m.y],
        view_height_m: 15.0,
        size: (480, 270),
    };
    let depth_m =
        procedural_water_depth_m(WorldGeometry::default(), SEED, WORLD_TIME_SECONDS, boat_m);
    assert_eq!(depth_m, 0.0);
    let pixels = boat_pixels(&view, boat_m) as f32;
    assert!(pixels > 0.5 * hull_pixels(&view), "{pixels} pixels");
}

/// Over deep water of the default world under a Sun above 30 degrees, among
/// 100 clocks and four headings at each of 100 points, where the drawn water
/// stands highest over a drawn hull's outline above the deck plane the boat
/// is drawn at, for a scene of pixel footprint `footprint_m`: the boat's
/// position, clock, heading in radians, and that height. The plane rises with
/// the drawn wind sea fitted over the hull and tilts with the whole sea, swell
/// included. By night a hull would barely differ from the sea around it.
fn highest_water_over_a_hull(footprint_m: f64) -> (Vector, u64, f64, f64) {
    let world = WorldGeometry::default();
    let hull = dinghy_parameters().hull;
    let point = Waterplane {
        heading_rad: 0.0,
        length_m: 0.0,
        beam_m: 0.0,
    };
    let mut highest = (Vector::ZERO, 0, 0.0, f64::NEG_INFINITY);
    for clock in 0..100_u64 {
        let tick = 600 + clock * 14_246_917;
        for index in 0..100 {
            let position_m = Vector::new(
                -30_000.0 + (index % 10) as f32 * 6_011.0 + clock as f32 * 37.0,
                -29_000.0 + (index / 10) as f32 * 5_903.0,
            );
            let sun = celestial_lighting(world_celestial_conditions(
                world,
                tick as f64 / 60.0,
                position_m,
            ))
            .sun_direction;
            if sun[2] < 0.5 {
                continue;
            }
            let sample = procedural_world_environment(world, SEED, tick, position_m);
            if sample.environment.water_depth_m < 20.0 {
                continue;
            }
            for quarter in 0..4 {
                let heading_rad =
                    f64::from(quarter) * std::f64::consts::FRAC_PI_4 + index as f64 * 0.1;
                let fit = hull_wave_fit_of_sea(
                    world,
                    SEED,
                    tick,
                    0.0,
                    position_m,
                    &sample.sea,
                    Waterplane::of_hull(hull, heading_rad),
                    footprint_m,
                );
                let rotation = PhysicsRotation::new(heading_rad);
                for corner_m in hull_outline_m(hull) {
                    let offset_m = rotation.transform_vector(corner_m);
                    let water_m = hull_wave_fit_of_sea(
                        world,
                        SEED,
                        tick,
                        0.0,
                        position_m + offset_m.as_vec2(),
                        &sample.sea,
                        point,
                        footprint_m,
                    )
                    .wind_sea
                    .height_m;
                    let height_m = water_m - fit.wind_sea.height_m - fit.sea.slope.dot(offset_m);
                    if height_m > highest.3 {
                        highest = (position_m, tick, heading_rad, height_m);
                    }
                }
            }
        }
    }
    highest
}

/// Pixels where a channel differs by more than `steps` 8-bit steps.
fn differing_pixels(a: &[u8], b: &[u8], steps: u8) -> usize {
    a.chunks(4)
        .zip(b.chunks(4))
        .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > steps))
        .count()
}

/// Where the drawn water stands highest over a hull's outline above its
/// deck plane, which the undrawn swell tilts, the hull stays wholly in view:
/// in a 30 m view of 540 rows and a 240 m view of 1080, drawing it behind the
/// scene's surfaces gives the picture that drawing it in front of them does.
#[test]
fn the_water_never_hides_an_afloat_hull() {
    for (view_height_m, size) in [(30.0, (960, 540)), (240.0, (1920, 1080))] {
        let footprint_m = f64::from(view_height_m) / f64::from(size.1);
        let (boat_m, tick, heading_rad, height_m) = highest_water_over_a_hull(footprint_m);
        let view = View {
            camera_m: [boat_m.x, boat_m.y],
            view_height_m,
            size,
        };
        let world_time = (tick as f64 / 60.0).to_string();
        let boat = format!("{},{},{}", boat_m.x, boat_m.y, heading_rad.to_degrees());
        let time = ["--world-time", &world_time];
        let hull = [&time[..], &["--boat", &boat, "--boat-hull-only"]].concat();
        let in_front = [&hull[..], &["--boat-unhidden"]].concat();
        let without = capture(&view, &time, "hull-without");
        let behind = capture(&view, &hull, "hull-behind");
        let in_front = capture(&view, &in_front, "hull-in-front");
        // The sea around a boat changes faintly too, which dither turns into
        // single steps scattered over many pixels.
        let shown = differing_pixels(&without, &in_front, 1);
        let hidden = differing_pixels(&behind, &in_front, 0);
        assert!(
            shown as f32 > 0.5 * hull_pixels(&view) && hidden == 0,
            "a {view_height_m} m view: {hidden} of {shown} hull pixels hidden where the water stands {height_m:.3} m over the deck plane at {boat_m:?}, tick {tick}",
        );
    }
}

fn srgb_channel_to_linear(channel: u8) -> f32 {
    let srgb = f32::from(channel) / 255.0;
    if srgb <= 0.040_45 {
        srgb / 12.92
    } else {
        ((srgb + 0.055) / 1.055).powf(2.4)
    }
}

/// On calm water under a clear, low Sun a sail's shadow reaches further than
/// anything else of a boat: one 18 m outside the picture still darkens the water
/// in it.
#[test]
fn a_boat_outside_the_picture_casts_its_shadow_into_it() {
    let seconds = 183_600.0;
    let boat_m = Vector::new(-62_830.0, -770.0);
    assert_afloat(boat_m);
    let conditions = world_celestial_conditions(WorldGeometry::default(), seconds, boat_m);
    let sun = celestial_lighting(conditions).sun_direction;
    let away = -Vector::new(sun[0], sun[1]).normalize();
    let view = View {
        camera_m: (boat_m + 24.0 * away).into(),
        view_height_m: 6.0,
        size: (256, 256),
    };
    let outside_m = (24.0 * away).abs().max_element() - view.view_height_m / 2.0;
    assert!(outside_m > 18.0, "only {outside_m} m outside");
    let broadside = away.perp();
    let heading = broadside.y.atan2(broadside.x).to_degrees();
    let boat = format!("{},{},{heading}", boat_m.x, boat_m.y);
    let time = seconds.to_string();
    let without = capture(&view, &["--world-time", &time], "outside-without");
    let with = capture(
        &view,
        &["--world-time", &time, "--boat", &boat],
        "outside-with",
    );
    let light = |pixel: &[u8]| {
        pixel[..3]
            .iter()
            .map(|&value| u32::from(value))
            .sum::<u32>()
    };
    let darkened = with
        .chunks(4)
        .zip(without.chunks(4))
        .filter(|(with, without)| light(with) + 1 < light(without))
        .count();
    let share = darkened as f32 / (view.size.0 * view.size.1) as f32;
    assert!(share > 0.05, "{share} of the picture darkened");
}

/// Over shallow water that shows its bed, a hull broadside to the Sun shades
/// the bed where refracted light places it: on average over the drawn waves,
/// the shadow its freeboard throws on the surface, moved the water's depth ×
/// tan θ_w further away from the Sun, with the water beside the hull left lit.
#[test]
fn a_boats_shadow_falls_on_the_bed_beside_it_by_the_waters_depth() {
    let world = WorldGeometry::default();
    let world_time_seconds = 1_658_600.0;
    let boat_m = Vector::new(-7_685.0, 891.0);
    let view = View {
        camera_m: [boat_m.x, boat_m.y],
        view_height_m: 15.0,
        size: (960, 540),
    };
    assert_afloat(boat_m);
    let sun = celestial_lighting(world_celestial_conditions(
        world,
        world_time_seconds,
        boat_m,
    ))
    .sun_direction;
    let away = -Vector::new(sun[0], sun[1]).normalize();
    // Snell's law into seawater of refractive index 1.333.
    let sin_refracted = (1.0 - sun[2] * sun[2]).sqrt() / 1.333;
    let tan_refracted = sin_refracted / (1.0 - sin_refracted * sin_refracted).sqrt();
    // The bed point whose beam enters the water at the boat.
    let depth_at = |offset_m: f32| {
        procedural_water_depth_m(world, SEED, world_time_seconds, boat_m + away * offset_m)
    };
    let offset_m = depth_at(depth_at(0.0) * tan_refracted) * tan_refracted;
    let heading_rad = f64::from(away.y.atan2(away.x)) + std::f64::consts::FRAC_PI_2;
    // On the surface the hull's shadow runs from its waterline to its sheer's
    // shadow, freeboard × cot(elevation) further, so it centres half that out.
    let freeboard_m = browser::drawn_boat_pose(
        world,
        SEED,
        world_time_seconds,
        boat_m,
        heading_rad,
        None,
        0.01,
    )
    .sheer_m
        - procedural_water_height_m(world, SEED, world_time_seconds, boat_m);
    let expected_m = offset_m + 0.5 * freeboard_m * (1.0 - sun[2] * sun[2]).sqrt() / sun[2];
    let time = world_time_seconds.to_string();
    let boat = format!("{},{},{}", boat_m.x, boat_m.y, heading_rad.to_degrees());
    let luminance = |rgba: Vec<u8>| -> Vec<f32> {
        rgba.chunks(4)
            .map(|pixel| {
                0.2126 * srgb_channel_to_linear(pixel[0])
                    + 0.7152 * srgb_channel_to_linear(pixel[1])
                    + 0.0722 * srgb_channel_to_linear(pixel[2])
            })
            .collect()
    };
    let without = luminance(capture(&view, &["--world-time", &time], "bed-without"));
    let with = luminance(capture(
        &view,
        &["--world-time", &time, "--boat", &boat, "--boat-hull-only"],
        "bed-with",
    ));
    // The share of the light the boat removes along the line from its centre
    // away from the Sun, through a strip 0.6 m wide, beyond the hull's side.
    let (width, height) = view.size;
    let pixel_m = view.view_height_m / height as f32;
    let index = |point_m: Vector| {
        let column = (width as f32 / 2.0 + point_m.x / pixel_m) as usize;
        let row = (height as f32 / 2.0 - point_m.y / pixel_m) as usize;
        row * width as usize + column
    };
    let side_m = 0.5 * dinghy_parameters().hull.beam_m as f32 + 0.2;
    let darkening: Vec<(f32, f32)> = (0..)
        .map(|step| side_m + step as f32 * pixel_m)
        .take_while(|&distance_m| distance_m < offset_m + 2.5)
        .map(|distance_m| {
            let (mut lit, mut shaded) = (0.0, 0.0);
            for across in -10..=10 {
                let point_m = away * distance_m + away.perp() * (across as f32 * 0.03);
                lit += without[index(point_m)];
                shaded += with[index(point_m)];
            }
            (distance_m, (1.0 - shaded / lit).max(0.0))
        })
        .collect();
    let peak = darkening.iter().map(|&(_, d)| d).fold(0.0, f32::max);
    let centre_m = darkening.iter().map(|&(r, d)| r * d).sum::<f32>()
        / darkening.iter().map(|&(_, d)| d).sum::<f32>();
    let beside_hull = darkening
        .iter()
        .filter(|&&(r, _)| r < side_m + 0.3)
        .map(|&(_, d)| d)
        .sum::<f32>()
        / darkening.iter().filter(|&&(r, _)| r < side_m + 0.3).count() as f32;
    assert!(
        peak > 0.2 && beside_hull < 0.25 * peak && (centre_m - expected_m).abs() < 0.5,
        "darkening peaks at {peak:.3}, is {beside_hull:.3} beside the hull and centred \
         {centre_m:.2} m from the boat, where refraction puts it {expected_m:.2} m",
    );
}
