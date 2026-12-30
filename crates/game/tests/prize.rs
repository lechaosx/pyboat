use game::prize::{CAPTAINS, Crew, End, Goods, MATCH_SEED, Run, Start};
use game::{dinghy_parameters, procedural_water_depth_m};
use physics::prelude::Vector;
use simulation::{MotionIntent, TICKS_PER_SECOND, WorldGeometry, total_mass_kg};

/// Deep water in a steady wind of 6 to 8 m/s, and in one of 12 m/s.
const BREEZE: Start = Start {
    tick: 2_566_944_000,
    near_m: [-25_397.0, -5_835.0],
    luck: 7,
};
const STRONG_WIND: Start = Start {
    tick: 2_229_066_000,
    near_m: [29.0, 9_972.0],
    luck: 7,
};

/// A shoal of 0.4 m lies 23 m north-east of the middle.
const SHOAL: Start = Start {
    tick: 1_758_024_000,
    near_m: [-6_209.0, -7_397.0],
    luck: 688_701,
};
/// The land begins 20 m north of the middle.
const SHORE: Start = Start {
    tick: 1_474_848_000,
    near_m: [27_841.0, -7_936.0],
    luck: 292_960,
};

fn alone(start: Start) -> Run {
    Run::new(start, 0)
}

fn sail(run: &mut Run, seconds: f64, forward: f64) {
    for _ in 0..(seconds * TICKS_PER_SECOND as f64) as u64 {
        run.step(MotionIntent { forward, turn: 0.0 });
    }
}

fn hold(run: &Run) -> Vec<Goods> {
    let boat = &run.boats()[run.player().unwrap()];
    boat.hold.clone()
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
    let mut run = alone(BREEZE);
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
    let mut run = alone(STRONG_WIND);
    sail(&mut run, 12.0, 1.0);
    let speed_m_s = run.motion(run.player().unwrap()).velocity_m_s.length();
    assert!(speed_m_s > 2.5, "{speed_m_s} m/s");
    put_abeam(&mut run, 2.5);

    sail(&mut run, 6.0, 1.0);

    assert!(hold(&run).is_empty());
    assert_eq!(run.cargo().len(), 1);
}

#[test]
fn a_crew_leaves_the_piece_that_does_not_fit() {
    let mut run = alone(BREEZE);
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
        run.step(MotionIntent {
            forward: 1.0,
            turn: (2.0 * ahead.perp_dot(way_m.normalize())).clamp(-1.0, 1.0),
        });
    }
}

#[test]
fn a_boat_sails_on_over_a_shoal_its_hull_clears() {
    let start = SHOAL;
    let shoal_m = Vector::from(start.near_m) + Vector::new(16.0, 16.0);
    let mut run = alone(start);
    let away_m = |run: &Run| {
        let boat_m = run.motion(run.player().unwrap()).position_m;
        run.offset_m(boat_m, shoal_m).length()
    };
    sail_to(&mut run, shoal_m);
    assert!(away_m(&run) < 2.0, "it reaches the shoal");

    sail(&mut run, 30.0, 1.0);

    assert!(away_m(&run) > 10.0, "{} m", away_m(&run));
}

/// A boat on the beach.
fn ashore() -> Run {
    let [east_m, south_m] = SHORE.near_m;
    let seconds = SHORE.tick as f64 / TICKS_PER_SECOND as f64;
    let world = WorldGeometry::default();
    let near_m = (0..60)
        .map(|north| [east_m + 2.0, south_m + f64::from(north)])
        .find(|&place_m| {
            let place_m = Vector::from(place_m).as_vec2();
            procedural_water_depth_m(world, MATCH_SEED, seconds, place_m) < 0.1
        })
        .unwrap();
    let mut run = alone(Start { near_m, ..SHORE });
    sail(&mut run, 5.0, 0.0);
    assert!(run.aground());
    run
}

/// Orders the boat ahead, or astern, until it floats.
fn seconds_to_come_off(run: &mut Run, forward: f64) -> f64 {
    let began = run.tick();
    while run.aground() {
        sail(run, 0.5, forward);
        assert!(run.tick() < began + 60 * TICKS_PER_SECOND, "still aground");
    }
    (run.tick() - began) as f64 / TICKS_PER_SECOND as f64
}

#[test]
fn a_crew_pushes_its_boat_off_the_shore_whatever_the_order() {
    for forward in [1.0, -1.0] {
        seconds_to_come_off(&mut ashore(), forward);
    }
}

#[test]
fn a_crew_that_pushes_in_vain_throws_out_cargo_until_the_boat_comes_off() {
    let mut run = ashore();
    load(&mut run, 3);
    sail(&mut run, 1.0, -1.0);
    assert!(!run.too_heavy(), "it takes a moment to tell");
    sail(&mut run, 2.0, -1.0);
    assert!(run.too_heavy());
    assert_eq!(run.boats()[0].hold.len(), 3);

    seconds_to_come_off(&mut run, -1.0);

    assert!(run.boats()[0].hold.len() < 3);
}

/// How far a boat is from where the player is or was, by its id.
fn away_m(run: &Run) -> Vec<(u64, f64)> {
    let place_m = |boat: usize| run.offset_m(run.middle_m(), run.motion(boat).position_m);
    (run.boats().iter().enumerate())
        .map(|(index, boat)| (boat.id, place_m(index).length()))
        .collect()
}

#[test]
fn whoever_goes_home_keeps_what_is_aboard_and_the_boat_sails_off() {
    let mut run = alone(BREEZE);
    load(&mut run, 2);
    put_abeam(&mut run, 1.2);
    while run.boats()[0].lift.is_none() {
        sail(&mut run, 0.1, 0.0);
    }
    let boat = run.boats()[0].id;
    assert_eq!(run.end(), None);

    run.go_home();

    let cargo_kg = 3.0 * Goods::Crate.mass_kg();
    let home = Some(End {
        sunk: false,
        cargo_kg,
    });
    assert_eq!(run.end(), home, "with the piece being heaved aboard");
    sail(&mut run, 60.0, -1.0);
    let far_m = away_m(&run).iter().find(|(id, _)| *id == boat).unwrap().1;
    assert!(far_m > 40.0, "{far_m} m in a minute");
    run.go_home();
    assert_eq!(run.end(), home, "a run ends once");
}

#[test]
fn boats_and_cargo_come_and_go_out_of_sight() {
    /// Half of a wide view's diagonal.
    const SEEN_M: f64 = 44.0;
    let mut run = Run::new(Start::find(4), CAPTAINS);
    let mut before = away_m(&run);
    let mut came = 0;
    for _ in 0..240 {
        sail(&mut run, 1.0, 1.0);
        let now = away_m(&run);
        let lacks = |boats: &[(u64, f64)], id| boats.iter().all(|(other, _)| *other != id);
        for (id, far_m) in now.iter().filter(|(id, _)| lacks(&before, *id)) {
            came += 1;
            assert!(*far_m > SEEN_M, "boat {id} comes {far_m} m away");
        }
        for (id, far_m) in before.iter().filter(|(id, _)| lacks(&now, *id)) {
            assert!(*far_m > SEEN_M, "boat {id} vanishes {far_m} m away");
        }
        let captains = (run.boats().iter())
            .filter(|boat| matches!(boat.crew, Crew::Captain(_)))
            .count();
        assert!((CAPTAINS / 2..=CAPTAINS).contains(&captains), "{captains}");
        before = now;
    }
    assert!(came > 0);
}

#[test]
fn a_run_starts_in_clear_water_with_something_worth_sailing_to_in_sight() {
    for luck in 0..12 {
        let run = Run::new(Start::find(luck), CAPTAINS);
        let player = run.player().unwrap();
        let place_m = run.motion(player).position_m;
        let seconds = run.tick() as f64 / TICKS_PER_SECOND as f64;
        let depth_m = procedural_water_depth_m(run.world(), MATCH_SEED, seconds, place_m.as_vec2());
        assert!(depth_m > 1.0, "{depth_m} m deep with luck {luck}");
        let distance_m = |to_m| run.offset_m(place_m, to_m).length();
        let nearest_boat_m = (0..run.boats().len())
            .filter(|&boat| boat != player)
            .map(|boat| distance_m(run.motion(boat).position_m))
            .fold(f64::INFINITY, f64::min);
        assert!(nearest_boat_m > 15.0, "{nearest_boat_m} m with luck {luck}");
        let nearest_m = (run.cargo().iter())
            .map(|cargo| distance_m(cargo.place_m))
            .fold(nearest_boat_m, f64::min);
        assert!(nearest_m < 25.0, "{nearest_m} m with luck {luck}");
    }
}
