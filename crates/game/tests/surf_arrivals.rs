use game::{SurfArrivals, procedural_terrain_elevation_m};
use physics::glamx::Vec2 as Vector;
use simulation::WorldGeometry;

const SEED: u64 = 0x5eed_cafe;
/// A tile's side in the default world.
const TILE_M: f32 = 256.0;

/// The arrivals about a view at `centre_m`, complete.
fn arrivals(world: WorldGeometry, centre_m: Vector, tide_m: f32) -> SurfArrivals {
    let mut arrivals = SurfArrivals::new(world, SEED);
    while arrivals.step(centre_m, VIEW_M, tide_m) {}
    arrivals
}

const VIEW_M: [f32; 2] = [40.0, 40.0];

/// When waves reach the cell so many columns and rows from the one at `place_m`.
/// None where that is not worked out yet.
fn arrival_s(
    arrivals: &SurfArrivals,
    place_m: Vector,
    [columns, rows]: [i64; 2],
    tide_m: f32,
) -> Option<f32> {
    let [column, row] =
        [place_m.x, place_m.y].map(|m| (f64::from(m) / arrivals.cell_m()).floor() as i64);
    let cell = arrivals.cell(column + columns, row + rows, tide_m)?;
    Some(cell.arrival_s)
}

fn speed_m_s(depth_m: f32) -> f32 {
    (9.81 * depth_m).sqrt()
}

/// Water 1 to 4 m deep at `tide_m` along `line`, which takes shares of the
/// world to places.
fn shallows(
    world: WorldGeometry,
    tide_m: f32,
    line: impl Fn(f32, f32) -> Vector,
) -> impl Iterator<Item = Vector> {
    (1..)
        .map(move |index| {
            let [along, across] =
                [0.754_877_7, 0.569_840_3].map(|step| (f64::from(index) * step).fract() as f32);
            line(along - 0.5, across - 0.5)
        })
        .filter(move |&place_m| {
            (1.0..4.0).contains(&(tide_m - procedural_terrain_elevation_m(world, SEED, place_m)))
        })
}

/// Waves run at the speed of their depth, at a tide between two stored levels
/// too. Where fronts from two sides meet, the times' slope there says nothing
/// of their speed, so some places seem faster.
#[test]
fn waves_cross_the_shallows_at_the_speed_of_their_depth() {
    const TIDE_M: f32 = 0.27;
    let world = WorldGeometry::default();
    let anywhere = |x: f32, y: f32| Vector::new(64_000.0 * x, 40_000.0 * y);
    let mut ratios: Vec<f32> = shallows(world, TIDE_M, anywhere)
        .take(12)
        .map(|place_m| {
            let arrivals = arrivals(world, place_m, TIDE_M);
            let at = |steps| arrival_s(&arrivals, place_m, steps, TIDE_M).unwrap();
            let rise_s = Vector::new(at([1, 0]) - at([-1, 0]), at([0, 1]) - at([0, -1]));
            let depth_m = TIDE_M - procedural_terrain_elevation_m(world, SEED, place_m);
            2.0 * arrivals.cell_m() as f32 / rise_s.length() / speed_m_s(depth_m)
        })
        .collect();
    ratios.sort_by(f32::total_cmp);
    assert!(
        ratios[1] > 0.9 && ratios[6] < 1.1,
        "waves run at {ratios:?} of their speed"
    );
}

/// A front crosses from tile to tile whole, also where the world joins, and
/// where its width is no whole number of tiles' usual sides.
#[test]
fn fronts_are_whole_where_tiles_meet() {
    let default = WorldGeometry::default();
    let odd = WorldGeometry::new(20_100.0, 20_000.0).unwrap();
    let mut crossings: Vec<(WorldGeometry, Vector, Vector)> = Vec::new();
    // Borders all over the default world, then the odd one's joint and the
    // line through its middle.
    let columns = |x: f32, y: f32| Vector::new((250.0 * x).round() * TILE_M, 40_000.0 * y);
    crossings.extend(
        shallows(default, 0.0, columns)
            .take(12)
            .map(|place_m| (default, place_m, place_m)),
    );
    for (east_m, west_m) in [(10_050.0, -10_050.0), (0.0, 0.0)] {
        crossings.extend(
            shallows(odd, 0.0, |_, y| Vector::new(east_m, 14_000.0 * y))
                .take(4)
                .map(|place_m| (odd, place_m, Vector::new(west_m, place_m.y))),
        );
    }
    for (world, east_m, west_m) in crossings {
        let arrivals = arrivals(world, east_m, 0.0);
        let before_s = arrival_s(&arrivals, east_m - 2.0 * Vector::X, [0, 0], 0.0).unwrap();
        let after_s = arrival_s(&arrivals, west_m + 2.0 * Vector::X, [0, 0], 0.0).unwrap();
        // The slowest way across is over the shallowest water about, which on a
        // slope is shallower than between the two places.
        let shallowest_m = (0..81)
            .map(|index| 1.5 * Vector::new((index % 9 - 4) as f32, (index / 9 - 4) as f32))
            .map(|step_m| -procedural_terrain_elevation_m(world, SEED, east_m + step_m))
            .fold(f32::INFINITY, f32::min);
        let longest_s = arrivals.cell_m() as f32 / speed_m_s(shallowest_m.max(0.35));
        assert!(
            (after_s - before_s).abs() < longest_s,
            "{before_s} s and {after_s} s either side of {east_m}, at most {longest_s} s apart"
        );
    }
}

/// The tide moves waves gradually, also where one stored level gives way to the
/// next.
#[test]
fn the_tide_never_makes_waves_jump() {
    const LEVEL_M: f32 = 0.5;
    let world = WorldGeometry::default();
    let anywhere = |x: f32, y: f32| Vector::new(64_000.0 * x, 40_000.0 * y);
    for place_m in shallows(world, LEVEL_M, anywhere).take(4) {
        let arrivals = arrivals(world, place_m, LEVEL_M);
        let at = |tide_m: f32| arrival_s(&arrivals, place_m, [0, 0], tide_m).unwrap();
        let hour_s = at(LEVEL_M - 0.1) - at(LEVEL_M + 0.1);
        let moment_s = at(LEVEL_M - 0.001) - at(LEVEL_M + 0.001);
        assert!(
            hour_s > 0.0,
            "a higher tide brings waves {hour_s} s earlier"
        );
        assert!(
            moment_s < 0.1 * hour_s,
            "{moment_s} s at once of {hour_s} s in all at {place_m}"
        );
    }
}

/// Whoever comes from wherever, by whatever tides, finds the same waves.
#[test]
fn a_wave_arrives_at_the_same_time_for_everyone() {
    const TIDE_M: f32 = -0.1;
    let world = WorldGeometry::default();
    let anywhere = |x: f32, y: f32| Vector::new(64_000.0 * x, 40_000.0 * y);
    for place_m in shallows(world, TIDE_M, anywhere).take(2) {
        let joined = arrivals(world, place_m, TIDE_M);
        let mut sailed = SurfArrivals::new(world, SEED);
        for step in (0..20).rev() {
            let from_m = place_m + 60.0 * step as f32 * Vector::new(0.8, -0.6);
            // Enough for the nearest tiles, but not for all before the view moves
            // on.
            for _ in 0..1000 {
                sailed.step(from_m, [90.0, 50.0], TIDE_M + 0.02 * step as f32);
            }
            if step == 1 {
                assert!(
                    arrival_s(&sailed, place_m, [0, 0], TIDE_M).is_some(),
                    "the place is worked out only at the tide of the end"
                );
            }
        }
        while sailed.step(place_m, VIEW_M, TIDE_M) {}
        let [joined_s, sailed_s] =
            [&joined, &sailed].map(|arrivals| arrival_s(arrivals, place_m, [0, 0], TIDE_M));
        assert!(joined_s.is_some());
        assert_eq!(joined_s, sailed_s);
    }
}
