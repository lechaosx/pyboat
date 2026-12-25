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

/// A shoal of 0.4 m lies 23 m north-east of the middle.
const SHOAL: Start = Start {
    tick: 1_758_024_000,
    middle_m: [-6_209.0, -7_397.0],
    luck: 688_701,
};
/// The land begins 20 m north of the middle.
const SHORE: Start = Start {
    tick: 1_474_848_000,
    middle_m: [27_841.0, -7_936.0],
    luck: 292_960,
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
            ..Orders::default()
        });
    }
}

fn hold(run: &Run) -> Vec<Goods> {
    let boat = &run.boats()[run.player().unwrap()];
    boat.hold.iter().map(|piece| piece.goods).collect()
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
            ..Orders::default()
        });
    }
}

#[test]
fn a_boat_sails_on_over_a_shoal_its_hull_clears() {
    let start = SHOAL;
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

fn ashore() -> Run {
    let start = SHORE;
    let mut run = joined(start);
    sail(&mut run, 5.0, 0.0);
    assert!(!run.aground());
    sail_to(
        &mut run,
        Vector::from(start.middle_m) + Vector::new(2.0, 19.0),
    );
    sail(&mut run, 10.0, 1.0);
    assert!(run.aground());
    run
}

#[test]
fn a_boat_sailed_ashore_is_aground() {
    ashore();
}

#[test]
fn a_crew_pushes_its_boat_off_the_shore() {
    let mut run = ashore();
    for _ in 0..60 * TICKS_PER_SECOND {
        run.step(Orders {
            intent: MotionIntent {
                forward: -1.0,
                turn: 0.0,
            },
            oars: true,
            throw: false,
        });
        if !run.aground() {
            return;
        }
    }
    panic!("still aground");
}

fn oars_alone(run: &mut Run, seconds: u64) {
    for _ in 0..seconds * TICKS_PER_SECOND {
        run.step(Orders {
            oars: true,
            ..Orders::default()
        });
    }
}

#[test]
fn without_an_order_ahead_or_astern_a_crew_pushes_off_and_makes_off() {
    let mut run = ashore();
    let boat_m = |run: &Run| run.motion(run.player().unwrap()).position_m;
    let ashore_m = boat_m(&run);
    oars_alone(&mut run, 20);
    let away_m = run.offset_m(ashore_m, boat_m(&run)).length();
    assert!(away_m > 8.0, "{away_m} m");
}

#[test]
fn a_boat_too_heavy_to_push_off_says_so_until_cargo_goes() {
    let mut run = ashore();
    load(&mut run, 3);
    oars_alone(&mut run, 1);
    assert!(!run.too_heavy(), "it takes a moment to tell");
    oars_alone(&mut run, 3);
    assert!(run.too_heavy());

    run.step(Orders {
        throw: true,
        ..Orders::default()
    });
    assert!(!run.too_heavy());
}

#[test]
fn a_boat_pushed_further_ashore_is_not_called_too_heavy() {
    let mut run = ashore();
    load(&mut run, 3);
    for _ in 0..4 * TICKS_PER_SECOND {
        run.step(Orders {
            intent: MotionIntent {
                forward: 1.0,
                turn: 0.0,
            },
            oars: true,
            throw: false,
        });
    }
    assert!(run.pushes_ashore() && !run.too_heavy());

    oars_alone(&mut run, 4);
    assert!(!run.pushes_ashore() && run.too_heavy());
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
fn the_trader_pays_for_what_is_brought_alongside() {
    let mut run = joined(BREEZE);
    load(&mut run, 2);
    let worth: u32 = run.boats()[run.player().unwrap()]
        .hold
        .iter()
        .map(|piece| piece.coins())
        .sum();
    sail(&mut run, 3.0, 0.0);
    assert_eq!(run.coins(), 0, "the trader lies out of reach");

    for _ in 0..240 * TICKS_PER_SECOND {
        let boat = run.motion(run.player().unwrap());
        let trader_m = run.motion(run.trader().unwrap()).position_m;
        let way_m = run.offset_m(boat.position_m, trader_m);
        let ahead = Vector::from_angle(boat.angle_rad);
        run.step(Orders {
            intent: MotionIntent {
                forward: if way_m.length() > 6.0 { 1.0 } else { 0.0 },
                turn: (2.0 * ahead.perp_dot(way_m.normalize())).clamp(-1.0, 1.0),
            },
            oars: true,
            throw: false,
        });
    }

    assert!(hold(&run).is_empty());
    assert_eq!(run.coins(), worth);
}

#[test]
fn the_trader_stays_at_its_anchors_when_a_boat_pushes_it() {
    let mut run = joined(BREEZE);
    let berth_m = run.motion(run.trader().unwrap()).position_m;
    let (mut furthest_m, mut damage) = (0.0_f64, 0.0_f64);
    for _ in 0..300 * TICKS_PER_SECOND {
        let boat = run.motion(run.player().unwrap());
        let way_m = run.offset_m(boat.position_m, berth_m);
        let ahead = Vector::from_angle(boat.angle_rad);
        run.step(Orders {
            intent: MotionIntent {
                forward: 1.0,
                turn: (2.0 * ahead.perp_dot(way_m.normalize())).clamp(-1.0, 1.0),
            },
            oars: true,
            throw: false,
        });
        let trader_m = run.motion(run.trader().unwrap()).position_m;
        furthest_m = furthest_m.max(run.offset_m(berth_m, trader_m).length());
        damage = damage.max(run.boats()[run.player().unwrap()].damage);
    }
    assert!(furthest_m > 0.0, "a push moves it");
    assert!(furthest_m < 2.0, "{furthest_m} m");
    assert_eq!(damage, 0.0, "its fenders take the blows");
}

#[test]
fn a_crew_throws_out_what_is_worth_least() {
    let mut run = joined(BREEZE);
    for goods in [Goods::Crate, Goods::Barrel, Goods::Crate] {
        let motion = run.motion(run.player().unwrap());
        let abeam = Vector::from_angle(motion.angle_rad).perp();
        run.put_adrift(goods, motion.position_m + 1.2 * abeam);
        sail(&mut run, 4.0, 0.0);
    }
    assert_eq!(hold(&run), [Goods::Crate, Goods::Barrel, Goods::Crate]);

    run.step(Orders {
        throw: true,
        ..Orders::default()
    });

    assert_eq!(hold(&run), [Goods::Crate, Goods::Crate]);
    let thrown: Vec<_> = run.cargo().iter().map(|cargo| cargo.goods).collect();
    assert_eq!(thrown, [Goods::Barrel]);
}

#[test]
fn oars_move_a_boat_until_the_rowers_are_winded() {
    let mut run = joined(BREEZE);
    let mut speeds_m_s = Vec::new();
    for _ in 0..60 {
        for _ in 0..TICKS_PER_SECOND {
            run.step(Orders {
                oars: true,
                ..Orders::default()
            });
        }
        let motion = run.motion(run.player().unwrap());
        let ahead = Vector::from_angle(motion.angle_rad);
        speeds_m_s.push(motion.velocity_m_s.dot(ahead));
    }
    let fresh_m_s = speeds_m_s[5];
    assert!(fresh_m_s > 1.0, "{fresh_m_s} m/s");
    let winded_m_s = speeds_m_s[30..].iter().sum::<f64>() / 30.0;
    assert!(winded_m_s < 0.8 * fresh_m_s, "{winded_m_s} m/s");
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
fn starts_put_player_and_trader_in_deep_water_and_most_leave_cargo_adrift() {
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
        let trader = run.motion(run.trader().unwrap());
        let ahead_m = 5.0 * Vector::from_angle(trader.angle_rad);
        for place_m in [
            run.motion(run.player().unwrap()).position_m,
            trader.position_m + ahead_m,
            trader.position_m - ahead_m,
        ] {
            let seconds = run.tick() as f64 / TICKS_PER_SECOND as f64;
            let place_m = place_m.as_vec2();
            let depth_m = procedural_water_depth_m(run.world(), MATCH_SEED, seconds, place_m);
            assert!(depth_m > 1.0, "{depth_m} m at {start:?}");
        }
    }
    let busy = runs.iter().filter(|run| !run.cargo().is_empty()).count();
    assert!(
        2 * busy > STARTS.len(),
        "only {busy} of {} are busy",
        STARTS.len()
    );
}
