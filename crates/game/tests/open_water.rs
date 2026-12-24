use game::{broad_landform_elevation_m, open_water_map, procedural_terrain_elevation_m};
use physics::glamx::Vec2 as Vector;
use simulation::WorldGeometry;

const SEED: u64 = 0x5eed_cafe;

/// Half the default world's sides, a quarter of its map's cost.
fn world() -> WorldGeometry {
    WorldGeometry::new(32_000.0, 32_000.0).unwrap()
}

/// Water points spread over the world below 60° of latitude, each with a
/// direction.
fn water_points(seed: u64, count: usize) -> impl Iterator<Item = (Vector, f64)> {
    let world = world();
    (1..)
        .map(move |index| {
            let [x, y, turn] = [0.754_877_7, 0.569_840_3, 0.438_579_0]
                .map(|step| (f64::from(index) * step).fract());
            (
                Vector::new(
                    ((x - 0.5) * world.width_m()) as f32,
                    ((y - 0.5) * world.height_m() * 2.0 / 3.0) as f32,
                ),
                turn * std::f64::consts::TAU,
            )
        })
        .filter(move |(position_m, _)| broad_landform_elevation_m(world, seed, *position_m) < 0.0)
        .take(count)
}

/// The open water waves travelling toward `direction_rad` crossed to a point,
/// by stepping upwind until the broad landform rises from the sea.
fn marched_open_water_m(seed: u64, position_m: Vector, direction_rad: f64) -> f64 {
    let world = world();
    let upwind = -Vector::from_angle(direction_rad as f32);
    let step_m = 48.0;
    (1..)
        .map(|step| step as f32 * step_m)
        .find(|&distance_m| {
            let at_m = position_m + distance_m * upwind;
            distance_m >= 64_000.0
                || f64::from(at_m.y.abs()) > 0.5 * world.height_m()
                || broad_landform_elevation_m(world, seed, at_m) > 0.0
        })
        .map_or(0.0, f64::from)
}

/// The height share a 10 m/s wind's sea reaches over the map's open water is
/// that over open water marched upwind across the landform the map samples:
/// within 0.06 at the median of 48 places poleward of the coral and 0.2 at nine
/// in ten.
#[test]
fn the_map_finds_the_open_water_that_marching_upwind_finds() {
    let map = open_water_map(world(), SEED);
    let height_share = |open_water_m: f64| {
        let sea = game::wind_sea(10.0);
        sea.after_open_water(10.0, open_water_m)
            .significant_height_m()
            / sea.significant_height_m()
    };
    let coral_m = (world().height_m() * 33.0 / 180.0) as f32;
    let mut errors: Vec<f64> = water_points(SEED, 200)
        .filter(|(position_m, _)| position_m.y.abs() > coral_m)
        .take(48)
        .map(|(position_m, direction_rad)| {
            // As the map weights them: directions within 90° by cos² of their
            // angle, open distances saturating over 16 km, distances stretching
            // by F²/400 m.
            let (mut weights, mut shares) = (0.0, 0.0);
            for step in -4..=4 {
                let angle_rad = f64::from(step) * std::f64::consts::PI / 9.0;
                let weight = angle_rad.cos().powi(2);
                let marched_m = marched_open_water_m(SEED, position_m, direction_rad + angle_rad);
                weights += weight;
                shares += weight * (1.0 - (-marched_m / 16_000.0).exp());
            }
            let marched_m = -16_000.0 * (1.0 - shares / weights).ln();
            let mapped_m = map.wind_sea_open_water_m(position_m, direction_rad);
            (height_share(mapped_m) - height_share(marched_m + marched_m * marched_m / 400.0)).abs()
        })
        .collect();
    errors.sort_by(f64::total_cmp);
    assert!(
        errors[24] < 0.06 && errors[43] < 0.2,
        "median {}, nine in ten {}",
        errors[24],
        errors[43]
    );
}

/// However steep the walls of a trench are, they stop no waves: over them the
/// swell has grown at least since the nearest land upwind. This world has many
/// steep ones.
#[test]
fn trenches_stop_no_swell() {
    const SEED: u64 = 2;
    const MISSING_SHARE: f64 = 0.15;
    let (world, map) = (world(), open_water_map(world(), SEED));
    let coral_m = (world.height_m() * 33.0 / 180.0) as f32;
    for (position_m, direction_rad) in water_points(SEED, 40_000) {
        let share = map.swell_share(position_m, direction_rad);
        if share > 1.0 - MISSING_SHARE
            || position_m.y.abs() < coral_m
            || broad_landform_elevation_m(world, SEED, position_m) > -30.0
        {
            continue;
        }
        // The map's directions blend waves from up to 22.5 degrees either side.
        let open_water_m = (-6..=6)
            .map(|ray| direction_rad + (4.0 * f64::from(ray)).to_radians())
            .map(|direction_rad| marched_open_water_m(SEED, position_m, direction_rad))
            .fold(f64::INFINITY, f64::min);
        let grown = 1.0 - (-open_water_m / 6_000.0).exp();
        assert!(
            grown - share < MISSING_SHARE,
            "{share} instead of {grown} at {position_m} toward {direction_rad}"
        );
    }
}

/// Open water has no jump where the world joins or where directions do.
#[test]
fn open_water_joins_around_the_world_and_around_the_compass() {
    let map = open_water_map(world(), SEED);
    let edge_m = 0.5 * world().width_m() as f32;
    for (position_m, direction_rad) in water_points(SEED, 32) {
        for (left, right) in [
            (
                (Vector::new(edge_m - 0.01, position_m.y), direction_rad),
                (Vector::new(-edge_m + 0.01, position_m.y), direction_rad),
            ),
            ((position_m, -1.0e-6), (position_m, 1.0e-6)),
            (
                (position_m, std::f64::consts::PI),
                (position_m, -std::f64::consts::PI),
            ),
        ] {
            let [left, right] = [left, right].map(|(position_m, direction_rad)| {
                [
                    map.wind_sea_open_water_m(position_m, direction_rad).ln_1p(),
                    map.swell_share(position_m, direction_rad),
                ]
            });
            for (left, right) in left.into_iter().zip(right) {
                assert!((left - right).abs() < 1.0e-2, "{left} against {right}");
            }
        }
    }
}

/// Coral reefs break the swell running ashore: over lagoons, 0.43 to 0.57 of the
/// energy outside the reef is left in twelve worlds, and 0.98 without reefs.
#[test]
fn reefs_calm_the_lagoons_behind_them() {
    let (world, map) = (world(), open_water_map(world(), SEED));
    let landform_m = |position_m: Vector| broad_landform_elevation_m(world, SEED, position_m);
    let (mut lagoons, mut inside, mut outside) = (0, 0.0, 0.0);
    for (position_m, _) in water_points(SEED, 40_000) {
        if !(-2.5..-1.0).contains(&landform_m(position_m)) {
            continue;
        }
        let rise =
            |step_m: Vector| landform_m(position_m + step_m) - landform_m(position_m - step_m);
        let onshore = Vector::new(rise(20.0 * Vector::X), rise(20.0 * Vector::Y)).normalize();
        let seaward = |distance_m: i32| position_m - distance_m as f32 * onshore;
        let Some(open_m) = (1..60)
            .map(|step| 10 * step)
            .find(|&distance_m| landform_m(seaward(distance_m)) < -8.0)
        else {
            continue;
        };
        let reef = (0..open_m / 5)
            .any(|step| procedural_terrain_elevation_m(world, SEED, seaward(5 * step)) > -1.0);
        if !reef || procedural_terrain_elevation_m(world, SEED, position_m) > -1.5 {
            continue;
        }
        let toward_rad = f64::from(onshore.y.atan2(onshore.x));
        lagoons += 1;
        inside += map.swell_share(position_m, toward_rad);
        outside += map.swell_share(seaward(open_m), toward_rad);
    }
    assert!(lagoons >= 20, "{lagoons} lagoon places");
    assert!(
        inside < 0.7 * outside,
        "{inside} inside, {outside} outside, over {lagoons} places"
    );
}
