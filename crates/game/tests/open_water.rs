use game::{broad_landform_elevation_m, open_water_map};
use physics::glamx::Vec2 as Vector;
use simulation::WorldGeometry;

const SEED: u64 = 0x5eed_cafe;

/// Half the default world's sides, a quarter of its map's cost.
fn world() -> WorldGeometry {
    WorldGeometry::new(32_000.0, 32_000.0).unwrap()
}

/// Water points spread over the world below 60° of latitude, each with a
/// direction.
fn water_points(count: usize) -> impl Iterator<Item = (Vector, f64)> {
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
        .filter(move |(position_m, _)| broad_landform_elevation_m(world, SEED, *position_m) < 0.0)
        .take(count)
}

/// The open water waves travelling toward `direction_rad` crossed to a point,
/// by stepping upwind until the broad landform rises from the sea.
fn marched_open_water_m(position_m: Vector, direction_rad: f64) -> f64 {
    let world = world();
    let upwind = -Vector::from_angle(direction_rad as f32);
    let step_m = 48.0;
    (1..)
        .map(|step| step as f32 * step_m)
        .find(|&distance_m| {
            let at_m = position_m + distance_m * upwind;
            distance_m >= 64_000.0
                || f64::from(at_m.y.abs()) > 0.5 * world.height_m()
                || broad_landform_elevation_m(world, SEED, at_m) > 0.0
        })
        .map_or(0.0, f64::from)
}

/// The height share a 10 m/s wind's sea reaches over the map's open water is
/// that over open water marched upwind across the landform the map samples:
/// within 0.06 at the median of 48 places and 0.2 at nine in ten.
#[test]
fn the_map_finds_the_open_water_that_marching_upwind_finds() {
    let map = open_water_map(world(), SEED);
    let height_share = |open_water_m: f64| {
        let sea = game::wind_sea(10.0);
        sea.after_open_water(10.0, open_water_m)
            .significant_height_m()
            / sea.significant_height_m()
    };
    let mut errors: Vec<f64> = water_points(48)
        .map(|(position_m, direction_rad)| {
            // As the map weights them: directions within 90° by cos² of their
            // angle, open distances saturating over 16 km, distances stretching
            // by F²/400 m.
            let (mut weights, mut shares) = (0.0, 0.0);
            for step in -4..=4 {
                let angle_rad = f64::from(step) * std::f64::consts::PI / 9.0;
                let weight = angle_rad.cos().powi(2);
                let marched_m = marched_open_water_m(position_m, direction_rad + angle_rad);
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

/// Open water has no jump where the world joins or where directions do.
#[test]
fn open_water_joins_around_the_world_and_around_the_compass() {
    let map = open_water_map(world(), SEED);
    let edge_m = 0.5 * world().width_m() as f32;
    for (position_m, direction_rad) in water_points(32) {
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
