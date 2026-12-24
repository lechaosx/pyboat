use game::salvage::{Goods, Orders, RUN_SECONDS, Run, START};
use physics::prelude::Vector;
use simulation::{MotionIntent, TICKS_PER_SECOND};

const LUCK: u64 = 7;

fn sail(run: &mut Run, seconds: f64, forward: f64) {
    for _ in 0..(seconds * TICKS_PER_SECOND as f64) as u64 {
        run.step(Orders {
            intent: MotionIntent { forward, turn: 0.0 },
        });
    }
}

#[test]
fn a_boat_takes_only_the_cargo_it_can_reach() {
    let mut run = Run::new(START, LUCK);
    let boat_m = run.motion(0).position_m;
    let abeam = Vector::from_angle(run.motion(0).angle_rad).perp();
    run.put_adrift(Goods::Crate, boat_m + 2.0 * abeam);
    run.put_adrift(Goods::Crate, boat_m - 6.0 * abeam);
    let adrift = run.cargo().len();

    sail(&mut run, 0.1, 0.0);

    assert_eq!(run.boats()[0].hold, [Goods::Crate]);
    assert_eq!(run.cargo().len(), adrift - 1);
}

#[test]
fn a_laden_boat_gathers_way_more_slowly() {
    let sailed_m = |pieces| {
        let mut run = Run::new(START, LUCK);
        for _ in 0..pieces {
            run.put_adrift(Goods::Crate, run.motion(0).position_m);
        }
        sail(&mut run, 5.0, 0.0);
        let from_m = run.motion(0).position_m;
        sail(&mut run, 6.0, 1.0);
        assert_eq!(run.boats()[0].hold.len(), pieces);
        (run.motion(0).position_m - from_m).length()
    };
    let (empty_m, laden_m) = (sailed_m(0), sailed_m(5));
    assert!(laden_m < 0.9 * empty_m, "{laden_m} m against {empty_m} m");
}

#[test]
fn a_crew_leaves_the_piece_that_would_sink_it() {
    let mut run = Run::new(START, LUCK);
    for _ in 0..8 {
        run.put_adrift(Goods::Crate, run.motion(0).position_m);
    }
    sail(&mut run, 9.0, 0.0);
    assert_eq!(run.boats()[0].hold.len(), 6);
    assert!(run.boats()[0].full());
}

#[test]
fn nobody_collects_once_time_is_up() {
    let mut run = Run::new(START, LUCK);
    sail(&mut run, RUN_SECONDS as f64, 0.0);
    assert!(run.over());
    let held = run.boats()[0].hold.len();
    run.put_adrift(Goods::Crate, run.motion(0).position_m);
    sail(&mut run, 2.0, 0.0);
    assert_eq!(run.boats()[0].hold.len(), held);
}
