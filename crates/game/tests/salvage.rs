use game::salvage::{Goods, MATCH_SEED, Orders, Run, STARTS, Start, next_start};
use game::{dinghy_parameters, procedural_water_depth_m};
use physics::prelude::Vector;
use simulation::{MotionIntent, TICKS_PER_SECOND, total_mass_kg};

const LUCK: u64 = 7;
/// Deep water in a steady wind of 6 to 8 m/s, and in one of 12 m/s.
const BREEZE: Start = Start {
    tick: 2_566_944_000,
    middle_m: [-25_397.0, -5_835.0],
    luck: 7,
};
const STRONG_WIND: Start = Start {
    tick: 2_229_066_000,
    middle_m: [29.0, 9_972.0],
    luck: 7,
};

fn joined(start: Start) -> Run {
    let mut run = Run::new(start);
    run.join(LUCK);
    run
}

fn sail(run: &mut Run, seconds: f64, forward: f64) {
    for _ in 0..(seconds * TICKS_PER_SECOND as f64) as u64 {
        run.step(Orders {
            intent: MotionIntent { forward, turn: 0.0 },
        });
    }
}

fn hold(run: &Run) -> &[Goods] {
    &run.boats()[run.player().unwrap()].hold
}

/// Puts a crate beside the player's boat, so far from its middle.
fn put_abeam(run: &mut Run, distance_m: f64) {
    let motion = run.motion(run.player().unwrap());
    let abeam = Vector::from_angle(motion.angle_rad).perp();
    run.put_adrift(Goods::Crate, motion.position_m + distance_m * abeam);
}

/// Has the crew of the boat lying still take crates aboard.
fn load(run: &mut Run, crates: usize) {
    for _ in 0..crates {
        put_abeam(run, 1.2);
        sail(run, 4.0, 0.0);
    }
    assert_eq!(hold(run).len(), crates);
}

#[test]
fn a_boat_lying_still_hauls_in_the_piece_in_reach() {
    let mut run = joined(BREEZE);
    put_abeam(&mut run, 2.5);
    put_abeam(&mut run, 9.0);

    sail(&mut run, 0.5, 0.0);
    assert!(hold(&run).is_empty(), "hauling takes time");
    sail(&mut run, 7.0, 0.0);

    assert_eq!(hold(&run), [Goods::Crate]);
    assert_eq!(run.cargo().len(), 1);
    assert_eq!(
        total_mass_kg(run.parameters(run.player().unwrap())) - total_mass_kg(dinghy_parameters()),
        Goods::Crate.mass_kg()
    );
}

#[test]
fn a_piece_slips_from_the_line_of_a_fast_boat() {
    let mut run = joined(STRONG_WIND);
    sail(&mut run, 12.0, 1.0);
    let speed_m_s = run.motion(run.player().unwrap()).velocity_m_s.length();
    assert!(speed_m_s > 2.5, "{speed_m_s} m/s");
    put_abeam(&mut run, 2.5);

    sail(&mut run, 6.0, 1.0);

    assert!(hold(&run).is_empty());
    assert_eq!(run.cargo().len(), 1);
}

#[test]
fn a_crew_leaves_the_piece_that_would_sink_it() {
    let mut run = joined(BREEZE);
    load(&mut run, 6);
    put_abeam(&mut run, 1.2);
    sail(&mut run, 6.0, 0.0);
    assert_eq!(hold(&run).len(), 6);
}

/// Steers for a place until the boat is there or sits on the ground.
fn sail_to(run: &mut Run, place_m: Vector) {
    for _ in 0..90 * TICKS_PER_SECOND {
        let boat = run.motion(run.player().unwrap());
        let way_m = run.offset_m(boat.position_m, place_m);
        if way_m.length() < 2.0 || run.aground() {
            return;
        }
        let ahead = Vector::from_angle(boat.angle_rad);
        run.step(Orders {
            intent: MotionIntent {
                forward: 1.0,
                turn: (2.0 * ahead.perp_dot(way_m.normalize())).clamp(-1.0, 1.0),
            },
        });
    }
}

#[test]
fn a_boat_sails_on_over_a_shoal_its_hull_clears() {
    let start = STARTS[17];
    let shoal_m = Vector::from(start.middle_m) + Vector::new(16.0, 16.0);
    let mut run = joined(start);
    let away_m = |run: &Run| {
        let boat_m = run.motion(run.player().unwrap()).position_m;
        run.offset_m(boat_m, shoal_m).length()
    };
    sail_to(&mut run, shoal_m);
    assert!(away_m(&run) < 2.0, "it reaches the shoal");

    sail(&mut run, 30.0, 1.0);

    assert!(away_m(&run) > 10.0, "{} m", away_m(&run));
}

#[test]
fn a_boat_sailed_ashore_is_aground() {
    let start = STARTS[7];
    let mut run = joined(start);
    sail(&mut run, 5.0, 0.0);
    assert!(!run.aground());
    sail_to(
        &mut run,
        Vector::from(start.middle_m) + Vector::new(2.0, 19.0),
    );
    sail(&mut run, 10.0, 1.0);
    assert!(run.aground());
}

#[test]
fn cargo_makes_a_boat_lean_further() {
    let lean = |crates| {
        let mut run = joined(STRONG_WIND);
        load(&mut run, crates);
        let mut furthest = 0.0_f64;
        for _ in 0..12 {
            sail(&mut run, 1.0, 1.0);
            furthest = furthest.max(run.boats()[run.player().unwrap()].heel.abs());
        }
        furthest
    };
    let (empty, laden) = (lean(0), lean(5));
    assert!(laden > 1.3 * empty, "{laden} against {empty}");
}

#[test]
fn a_piece_being_heaved_aboard_counts_when_the_run_ends() {
    let mut run = joined(BREEZE);
    put_abeam(&mut run, 1.2);
    while run.boats()[run.player().unwrap()].lift.is_none() {
        sail(&mut run, 0.1, 0.0);
    }
    run.finish();
    assert_eq!(hold(&run), [Goods::Crate]);
    assert!(run.boats()[run.player().unwrap()].lift.is_none());
}

#[test]
fn nobody_collects_after_the_run() {
    let mut run = joined(BREEZE);
    run.finish();
    put_abeam(&mut run, 1.2);
    sail(&mut run, 6.0, 0.0);
    assert!(hold(&run).is_empty());
}

#[test]
fn each_run_starts_anywhere_but_where_the_one_before_did() {
    let drawn = |previous| {
        let mut starts: Vec<_> = (0..100)
            .map(|step| next_start(previous, f64::from(step) / 100.0))
            .collect();
        starts.dedup();
        starts
    };
    let all: Vec<_> = (0..STARTS.len()).collect();
    assert_eq!(drawn(None), all);
    for previous in 0..STARTS.len() {
        let mut others = all.clone();
        others.remove(previous);
        assert_eq!(drawn(Some(previous)), others);
    }
}

/// Runs a start ahead as the page does, up to where the player begins.
fn begun(start: Start) -> Run {
    let mut run = Run::new(start);
    while !run.run_ahead() {}
    run.join(LUCK);
    run
}

/// Every change to the world or the rules moves the accidents, so some starts go
/// quiet over time, and one can end up on land. When this fails, search new ones
/// with `examples/salvage_starts.rs`.
#[test]
fn starts_put_the_player_in_deep_water_and_most_leave_cargo_adrift() {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let runs: Vec<Run> = std::thread::scope(|scope| {
        let shares: Vec<_> = STARTS
            .chunks(STARTS.len().div_ceil(threads))
            .map(|share| scope.spawn(|| share.iter().copied().map(begun).collect::<Vec<_>>()))
            .collect();
        shares
            .into_iter()
            .flat_map(|share| share.join().unwrap())
            .collect()
    });
    for (start, run) in STARTS.iter().zip(&runs) {
        let depth_m = procedural_water_depth_m(
            run.world(),
            MATCH_SEED,
            run.tick() as f64 / TICKS_PER_SECOND as f64,
            run.motion(run.player().unwrap()).position_m.as_vec2(),
        );
        assert!(depth_m > 1.0, "{depth_m} m at {start:?}");
    }
    let busy = runs.iter().filter(|run| !run.cargo().is_empty()).count();
    assert!(
        2 * busy > STARTS.len(),
        "only {busy} of {} are busy",
        STARTS.len()
    );
}
